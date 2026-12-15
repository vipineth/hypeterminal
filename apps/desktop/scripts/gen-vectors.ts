import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { relative, resolve } from "node:path";
import type { OutcomeMetaResponse } from "@nktkas/hyperliquid";
import {
	getCoinAssetId,
	getCoinDecimals,
	type Market,
	type MarketModel,
	type MetaPayloads,
	type PerpFirstPayloads,
	parseMarkets,
	type QuoteToken,
} from "@/domain/market/model";
import {
	formatPriceForOrder,
	formatSizeForOrder,
	formatTriggerPxForOrder,
	ORDER_PLAN_ERRORS,
	OrderBuildError,
	type PriceRounding,
	type TpSl,
} from "@/domain/trade/orders";
import type { Side } from "@/lib/trade/types";
import { bookVectorFiles } from "./gen-vectors-book";
import { accountVectors } from "./gen-vectors-account";
import { signingVectors } from "./gen-vectors-signing";

const terminal = resolve(import.meta.dirname, "../../terminal");
const repo = resolve(terminal, "../..");

const FIXTURES = {
	meta: resolve(terminal, "fixtures/hl-mainnet-meta.json"),
	outcomeMainnet: resolve(terminal, "src/domain/market/__fixtures__/outcome-meta-mainnet.json"),
	outcomeTestnet: resolve(terminal, "src/domain/market/__fixtures__/outcome-meta-testnet.json"),
};

const EXTRA_COINS = [
	"#0",
	"#1",
	"#10",
	"#123456",
	"+10",
	"o5",
	"#",
	"#-1",
	"#1.5",
	"# 1",
	"",
	"NOPE",
	"@999999",
	"xyz:NOPE",
];

function readJson<T>(path: string): T {
	return JSON.parse(readFileSync(path, "utf8")) as T;
}

function sortKeys(value: unknown): unknown {
	if (Array.isArray(value)) return value.map(sortKeys);
	if (value && typeof value === "object") {
		return Object.fromEntries(
			Object.keys(value)
				.sort()
				.map((key) => [key, sortKeys((value as Record<string, unknown>)[key])]),
		);
	}
	return value;
}

function write(out: string, file: string, value: unknown) {
	mkdirSync(out, { recursive: true });
	writeFileSync(resolve(out, file), `${JSON.stringify(sortKeys(value), null, "\t")}\n`);
}

// Perp and outcome quotes are typed as QuoteToken but at runtime may hold a whole SpotToken.
// Vectors carry the declared type.
function quoteOf(token: QuoteToken): QuoteToken {
	return { name: token.name, displayName: token.displayName, tokenId: token.tokenId ?? null };
}

function serializeMarket(market: Market) {
	switch (market.kind) {
		case "spot":
			return market;
		case "outcome":
			return { ...market, quote: quoteOf(market.quote) };
		default:
			return {
				...market,
				marginMode: market.marginMode ?? null,
				quote: quoteOf(market.quote),
				dex: { ...market.dex, collateralToken: quoteOf(market.dex.collateralToken) },
			};
	}
}

// getCoinDecimals returns the whole market for listed coins; vectors carry the declared fields.
function decimalsOf(model: MarketModel, coin: string) {
	const decimals = getCoinDecimals(model, coin);
	return decimals ? { priceDecimals: decimals.priceDecimals, szDecimals: decimals.szDecimals } : null;
}

function serializeModel(model: MarketModel) {
	return {
		markets: model.markets.map(serializeMarket),
		listed: model.listed.map((market) => market.name),
		dexes: model.dexes.map((dex) => ({ ...dex, collateralToken: quoteOf(dex.collateralToken) })),
		tokens: model.tokens,
		tokenByIndex: Array.from(model.tokenByIndex, ([index, token]) => ({ index, name: token.name })).sort(
			(a, b) => a.index - b.index,
		),
		tokenByName: Array.from(model.tokenByName, ([name, token]) => ({ name, index: token.index })).sort((a, b) =>
			a.name < b.name ? -1 : a.name > b.name ? 1 : 0,
		),
		questions: Array.from(model.questions.values()).sort((a, b) => a.id - b.id),
		issues: model.issues,
		lookups: lookupCoins(model).map((coin) => ({
			coin,
			assetId: getCoinAssetId(model, coin) ?? null,
			decimals: decimalsOf(model, coin),
		})),
	};
}

interface FixtureInput {
	meta: string;
	outcomeMeta: string | null;
	withoutSpot: boolean;
}

function fixtureCase(name: string, input: FixtureInput) {
	const { fetchedAt: _, ...snapshot } = readJson<MetaPayloads & { fetchedAt: string }>(input.meta);
	const payloads: PerpFirstPayloads = {
		perpDexs: snapshot.perpDexs,
		allPerpMetas: snapshot.allPerpMetas,
		spotMeta: input.withoutSpot ? undefined : snapshot.spotMeta,
		outcomeMeta: input.outcomeMeta ? readJson<OutcomeMetaResponse>(input.outcomeMeta) : undefined,
	};
	const fixtures = {
		meta: relative(repo, input.meta),
		outcomeMeta: input.outcomeMeta ? relative(repo, input.outcomeMeta) : null,
		withoutSpot: input.withoutSpot,
	};
	return { name, input: { fixtures }, model: serializeModel(parseMarkets(payloads)) };
}

function payloadCase(name: string, payloads: PerpFirstPayloads) {
	return { name, input: { payloads }, model: serializeModel(parseMarkets(payloads)) };
}

function lookupCoins(model: MarketModel): string[] {
	const coins = new Set(EXTRA_COINS);
	for (const kind of ["perp", "builderPerp", "spot", "outcome"] as const) {
		for (const market of model.markets.filter((market) => market.kind === kind).slice(0, 3)) coins.add(market.name);
	}
	return [...coins];
}

function token(index: number, name: string, extra: Record<string, unknown> = {}) {
	return {
		name,
		szDecimals: 2,
		weiDecimals: 8,
		index,
		tokenId: `0x${index.toString(16).padStart(32, "0")}`,
		isCanonical: false,
		evmContract: null,
		fullName: null,
		deployerTradingFeeShare: "0.0",
		...extra,
	};
}

function asset(name: string, extra: Record<string, unknown> = {}) {
	return { name, szDecimals: 3, maxLeverage: 20, marginTableId: 20, ...extra };
}

function perpMeta(collateralToken: number, universe: unknown[]) {
	return { universe, marginTables: [], collateralToken };
}

// Hand-written inputs only: the expected model still comes from running parseMarkets.
const ISSUE_PAYLOADS = {
	perpDexs: [null, { name: "abc" }, { name: "" }, { name: "def" }, { name: "ghi" }, null],
	allPerpMetas: [
		perpMeta(0, [
			asset("BTC", { szDecimals: 5, maxLeverage: 40 }),
			asset("ETH", { marginMode: "weird" }),
			asset("abc:X"),
			asset("BTC"),
			asset("SOL", { onlyIsolated: true }),
			asset("DOGE", { isDelisted: true, deployerFeeScale: "", growthMode: "enabled" }),
			asset("X", { deployerFeeScale: " 0.5 ", marginMode: "strictIsolated", onlyIsolated: true }),
			asset("Y", { deployerFeeScale: "-1", marginMode: "noCross" }),
			asset("Z", { deployerFeeScale: "abc", growthMode: "disabled", szDecimals: 0 }),
			asset("W", { deployerFeeScale: "1e2", szDecimals: 6 }),
			asset("V", { deployerFeeScale: "0.1111", szDecimals: 7, isDelisted: false }),
		]),
		perpMeta(4, [asset("abc:FOO"), asset("FOO"), asset("abc:BAR", { isDelisted: true })]),
		perpMeta(0, [asset(":ORPHAN")]),
		perpMeta(99, [asset("def:LOST")]),
		perpMeta(0, [asset("ghi:A")]),
	],
	spotMeta: {
		tokens: [
			token(0, "USDX", { szDecimals: 8, isCanonical: true }),
			token(1, "PURR", {
				szDecimals: 0,
				isCanonical: true,
				evmContract: { address: "0x01", evm_extra_wei_decimals: 13 },
			}),
			token(1, "DUP"),
			token(2, "UBTC", { fullName: "Unit Bitcoin", szDecimals: 5 }),
			token(3, "USDT0", { evmContract: { address: "0x03", evm_extra_wei_decimals: -2 } }),
			token(4, "UETH", { fullName: "Unit Ethereum", deployerLabel: "unit" }),
			token(5, "ETH", { deployerLabel: null }),
			token(6, "USOL", { fullName: "Unit Solana" }),
			token(7, "USOL", { fullName: "Unit Solana 2" }),
			token(8, "USDC", { szDecimals: 8 }),
		],
		universe: [
			{ tokens: [1, 0], name: "PURR/USDC", index: 0, isCanonical: true },
			{ tokens: [2, 0], name: "@1", index: 1, isCanonical: false },
			{ tokens: [9, 0], name: "@2", index: 2, isCanonical: false },
			{ tokens: [9, 10], name: "@3", index: 3, isCanonical: false },
			{ tokens: [3, 0], name: "WRONG", index: 4, isCanonical: false },
			{ tokens: [1, 0], name: "PURR/USDC", index: 5, isCanonical: false },
			{ tokens: [4, 8], name: "@6", index: 6, isCanonical: false },
			{ tokens: [5, 0], name: "@1", index: 1, isCanonical: false },
			{ tokens: [6, 3], name: "@7", index: 7, isCanonical: false },
			{ tokens: [7, 0], name: "@8", index: 8, isCanonical: false },
		],
	},
} as unknown as PerpFirstPayloads;

function outcome(id: number, name: string, description: string, sides: string[], extra: Record<string, unknown> = {}) {
	return {
		outcome: id,
		name,
		description,
		sideSpecs: sides.map((side) => ({ name: side })),
		quoteToken: "USDC",
		...extra,
	};
}

function question(
	id: number,
	name: string,
	description: string,
	named: number[],
	fallback: number,
	settled: number[] = [],
) {
	return {
		question: id,
		name,
		description,
		fallbackOutcome: fallback,
		namedOutcomes: named,
		settledNamedOutcomes: settled,
	};
}

const OUTCOME_EDGE_PAYLOADS = {
	perpDexs: [null],
	allPerpMetas: [perpMeta(0, [asset("BTC")])],
	spotMeta: { tokens: [token(0, "USDC", { szDecimals: 8 })], universe: [] },
	outcomeMeta: {
		outcomes: [
			outcome(1, "template:priceBucketRange", "index:", ["Yes", "No"]),
			outcome(2, "Bucket", "index:1", ["Yes", "No"]),
			outcome(3, "Bucket", "index:3", ["Yes", "No"]),
			outcome(4, "Bucket", "index:4", ["Yes", "No"]),
			outcome(5, "Bucket", "index:1.5", ["Yes", "No"]),
			outcome(6, "Bucket", "index: 2 ", ["Yes", "No"]),
			outcome(7, "Bucket", "index:-1", ["Yes", "No"]),
			outcome(8, "Fallback", "", ["Yes", "No"]),
			outcome(10, "template:binaryPrice12", "perp:BTC|threshold:100000|time:20261001-1600", [
				"template:Yes",
				"template:No",
			]),
			outcome(11, "template:binaryPrice", "perp:|threshold:1|time:20261001-1600", ["Yes", "No"]),
			outcome(12, "template:sportsContestWinner", "participantA:Lions|participantB:Tigers|competition:", [
				"{participantA}",
				"{participantB}",
				"{missing}",
			]),
			outcome(13, "template:sportsContestWinner", "participantA: Lions |participantB:Tigers", [
				"template:{missing} wins",
				"",
				"Draw",
			]),
			outcome(14, "Some outcome", "class:priceBinary|underlying:ETH|targetPrice:4000|expiry:20261001-1600", [
				"Yes",
				"No",
			]),
			outcome(15, "Some outcome", "class:priceBucket|underlying:ETH|priceThresholds:3000,3500|expiry:20261001-1600", [
				"Lo",
				"Hi",
			]),
			outcome(16, "template:unknownThing", "a:b|:nokey|novalue|k:v:w|k:last", ["Yes", "No"], { quoteToken: "USDH" }),
			outcome(17, "template:policyRateDecision3", "institution:Fed|decisionLabel:Cut 25", ["{decisionLabel}", "No"]),
			outcome(18, "template:aiModelHeadToHead", "modelA:Alpha|modelB:Beta|dateTime:20261001-1600", [
				"{modelA}",
				"{modelB}",
			]),
			outcome(19, "template:sportsSpread", "participantA:A|participantB:B|spread:-3.5", ["{x}", "{y}"]),
			outcome(20, "template:sportsTotal", "participantA:A|participantB:B|line:210.5|scheduledStart:20261001-1600", [
				"Over",
				"Under",
			]),
			outcome(21, "template:sportsScalarMarket", "measure:Goals|low:0|high:10", ["Lo", "Hi"]),
			outcome(22, "template:companyNextExecutive", "company:Acme|role:CEO|deadline:20270101-0000", ["Yes", "No"]),
			outcome(23, "template:awardWinner", "award:Best Picture|period:2026", ["Yes", "No"]),
			outcome(24, "template:sportsTournamentWinner", "competition:Cup|season:2026", ["Yes", "No"]),
			outcome(25, "template:scalarPrice", "perp:BTC|low:1|high:2|time:20261001-1600", ["Lo", "Hi"]),
			outcome(26, "template:priceTouch", "perp:BTC|target:1|time:20261001-1600", ["Yes", "No"]),
			outcome(27, "Recurring Fallback", "", ["Yes", "No"]),
			outcome(29, "template fallback", "", ["Yes", "No"]),
			outcome(28, "template:companyIpoFirstDayMarketCap", "company:Acme|marketCapThresholdB:10", ["Yes", "No"]),
		],
		questions: [
			question(
				100,
				"Bucket question",
				"class:priceBucket|underlying:BTC|priceThresholds:90000,100000,110000|expiry:20261001-1600",
				[1, 2, 3, 4, 5, 6, 7],
				8,
			),
			question(
				101,
				"template:sportsContestResult",
				"participantA:Lions|participantB:Tigers|scheduledStart:20261001-1600",
				[12, 13],
				29,
				[13],
			),
			question(
				100,
				"Bucket question duplicate",
				"class:priceBucket|underlying:BTC|priceThresholds:1,2|expiry:20261001-1600",
				[1, 2, 3],
				9,
			),
		],
	},
} as unknown as PerpFirstPayloads;

function marketModelVectors() {
	return {
		source: "apps/terminal/src/domain/market/model.ts parseMarkets, getCoinAssetId, getCoinDecimals",
		cases: [
			fixtureCase("mainnet", { meta: FIXTURES.meta, outcomeMeta: FIXTURES.outcomeMainnet, withoutSpot: false }),
			fixtureCase("mainnet with testnet outcomes", {
				meta: FIXTURES.meta,
				outcomeMeta: FIXTURES.outcomeTestnet,
				withoutSpot: false,
			}),
			fixtureCase("mainnet perps without spot meta", { meta: FIXTURES.meta, outcomeMeta: null, withoutSpot: true }),
			payloadCase("every parse issue", ISSUE_PAYLOADS),
			payloadCase("outcome edge cases", OUTCOME_EDGE_PAYLOADS),
			payloadCase("empty", { perpDexs: [], allPerpMetas: [] }),
		],
	};
}

// Order number inputs: strings as a user or a feed would hand them over, plus null.
const ORDER_NUMBER_INPUTS: (string | null)[] = [
	"97123.456789",
	"97123.5",
	"99999.5",
	"99999.9999",
	"100000.4",
	"123456.789",
	"1",
	"1.0",
	"10",
	"100",
	"1234567",
	"0.1",
	"0.5",
	"1.5",
	"0.123456789",
	"1.23456789",
	"12.3456789",
	"0.00012345678",
	"0.000012345",
	"0.0000123456789",
	"0.00000001",
	"0.000000015",
	"0.000000001",
	"0.99999",
	"0.999995",
	"0.99999999",
	"0.00001",
	"0.000005",
	"0.000015",
	"0.50001",
	"0.123455",
	"1.00001",
	" 42.5 ",
	"4.2e3",
	"4.2E-3",
	".5",
	"5.",
	"000123.4500",
	"1e15",
	"123456789012.123456",
	"99999999999999.99",
	"9999999999999999",
	"0.1234567890123456789012345678901234",
	"1e-30",
	"1e-7",
	"9.99999999",
	"999999.5",
	"99999.99999999999999999999",
	"0.0000099999",
	"99999999999999999.5",
	"12345678901234567.123456789",
	"123456789012345678901234567890",
	"123456789012345678901234567890.5",
	"1.23456789e25",
	"1e40",
	"1e100",
	"",
	"   ",
	null,
	"abc",
	"-1",
	"-0.5",
	"0",
	"-0",
	"0.0",
	"+5",
	"1e",
	"e5",
	"1_000",
	"0x10",
	"NaN",
	"Infinity",
	"1,5",
	"--1",
	"1.2.3",
];

interface PricedMarket {
	kind: Market["kind"];
	szDecimals: number;
}

const ERROR_KEYS = new Map(Object.entries(ORDER_PLAN_ERRORS).map(([key, reason]) => [reason, key]));

function outcomeOf(format: () => string) {
	try {
		return { out: format() };
	} catch (error) {
		if (error instanceof OrderBuildError) return { error: ERROR_KEYS.get(error.reason) };
		throw error;
	}
}

// Every (kind, szDecimals) pair the mainnet fixture actually lists.
function pricedMarkets(): PricedMarket[] {
	const { fetchedAt: _, ...snapshot } = readJson<MetaPayloads & { fetchedAt: string }>(FIXTURES.meta);
	const model = parseMarkets({ ...snapshot, outcomeMeta: readJson<OutcomeMetaResponse>(FIXTURES.outcomeMainnet) });
	const seen = new Map<string, PricedMarket>();
	for (const { kind, szDecimals } of model.markets) seen.set(`${kind}:${szDecimals}`, { kind, szDecimals });
	// Edges no listed market hits yet: no price decimals left on spot, and szDecimals past perp's 6.
	for (const extra of [
		{ kind: "spot", szDecimals: 8 },
		{ kind: "perp", szDecimals: 6 },
		{ kind: "perp", szDecimals: 7 },
	] as const) {
		seen.set(`${extra.kind}:${extra.szDecimals}`, extra);
	}
	const order = ["perp", "builderPerp", "spot", "outcome"];
	return [...seen.values()].sort(
		(a, b) => order.indexOf(a.kind) - order.indexOf(b.kind) || a.szDecimals - b.szDecimals,
	);
}

const SIDES: Side[] = ["buy", "sell"];

function orderPriceVectors(markets: readonly PricedMarket[]) {
	const groups = [];
	for (const market of markets) {
		for (const side of SIDES) {
			for (const rounding of ["passive", "aggressive"] as PriceRounding[]) {
				groups.push({
					fn: "formatPriceForOrder",
					market,
					side,
					rounding,
					cases: ORDER_NUMBER_INPUTS.map((price) => ({
						in: price,
						...outcomeOf(() => formatPriceForOrder(price, market as Market, side, rounding)),
					})),
				});
			}
			for (const tpsl of ["tp", "sl"] as TpSl[]) {
				groups.push({
					fn: "formatTriggerPxForOrder",
					market,
					side,
					tpsl,
					cases: ORDER_NUMBER_INPUTS.map((price) => ({
						in: price,
						...outcomeOf(() => formatTriggerPxForOrder(price, market as Market, side, tpsl)),
					})),
				});
			}
		}
	}
	return { source: "apps/terminal/src/domain/trade/orders.ts formatPriceForOrder, formatTriggerPxForOrder", groups };
}

function orderSizeVectors(markets: readonly PricedMarket[]) {
	const groups = markets.map((market) => ({
		fn: "formatSizeForOrder",
		market,
		cases: ORDER_NUMBER_INPUTS.map((size) => ({
			in: size,
			...outcomeOf(() => formatSizeForOrder(size, market as Market)),
		})),
	}));
	return { source: "apps/terminal/src/domain/trade/orders.ts formatSizeForOrder", groups };
}

export async function main(out: string) {
	write(out, "market-model.json", marketModelVectors());
	const markets = pricedMarkets();
	write(out, "order-price.json", orderPriceVectors(markets));
	write(out, "order-size.json", orderSizeVectors(markets));
	write(out, "signing.json", await signingVectors());
	for (const [file, value] of Object.entries(bookVectorFiles())) write(out, file, value);
	write(out, "link.json", (await import("./gen-vectors-link")).linkVectors());
	write(out, "selector.json", (await import("./gen-vectors-selector")).selectorVectors());
	await (await import("./gen-vectors-orders")).writeOrderVectors((file, value) => write(out, file, value));
	for (const [file, vectors] of Object.entries(accountVectors())) write(out, file, vectors);
	write(out, "order-form.json", (await import("./gen-vectors-form")).orderFormVectors());
	write(out, "order-result.json", (await import("./gen-vectors-result")).orderResultVectors());
}
