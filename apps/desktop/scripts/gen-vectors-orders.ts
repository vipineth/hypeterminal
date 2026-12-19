// Order plan vectors: the web's own intent builders (buildOrderPlan, buildTwapPlan,
// describePlanLegs, assignCloids, createPlanId) over a grid of intents on real mainnet markets,
// then the SDK's own order/twapOrder signing the exact params use-submit-plan.ts hands it.
// Size-field conversions and the SDK's validation verdicts on boundary inputs ride along.
import { readFileSync } from "node:fs";
import { relative, resolve } from "node:path";
import { approveAgent, order, twapOrder } from "@nktkas/hyperliquid/api/exchange";
import { createL1ActionHash } from "@nktkas/hyperliquid/signing";
import { privateKeyToAccount } from "viem/accounts";
import { DEFAULT_BUILDER_CONFIG } from "@/config/hyperliquid";
import type { LimitTif, OrderType } from "@/config/trade";
import type { ListedMarket, MetaPayloads, PerpLikeMarket, SpotMarket } from "@/domain/market/model";
import { isListed, parseMarkets } from "@/domain/market/model";
import { getMarketPrice, getOrderPrice } from "@/domain/trade/order/price";
import { getSizeForPercent, getSizeFromInput, getSizeValueForModeToggle } from "@/domain/trade/order/size";
import {
	assignCloids,
	buildOrderPlan,
	createPlanId,
	describePlanLegs,
	type OrderIntent,
} from "@/domain/trade/order-intent";
import { ORDER_PLAN_ERRORS, OrderBuildError } from "@/domain/trade/orders";
import { buildTwapPlan, type TwapIntent } from "@/domain/trade/twap";
import { toSafeBig as Big } from "@/lib/trade/numbers";
import type { Side, SizeMode } from "@/lib/trade/types";

const terminal = resolve(import.meta.dirname, "../../terminal");
const repo = resolve(terminal, "../..");
const FIXTURES = {
	meta: resolve(terminal, "fixtures/hl-mainnet-meta.json"),
	outcomes: resolve(terminal, "src/domain/market/__fixtures__/outcome-meta-mainnet.json"),
};

// TEST KEY ONLY: public (0x0123…ef repeated). Never fund it and never sign anything real with it.
const TEST_KEY = "0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const NONCE_BASE = 1_766_000_000_000;
const EXPIRY_WINDOW_MS = 30_000;
const SIDES: Side[] = ["buy", "sell"];
// Marks for outcome markets, which the meta snapshot has no prices for.
const OUTCOME_MARKS = ["0.5", "0.02"];

type Snapshot = MetaPayloads & { perpMarkPxs: string[][]; spotMarkPxs: string[] };
type Chain = "mainnet" | "testnet";
interface Priced {
	market: ListedMarket;
	mark: string;
}

function readJson<T>(path: string): T {
	return JSON.parse(readFileSync(path, "utf8")) as T;
}

// JSON has no NaN or infinities; the Rust side reads these strings back as numbers.
function num(value: number | null): number | string | null {
	if (value === null || Number.isFinite(value)) return value;
	return String(value);
}

const ERROR_KEYS = new Map(Object.entries(ORDER_PLAN_ERRORS).map(([key, reason]) => [reason, key]));

function outcomeOf<T>(run: () => T): { ok: T } | { error: string } | { throws: string } {
	try {
		return { ok: run() };
	} catch (error) {
		if (error instanceof OrderBuildError) return { error: ERROR_KEYS.get(error.reason) ?? error.reason };
		if (error instanceof Error) return { throws: error.message };
		throw error;
	}
}

// Deterministic bytes for createPlanId: the real function runs with getRandomValues stubbed.
function planIdFor(seed: number): string {
	const original = crypto.getRandomValues;
	let state = seed >>> 0;
	crypto.getRandomValues = (<T extends ArrayBufferView>(array: T): T => {
		const bytes = new Uint8Array(array.buffer, array.byteOffset, array.byteLength);
		for (let i = 0; i < bytes.length; i += 1) {
			state = (Math.imul(state, 1_664_525) + 1_013_904_223) >>> 0;
			bytes[i] = state >>> 24;
		}
		return array;
	}) as typeof crypto.getRandomValues;
	try {
		return createPlanId();
	} finally {
		crypto.getRandomValues = original;
	}
}

class Captured extends Error {
	constructor(readonly payload: Record<string, unknown>) {
		super("captured, not sent");
	}
}

// biome-ignore lint/suspicious/noExplicitAny: each SDK method has its own params type.
type Method = (config: any, params: any, opts?: { expiresAfter?: number }) => Promise<unknown>;

async function capture(
	method: Method,
	params: unknown,
	chain: Chain,
	nonce: number,
	expiresAfter?: number,
): Promise<Record<string, unknown>> {
	const account = privateKeyToAccount(TEST_KEY);
	const config = {
		transport: {
			isTestnet: chain === "testnet",
			request(_endpoint: string, payload: Record<string, unknown>): Promise<never> {
				throw new Captured(payload);
			},
		},
		wallet: account,
		nonceManager: () => nonce,
		signatureChainId: "0x66eee" as const,
	};
	try {
		await method(config, structuredClone(params), expiresAfter === undefined ? undefined : { expiresAfter });
	} catch (error) {
		if (error instanceof Captured) return error.payload;
		throw error;
	}
	throw new Error("the SDK returned without sending");
}

async function signed(method: Method, params: unknown, index: number) {
	const chain: Chain = index % 2 === 0 ? "testnet" : "mainnet";
	const nonce = NONCE_BASE + index;
	const expiresAfter = nonce + EXPIRY_WINDOW_MS;
	const payload = await capture(method, params, chain, nonce, expiresAfter);
	return {
		chain,
		nonce,
		expiresAfter,
		actionHash: createL1ActionHash({ action: payload.action as never, nonce, expiresAfter }),
		body: JSON.stringify(payload),
	};
}

// Per kind, the listed markets with the smallest, a middle and the largest szDecimals the fixture
// has, each with its mark; the first outcomes.
function pickMarkets(): Priced[] {
	const { fetchedAt: _, ...snapshot } = readJson<Snapshot & { fetchedAt: string }>(FIXTURES.meta);
	const model = parseMarkets({ ...snapshot, outcomeMeta: readJson(FIXTURES.outcomes) });
	const picked: Priced[] = [];
	for (const kind of ["perp", "builderPerp", "spot"] as const) {
		const bySize = new Map<number, Priced>();
		for (const market of model.markets.filter(isListed)) {
			if (market.kind !== kind || bySize.has(market.szDecimals)) continue;
			const mark =
				market.kind === "spot"
					? snapshot.spotMarkPxs[market.ctxIndex]
					: snapshot.perpMarkPxs[market.dex.index]?.[market.ctxIndex];
			if (mark && Big(mark).gt(0)) bySize.set(market.szDecimals, { market, mark });
		}
		const sizes = [...bySize.keys()].sort((a, b) => a - b);
		const chosen = new Set([sizes[0], sizes[Math.floor(sizes.length / 2)], sizes[sizes.length - 1]]);
		for (const size of chosen) picked.push(bySize.get(size) as Priced);
	}
	const outcomes = model.markets.filter((market) => isListed(market) && market.kind === "outcome");
	OUTCOME_MARKS.forEach((mark, index) => picked.push({ market: outcomes[index], mark }));
	return picked;
}

const times = (mark: string, factor: string) => Big(mark).times(factor).toFixed();

// Sizes worth a given notional at the mark, with digits past the lot so truncation is exercised.
function sizeWorth({ market, mark }: Priced, notional: string): string {
	return Big(notional)
		.div(mark)
		.round(market.szDecimals + 3, 0)
		.toFixed();
}

function lotSize({ market }: Priced, lots: string): string {
	return Big(lots).div(Big(10).pow(market.szDecimals)).toFixed();
}

function minimum({ market }: Priced): string {
	return market.kind === "outcome" ? "1" : "10";
}

function entrySizes(priced: Priced): string[] {
	const min = minimum(priced);
	return [
		sizeWorth(priced, Big(min).div(2).toFixed()),
		sizeWorth(priced, min),
		sizeWorth(priced, Big(min).times("1.001").toFixed()),
		sizeWorth(priced, "250"),
		sizeWorth(priced, "1000000"),
		lotSize(priced, "0.5"),
		"0",
		"-1",
		"abc",
		"",
	];
}

interface Case {
	name: string;
	market: string;
	intent: Record<string, unknown>;
	result: unknown;
	legs?: unknown;
	signed?: unknown;
	planId?: string;
	builder?: boolean;
}

function entryBase(priced: Priced, side: Side) {
	return {
		kind: "entry" as const,
		side,
		orderType: "market" as OrderType,
		sizeValue: sizeWorth(priced, "250"),
		markPx: priced.mark,
		slippageBps: 250,
		reduceOnly: false,
		tif: "Gtc" as LimitTif,
		limitPriceInput: "",
		triggerPriceInput: "",
		scaleStartPriceInput: "",
		scaleEndPriceInput: "",
		scaleLevelsNum: null as number | null,
		tpSlEnabled: false,
		canUseTpSl: false,
		tpPriceInput: "",
		slPriceInput: "",
	};
}

type EntryShape = ReturnType<typeof entryBase>;

function tpslVariants(priced: Priced, side: Side): Partial<EntryShape>[] {
	const up = times(priced.mark, priced.market.kind === "outcome" ? "1.5" : "1.1");
	const down = times(priced.mark, "0.9");
	const [tp, sl] = side === "buy" ? [up, down] : [down, up];
	const on = { tpSlEnabled: true, canUseTpSl: true };
	return [
		{ ...on, tpPriceInput: tp, slPriceInput: sl },
		{ ...on, tpPriceInput: tp },
		{ ...on, slPriceInput: sl },
		{ ...on, tpPriceInput: sl, slPriceInput: tp },
		{ ...on, tpPriceInput: "abc", slPriceInput: "0" },
		{ ...on, tpPriceInput: "1e400", slPriceInput: "1e-400" },
		{ ...on, tpPriceInput: "-5", slPriceInput: sl },
		{ ...on, tpPriceInput: " 1e-30 " },
		{ tpSlEnabled: true, canUseTpSl: false, tpPriceInput: tp, slPriceInput: sl },
		{ tpSlEnabled: false, canUseTpSl: true, tpPriceInput: tp, slPriceInput: sl },
		{ ...on, tpPriceInput: tp, slPriceInput: sl, sizeValue: sizeWorth(priced, Big(minimum(priced)).div(2).toFixed()) },
	];
}

function entryIntents(priced: Priced, side: Side): EntryShape[] {
	const base = entryBase(priced, side);
	const intents: EntryShape[] = [];
	const add = (over: Partial<EntryShape>) => intents.push({ ...base, ...over });
	const near = side === "buy" ? times(priced.mark, "0.98") : times(priced.mark, "1.02");
	const far = side === "buy" ? times(priced.mark, "1.02") : times(priced.mark, "0.98");

	// Market.
	for (const sizeValue of entrySizes(priced)) {
		for (const slippageBps of [0, 250, 7.000000000000001]) add({ orderType: "market", sizeValue, slippageBps });
	}
	for (const markPx of ["", "abc", "0", "-1", "1e-30", "1e40", ` ${priced.mark} `])
		add({ orderType: "market", markPx });
	for (const slippageBps of [500, 10000, 20000, -50, Number.NaN, Number.POSITIVE_INFINITY, 0.123456789012345]) {
		add({ orderType: "market", slippageBps });
	}
	add({ orderType: "market", reduceOnly: true, sizeValue: sizeWorth(priced, "1") });
	add({ orderType: "market", reduceOnly: true });
	for (const tpsl of tpslVariants(priced, side)) add({ orderType: "market", ...tpsl });

	// Limit.
	for (const sizeValue of entrySizes(priced)) add({ orderType: "limit", sizeValue, limitPriceInput: near });
	for (const limitPriceInput of [
		far,
		priced.mark,
		"abc",
		"",
		"0",
		"1e-30",
		"123456789.123456789",
		"0.99999999",
		"1.5",
	]) {
		add({ orderType: "limit", limitPriceInput });
	}
	for (const tif of ["Ioc", "Alo", "FrontendMarket"] as LimitTif[])
		add({ orderType: "limit", tif, limitPriceInput: near });
	add({ orderType: "limit", reduceOnly: true, limitPriceInput: near, sizeValue: sizeWorth(priced, "1") });
	for (const tpsl of tpslVariants(priced, side)) add({ orderType: "limit", limitPriceInput: near, ...tpsl });

	// Stop and take-profit, market and limit.
	const stopTrigger = side === "buy" ? times(priced.mark, "1.05") : times(priced.mark, "0.95");
	const tpTrigger = side === "buy" ? times(priced.mark, "0.95") : times(priced.mark, "1.05");
	for (const [orderType, trigger] of [
		["stopMarket", stopTrigger],
		["stopLimit", stopTrigger],
		["takeProfitMarket", tpTrigger],
		["takeProfitLimit", tpTrigger],
	] as const) {
		const limitPriceInput = times(trigger, side === "buy" ? "1.01" : "0.99");
		for (const sizeValue of [
			sizeWorth(priced, "250"),
			sizeWorth(priced, Big(minimum(priced)).div(2).toFixed()),
			"0",
			"abc",
		]) {
			add({ orderType, sizeValue, triggerPriceInput: trigger, limitPriceInput });
		}
		for (const triggerPriceInput of ["", "abc", "0", "1e-30"]) add({ orderType, triggerPriceInput, limitPriceInput });
		add({ orderType, triggerPriceInput: trigger, limitPriceInput: "" });
		add({ orderType, triggerPriceInput: trigger, limitPriceInput: "abc", reduceOnly: true });
	}

	// Two bad fields at once: which error wins is part of the contract.
	add({ orderType: "market", sizeValue: "abc", markPx: "abc" });
	add({ orderType: "market", sizeValue: "0", slippageBps: Number.NaN, markPx: "" });
	add({ orderType: "limit", sizeValue: "abc", limitPriceInput: "abc" });
	add({ orderType: "limit", limitPriceInput: "abc", tpSlEnabled: true, canUseTpSl: true, tpPriceInput: "1e-30" });
	add({ orderType: "stopLimit", sizeValue: "abc", triggerPriceInput: "abc", limitPriceInput: "abc" });
	add({ orderType: "stopLimit", triggerPriceInput: "abc", limitPriceInput: "abc" });
	add({ orderType: "takeProfitLimit", triggerPriceInput: "abc", limitPriceInput: near });
	return intents;
}

// Scale: every level count on a few markets, a sample elsewhere; lot totals that leave remainders.
function scaleIntents(priced: Priced, side: Side, everyLevel: boolean): EntryShape[] {
	const base = { ...entryBase(priced, side), orderType: "scale" as OrderType };
	const low = times(priced.mark, priced.market.kind === "outcome" ? "0.5" : "0.9");
	const high = times(priced.mark, priced.market.kind === "outcome" ? "1.5" : "1.1");
	const intents: EntryShape[] = [];
	const levels = everyLevel ? Array.from({ length: 19 }, (_, i) => i + 2) : [2, 3, 7, 13, 20];
	for (const scaleLevelsNum of levels) {
		for (const [start, end] of [
			[low, high],
			[high, low],
		]) {
			for (const lots of ["37", "1000003"]) {
				intents.push({
					...base,
					scaleLevelsNum,
					scaleStartPriceInput: start,
					scaleEndPriceInput: end,
					sizeValue: lotSize(priced, lots),
				});
			}
		}
	}
	for (const scaleLevelsNum of [null, 0, 1, 2.5, 19.5, 21, 1e9, -3, Number.NaN, Number.POSITIVE_INFINITY]) {
		intents.push({
			...base,
			scaleLevelsNum,
			scaleStartPriceInput: low,
			scaleEndPriceInput: high,
			sizeValue: lotSize(priced, "1000003"),
		});
	}
	for (const [start, end] of [
		[low, low],
		["abc", high],
		[low, ""],
		["0", high],
		["-1", high],
		[low, "1e40"],
	]) {
		intents.push({
			...base,
			scaleLevelsNum: 5,
			scaleStartPriceInput: start,
			scaleEndPriceInput: end,
			sizeValue: lotSize(priced, "1000003"),
		});
	}
	for (const sizeValue of [lotSize(priced, "3"), lotSize(priced, "4.5"), sizeWorth(priced, "40"), "0", "abc"]) {
		intents.push({ ...base, scaleLevelsNum: 4, scaleStartPriceInput: low, scaleEndPriceInput: high, sizeValue });
	}
	intents.push({ ...base, scaleLevelsNum: 3, scaleStartPriceInput: "abc", scaleEndPriceInput: high, sizeValue: "abc" });
	for (const tif of ["Ioc", "Alo"] as LimitTif[]) {
		intents.push({
			...base,
			tif,
			reduceOnly: true,
			scaleLevelsNum: 3,
			scaleStartPriceInput: low,
			scaleEndPriceInput: high,
			sizeValue: lotSize(priced, "1000003"),
		});
	}
	return intents;
}

function twapIntents(priced: Priced, side: Side): Omit<TwapIntent, "market">[] {
	const base = {
		side,
		sizeValue: sizeWorth(priced, "250"),
		markPx: priced.mark,
		reduceOnly: false,
		minutes: 30,
		randomize: false,
	};
	const intents: Omit<TwapIntent, "market">[] = [];
	for (const sizeValue of entrySizes(priced)) intents.push({ ...base, sizeValue });
	for (const minutes of [
		null,
		0,
		4.4,
		4.5,
		5,
		60,
		1440,
		1440.4,
		1440.5,
		100000,
		-10,
		Number.NaN,
		Number.POSITIVE_INFINITY,
		Number.NEGATIVE_INFINITY,
	]) {
		intents.push({ ...base, minutes });
	}
	for (const markPx of ["", "abc", "0"]) intents.push({ ...base, markPx });
	intents.push({ ...base, reduceOnly: true, randomize: true });
	return intents;
}

function closeIntents(priced: Priced): OrderIntent[] {
	const market = priced.market as PerpLikeMarket & ListedMarket;
	const intents: OrderIntent[] = [];
	for (const isLong of [true, false]) {
		const sizes = [sizeWorth(priced, "250"), sizeWorth(priced, "4"), lotSize(priced, "0.5"), "0", "abc"];
		for (const size of sizes) {
			for (const slippageBps of [0, 250, 7.000000000000001]) {
				const close = { market, size, isLong, markPx: priced.mark, slippageBps };
				intents.push({ kind: "marketClose", ...close }, { kind: "reverse", ...close });
			}
			const price = times(priced.mark, isLong ? "1.02" : "0.98");
			intents.push({ kind: "limitClose", market, size, isLong, price });
		}
		for (const markPx of ["", "abc", "1e-30"]) {
			const close = { market, size: sizeWorth(priced, "250"), isLong, markPx, slippageBps: 250 };
			intents.push({ kind: "marketClose", ...close }, { kind: "reverse", ...close });
		}
		for (const price of ["", "abc", "0", "1e-30"]) {
			intents.push({ kind: "limitClose", market, size: sizeWorth(priced, "250"), isLong, price });
		}
		const tp = times(priced.mark, isLong ? "1.1" : "0.9");
		const sl = times(priced.mark, isLong ? "0.9" : "1.1");
		for (const [tpPriceInput, slPriceInput] of [
			[tp, sl],
			[tp, null],
			[null, sl],
			[null, null],
			["", sl],
			[tp, "abc"],
			["1e-30", sl],
			[sl, tp],
		] as const) {
			intents.push({ kind: "positionTpsl", market, isLong, tpPriceInput, slPriceInput });
		}
		const bad = { market, size: "abc", isLong, markPx: "abc", slippageBps: 250 };
		intents.push({ kind: "marketClose", ...bad }, { kind: "reverse", ...bad });
		intents.push({ kind: "limitClose", market, size: "abc", isLong, price: "abc" });
		intents.push({ kind: "positionTpsl", market, isLong, tpPriceInput: "abc", slPriceInput: "abc" });
	}
	return intents;
}

function swapIntents(priced: Priced): OrderIntent[] {
	const market = priced.market as SpotMarket;
	const intents: OrderIntent[] = [];
	for (const isBuy of [true, false]) {
		for (const sizeValue of entrySizes(priced)) {
			intents.push({ kind: "swap", market, isBuy, sizeValue, markPx: priced.mark, slippageBps: 100 });
		}
		for (const slippageBps of [0, 7.000000000000001, 10000, -10000, -20000, Number.NaN, Number.POSITIVE_INFINITY]) {
			intents.push({
				kind: "swap",
				market,
				isBuy,
				sizeValue: sizeWorth(priced, "250"),
				markPx: priced.mark,
				slippageBps,
			});
		}
		for (const markPx of ["", "abc"]) {
			intents.push({ kind: "swap", market, isBuy, sizeValue: sizeWorth(priced, "250"), markPx, slippageBps: 100 });
		}
		intents.push({ kind: "swap", market, isBuy, sizeValue: "abc", markPx: "abc", slippageBps: 100 });
		intents.push({ kind: "swap", market, isBuy, sizeValue: "abc", markPx: priced.mark, slippageBps: Number.NaN });
	}
	return intents;
}

function serializeIntent(intent: Record<string, unknown>): Record<string, unknown> {
	const { market: _, ...rest } = intent;
	return Object.fromEntries(
		Object.entries(rest).map(([key, value]) => [key, typeof value === "number" ? num(value) : value]),
	);
}

async function orderPlanCases(markets: Priced[]): Promise<Case[]> {
	const cases: Case[] = [];
	const everyLevel = new Set<string>();
	for (const kind of ["perp", "builderPerp", "spot", "outcome"]) {
		const first = markets.find((priced) => priced.market.kind === kind);
		if (first) everyLevel.add(first.market.name);
	}

	async function record(priced: Priced, intent: OrderIntent) {
		const index = cases.length;
		const plan = outcomeOf(() => buildOrderPlan(intent));
		const entry: Case = {
			name: `${intent.kind}${"orderType" in intent ? ` ${intent.orderType}` : ""} #${index}`,
			market: priced.market.name,
			intent: serializeIntent(intent as unknown as Record<string, unknown>),
			result: null,
		};
		if ("ok" in plan) {
			const { orders, grouping, errors } = plan.ok;
			if (errors.length > 0) {
				entry.result = { error: ERROR_KEYS.get(errors[0]) ?? errors[0] };
			} else {
				entry.result = { orders, grouping };
				entry.legs = describePlanLegs(plan.ok);
				const planId = planIdFor(index);
				const builder = index % 3 !== 0;
				const params = {
					orders: assignCloids(orders, planId),
					grouping,
					...(builder ? { builder: DEFAULT_BUILDER_CONFIG } : {}),
				};
				entry.planId = planId;
				entry.builder = builder;
				entry.signed = await signed(order, params, index);
			}
		} else {
			entry.result = plan;
		}
		cases.push(entry);
	}

	for (const priced of markets) {
		const { market } = priced;
		for (const side of SIDES) {
			for (const intent of entryIntents(priced, side)) await record(priced, { ...intent, market });
			for (const intent of scaleIntents(priced, side, everyLevel.has(market.name))) {
				await record(priced, { ...intent, market });
			}
		}
		if (market.kind === "perp" || market.kind === "builderPerp") {
			for (const intent of closeIntents(priced)) await record(priced, intent);
		}
		if (market.kind === "spot") {
			for (const intent of swapIntents(priced)) await record(priced, intent);
		}
	}
	return cases;
}

async function twapCases(markets: Priced[], offset: number): Promise<Case[]> {
	const cases: Case[] = [];
	for (const priced of markets) {
		for (const side of SIDES) {
			for (const shape of twapIntents(priced, side)) {
				const index = offset + cases.length;
				const plan = outcomeOf(() => buildTwapPlan({ ...shape, market: priced.market }));
				const entry: Case = {
					name: `twap #${index}`,
					market: priced.market.name,
					intent: serializeIntent(shape as unknown as Record<string, unknown>),
					result: null,
				};
				if ("ok" in plan && plan.ok.action) {
					entry.result = { twap: plan.ok.action.twap };
					entry.signed = await signed(twapOrder, plan.ok.action, index);
				} else if ("ok" in plan) {
					entry.result = { error: ERROR_KEYS.get(plan.ok.errors[0]) ?? plan.ok.errors[0] };
				} else {
					entry.result = plan;
				}
				cases.push(entry);
			}
		}
	}
	return cases;
}

const SIZE_INPUTS = ["100", "12.345678", "0.01", "1e-9", " 7 ", "", "abc", "0", "-5", "123456789.987654321"];
const SIZE_PRICES = [97123.5, 1, 0.00012345, 3.3333333333333335, 0, -1, Number.NaN, Number.POSITIVE_INFINITY];
const SIZE_DECIMALS = [0, 2, 5, 8];

function sizeFromInputCases() {
	const cases = [];
	for (const sizeMode of ["base", "quote"] as SizeMode[]) {
		for (const sizeInput of SIZE_INPUTS) {
			for (const price of SIZE_PRICES) {
				for (const szDecimals of SIZE_DECIMALS) {
					const input = { sizeInput, sizeMode, price, szDecimals };
					cases.push({ input: { ...input, price: num(price) }, ...outcomeOf(() => getSizeFromInput(input)) });
				}
			}
		}
	}
	return cases;
}

function sizeForPercentCases() {
	const cases = [];
	const balances = [
		{ baseAvailable: 12.3456789, quoteAvailable: 1000.123 },
		{ baseAvailable: 0, quoteAvailable: 0 },
		{ baseAvailable: 0.1 + 0.2, quoteAvailable: 33.33 },
	];
	for (const isSpotMarket of [false, true]) {
		for (const side of SIDES) {
			for (const sizeMode of ["base", "quote"] as SizeMode[]) {
				for (const pct of [0, 25, 33.3, 99.99, 100, Number.NaN]) {
					for (const price of [97123.5, 0.0123, 0, Number.NaN]) {
						for (const maxSize of [0.12345, 1234.5, 0]) {
							for (const spotBalance of balances) {
								for (const szDecimals of [0, 5]) {
									const input = {
										pct,
										isSpotMarket,
										side,
										sizeMode,
										price,
										maxSize,
										spotBalance: { ...spotBalance, baseName: "BASE", quoteName: "USDC" },
										szDecimals,
									};
									cases.push({
										input: { ...input, pct: num(pct), price: num(price), spotBalance },
										...outcomeOf(() => getSizeForPercent(input)),
									});
								}
							}
						}
					}
				}
			}
		}
	}
	return cases;
}

const MAX_SAFE = Number.MAX_SAFE_INTEGER;
const gtc = { limit: { tif: "Gtc" } };
const leg = (over: Record<string, unknown> = {}) => ({
	a: 0,
	b: true,
	p: "95000",
	s: "0.001",
	r: false,
	t: gtc,
	...over,
});
const trig = (triggerPx: string) => ({ trigger: { isMarket: true, triggerPx, tpsl: "sl" } });

// Boundary inputs for every range check the SDK runs and the Rust signing types do not encode.
const VALIDATION_CASES: [string, Record<string, unknown>, number | null][] = [
	["order", { orders: [leg()] }, null],
	["order", { orders: [leg({ p: "0" })] }, null],
	["order", { orders: [leg({ p: "0.000" })] }, null],
	["order", { orders: [leg({ p: `0.${"0".repeat(400)}1` })] }, null],
	["order", { orders: [leg({ p: `0.${"0".repeat(300)}1` })] }, null],
	["order", { orders: [leg({ s: "0" })] }, null],
	["order", { orders: [leg({ t: trig("0") })] }, null],
	["order", { orders: [leg({ t: trig("1") })] }, null],
	["order", { orders: [leg(), leg({ p: "0" })] }, null],
	["order", { orders: [leg({ p: "0", t: trig("0") })] }, null],
	["order", { orders: [leg({ a: MAX_SAFE })] }, null],
	["order", { orders: [leg({ a: MAX_SAFE + 1 })] }, null],
	["order", { orders: [leg()], builder: { b: DEFAULT_BUILDER_CONFIG.b, f: 1000 } }, null],
	["order", { orders: [leg()], builder: { b: DEFAULT_BUILDER_CONFIG.b, f: 1001 } }, null],
	["order", { orders: [leg({ p: "0" })], builder: { b: DEFAULT_BUILDER_CONFIG.b, f: 1001 } }, null],
	["order", { orders: [leg()] }, MAX_SAFE],
	["order", { orders: [leg()] }, MAX_SAFE + 1],
	["modify", { oid: MAX_SAFE, order: leg() }, null],
	["modify", { oid: MAX_SAFE + 1, order: leg() }, null],
	["modify", { oid: 1, order: leg({ p: "0" }) }, null],
	[
		"batchModify",
		{
			modifies: [
				{ oid: 1, order: leg() },
				{ oid: 2, order: leg({ t: trig("0.0") }) },
			],
		},
		null,
	],
	["cancel", { cancels: [{ a: 0, o: MAX_SAFE }] }, null],
	["cancel", { cancels: [{ a: 0, o: MAX_SAFE + 1 }] }, null],
	["cancel", { cancels: [{ a: MAX_SAFE + 1, o: 1 }] }, null],
	["cancelByCloid", { cancels: [{ asset: MAX_SAFE + 1, cloid: "0x00000000000000000000000000000abc" }] }, null],
	["scheduleCancel", { time: MAX_SAFE + 1 }, null],
	["updateLeverage", { asset: 0, isCross: true, leverage: 0 }, null],
	["updateLeverage", { asset: 0, isCross: true, leverage: 1 }, null],
	["updateLeverage", { asset: MAX_SAFE + 1, isCross: false, leverage: 0 }, null],
	["updateIsolatedMargin", { asset: 0, isBuy: true, ntli: -MAX_SAFE }, null],
	["updateIsolatedMargin", { asset: 0, isBuy: true, ntli: -MAX_SAFE - 1 }, null],
	["updateIsolatedMargin", { asset: 0, isBuy: true, ntli: MAX_SAFE + 1 }, null],
	...[0, 4, 5, 1440, 1441, 100000].map((m): [string, Record<string, unknown>, null] => [
		"twapOrder",
		{ twap: { a: 0, b: true, s: "1", r: false, m, t: false } },
		null,
	]),
	["twapOrder", { twap: { a: MAX_SAFE + 1, b: true, s: "1", r: false, m: 1, t: false } }, null],
	["twapCancel", { a: 0, t: MAX_SAFE + 1 }, null],
	["twapCancel", { a: MAX_SAFE + 1, t: 1 }, null],
];

const AGENT_NAMES = [
	"",
	"desktop",
	"a".repeat(16),
	"a".repeat(17),
	`${"a".repeat(16)} valid_until 1766000000000`,
	`${"a".repeat(17)} valid_until 1766000000000`,
	`${"a".repeat(16)} valid_until `,
	`${"a".repeat(10)} valid_until 12x`,
	"🙂".repeat(8),
	`${"🙂".repeat(8)}a`,
	"é".repeat(16),
];

async function validationCases() {
	const {
		cancel,
		cancelByCloid,
		modify,
		batchModify,
		scheduleCancel,
		updateLeverage,
		updateIsolatedMargin,
		twapCancel,
	} = await import("@nktkas/hyperliquid/api/exchange");
	const methods: Record<string, Method> = {
		order,
		modify,
		batchModify,
		cancel,
		cancelByCloid,
		scheduleCancel: (config, params, opts) => scheduleCancel(config, params, opts),
		updateLeverage,
		updateIsolatedMargin,
		twapOrder,
		twapCancel,
	};
	const verdict = async (run: () => Promise<Record<string, unknown>>) => {
		try {
			return { accepted: true, body: JSON.stringify(await run()) };
		} catch (error) {
			const issue = (error as { cause?: { issues?: { path?: { key: unknown }[] }[] } }).cause?.issues?.[0];
			if (!issue) throw error;
			return { accepted: false, path: (issue.path ?? []).map((item) => String(item.key)).join(".") };
		}
	};
	const l1 = [];
	for (const [index, [type, params, expiresAfter]] of VALIDATION_CASES.entries()) {
		const nonce = NONCE_BASE + index;
		l1.push({
			type,
			params,
			nonce,
			expiresAfter,
			...(await verdict(() => capture(methods[type], params, "testnet", nonce, expiresAfter ?? undefined))),
		});
	}
	const agents = [];
	for (const [index, agentName] of AGENT_NAMES.entries()) {
		const nonce = NONCE_BASE + index;
		const params = { agentAddress: "0xDdDdDDdDDdDDdddDDdDdddDDdDdDDddDdDDdDDdD", agentName };
		agents.push({
			type: "approveAgent",
			params,
			nonce,
			...(await verdict(() => capture(approveAgent, params, "mainnet", nonce))),
		});
	}
	return { l1, userSigned: agents };
}

export async function orderPlanVectors() {
	const markets = pickMarkets();
	const plans = await orderPlanCases(markets);
	const twaps = await twapCases(markets, plans.length);
	return {
		source:
			"apps/terminal/src/domain/trade order-intent.ts buildOrderPlan, describePlanLegs, assignCloids, createPlanId (getRandomValues stubbed), twap.ts buildTwapPlan, then @nktkas/hyperliquid order/twapOrder signing the params use-submit-plan.ts sends",
		fixtures: { meta: relative(repo, FIXTURES.meta), outcomeMeta: relative(repo, FIXTURES.outcomes) },
		key: TEST_KEY,
		defaultBuilder: DEFAULT_BUILDER_CONFIG,
		markets: markets.map(({ market, mark }) => ({
			name: market.name,
			kind: market.kind,
			szDecimals: market.szDecimals,
			mark,
		})),
		plans,
		twaps,
	};
}

function sizeForModeToggleCases() {
	const cases = [];
	for (const sizeMode of ["base", "quote"] as SizeMode[]) {
		for (const sizeValue of [0.12345, 1.5, 100, 0.001, 0, -1, Number.NaN]) {
			for (const price of [97123.5, 1, 0.00012345, 3.3333333333333335, 0, Number.NaN]) {
				for (const szDecimals of SIZE_DECIMALS) {
					const input = { sizeValue, sizeMode, price, szDecimals };
					cases.push({
						input: { ...input, sizeValue: num(sizeValue), price: num(price) },
						...outcomeOf(() => getSizeValueForModeToggle(input)),
					});
				}
			}
		}
	}
	return cases;
}

// getOrderPrice returns a double, which may be infinite; carry it the way num() carries inputs.
function numeric(outcome: ReturnType<typeof outcomeOf<number>>) {
	return "ok" in outcome ? { ok: num(outcome.ok) } : outcome;
}

const PRICE_INPUTS = ["97123.5", "0.5", " 42 ", "", "abc", "0", "-3", "1e400", "1e-400"];

function orderPriceCases() {
	const cases = [];
	for (const orderType of [
		"market",
		"limit",
		"stopMarket",
		"stopLimit",
		"takeProfitMarket",
		"takeProfitLimit",
		"twap",
	]) {
		for (const markPx of [97123.5, 0]) {
			for (const input of PRICE_INPUTS) {
				const args = {
					orderType,
					markPx,
					limitPriceInput: input,
					triggerPriceInput: "12.5",
					scaleStartPriceInput: "",
					scaleEndPriceInput: "",
				};
				cases.push({
					input: args,
					...numeric(outcomeOf(() => getOrderPrice(orderType as OrderType, markPx, input, "12.5", "", ""))),
				});
				const swapped = { ...args, limitPriceInput: "12.5", triggerPriceInput: input };
				cases.push({
					input: swapped,
					...numeric(outcomeOf(() => getOrderPrice(orderType as OrderType, markPx, "12.5", input, "", ""))),
				});
			}
		}
	}
	for (const start of PRICE_INPUTS) {
		for (const end of PRICE_INPUTS) {
			const args = {
				orderType: "scale",
				markPx: 1,
				limitPriceInput: "",
				triggerPriceInput: "",
				scaleStartPriceInput: start,
				scaleEndPriceInput: end,
			};
			cases.push({ input: args, ...numeric(outcomeOf(() => getOrderPrice("scale", 1, "", "", start, end))) });
		}
	}
	return cases;
}

function marketPriceCases() {
	const cases = [];
	for (const side of SIDES) {
		for (const markPx of ["97123.456789", "0.000012345", " 5 ", "", "abc", "0", "-2", "1e40"]) {
			for (const slippageBps of [
				0,
				250,
				7.000000000000001,
				0.123456789012345,
				10000,
				-50,
				Number.NaN,
				Number.POSITIVE_INFINITY,
			]) {
				const input = { side, markPx, slippageBps: num(slippageBps) };
				cases.push({ input, ...outcomeOf(() => getMarketPrice(side, markPx, slippageBps)) });
			}
		}
	}
	return cases;
}

export function orderTicketVectors() {
	return {
		source:
			"apps/terminal/src/domain/trade/order size.ts getSizeFromInput, getSizeForPercent, getSizeValueForModeToggle; price.ts getOrderPrice, getMarketPrice",
		sizeFromInput: sizeFromInputCases(),
		sizeForPercent: sizeForPercentCases(),
		sizeForModeToggle: sizeForModeToggleCases(),
		orderPrice: orderPriceCases(),
		marketPrice: marketPriceCases(),
	};
}

export async function orderValidationVectors() {
	return {
		source: "@nktkas/hyperliquid exchange methods: accepted (signed body) or the first validation issue's path",
		key: TEST_KEY,
		signatureChainId: "0x66eee",
		...(await validationCases()),
	};
}

export async function writeOrderVectors(write: (file: string, value: unknown) => void) {
	write("order-plan.json", await orderPlanVectors());
	write("order-ticket.json", orderTicketVectors());
	write("order-validation.json", await orderValidationVectors());
}
