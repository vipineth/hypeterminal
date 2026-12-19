// Order form vectors: the web's own validatePerpOrder / validateSpotOrder over a grid of ticket
// states, plus the order-types.ts predicates and labels for every order type. Inputs are the
// shapes use-order-validation.ts hands the stacks; numbers come from toNumber like the hooks.
// Activates the English catalog, as the app does, so messages are the shipped copy.
import "@/lib/i18n";
import { ORDER_TYPES, type OrderType } from "@/config/trade";
import { type PerpOrderContext, validatePerpOrder } from "@/lib/errors/stacks/perp-order";
import { type SpotOrderContext, validateSpotOrder } from "@/lib/errors/stacks/spot-order";
import { toNumber } from "@/lib/trade/numbers";
import {
	canUseTpSl,
	getAdvancedOrderTypeLabel,
	isAdvancedOrderType,
	isMarketExecutionOrderType,
	isScaleOrderType,
	isStopOrderType,
	isTakeProfitOrderType,
	isTakerOrderType,
	isTriggerOrderType,
	isTwapOrderType,
	usesLimitPrice,
	usesTriggerPrice,
} from "@/lib/trade/order-types";
import type { Side } from "@/lib/trade/types";

const PERP_IDS = [
	"wallet-not-connected",
	"wallet-loading",
	"collateral-pending",
	"no-balance",
	"no-market",
	"market-not-ready",
	"market-delisted",
	"signer-not-ready",
	"no-mark-price",
	"enter-limit-price",
	"enter-trigger-price",
	"enter-size",
	"min-order-notional",
	"exceeds-max-size",
	"enter-tpsl-price",
	"tpsl-live-mark",
	"tp-price-invalid",
	"sl-price-invalid",
	"trigger-live-mark",
	"trigger-price-crossed",
	"enter-price-range",
	"scale-levels-range",
	"scale-start-end-differ",
	"scale-level-min-notional",
	"twap-minutes-range",
	"twap-min-notional",
];

const SPOT_IDS = [
	"wallet-not-connected",
	"wallet-loading",
	"collateral-pending",
	"no-balance",
	"no-market",
	"market-not-ready",
	"signer-not-ready",
	"spot-enter-limit-price",
	"spot-enter-size",
	"spot-min-order-notional",
	"spot-insufficient-quote",
	"spot-insufficient-base",
];

const TPSL_MESSAGES = ["TP", "SL"].flatMap((leg) => [
	`Enter a valid ${leg} price`,
	...["limit price", "mark"].flatMap((ref) => [`${leg} must be above ${ref}`, `${leg} must be below ${ref}`]),
]);

const TRIGGER_MESSAGES = [
	"Enter a valid trigger price",
	"Stop trigger must be above mark",
	"Stop trigger must be below mark",
	"Take profit trigger must be below mark",
	"Take profit trigger must be above mark",
];

const SIDES: Side[] = ["buy", "sell"];

/** The flags use-trade-ticket derives from the order type. */
function typeFlags(orderType: OrderType) {
	return {
		orderType,
		usesLimitPrice: usesLimitPrice(orderType),
		usesTriggerPrice: usesTriggerPrice(orderType),
		stopOrder: isStopOrderType(orderType),
		scaleOrder: isScaleOrderType(orderType),
		twapOrder: isTwapOrderType(orderType),
		canUseTpSl: canUseTpSl(orderType),
	};
}

const BASE = {
	isConnected: true,
	isWalletLoading: false,
	availableBalance: 1000,
	collateralPending: false,
	hasMarket: true,
	hasAssetIndex: true,
	needsAgentApproval: false,
	isReadyToTrade: true,
	price: 100,
	sizeValue: 1,
	orderValue: 100,
	side: "buy" as Side,
	usesLimitPrice: true,
};

const PERP: PerpOrderContext = {
	...BASE,
	orderType: "limit",
	isDelisted: false,
	markPx: 100,
	maxSize: 10,
	usesTriggerPrice: false,
	triggerPriceNum: null,
	triggerPriceInput: "",
	stopOrder: false,
	scaleOrder: false,
	twapOrder: false,
	scaleStartPriceNum: null,
	scaleEndPriceNum: null,
	scaleLevelsNum: null,
	twapMinutesNum: null,
	tpSlEnabled: false,
	canUseTpSl: true,
	tpPriceInput: "",
	slPriceInput: "",
	limitPriceInput: "100",
	liveMarkPx: "100",
	szDecimals: 2,
};

const SPOT: SpotOrderContext = {
	...BASE,
	baseAvailable: 10,
	quoteAvailable: 1000,
	baseToken: "HYPE",
	quoteToken: "USDC",
};

const BAD_BASE: Partial<PerpOrderContext> = {
	isConnected: false,
	isWalletLoading: true,
	availableBalance: 0,
	collateralPending: true,
	hasMarket: false,
	hasAssetIndex: false,
	isReadyToTrade: false,
	price: 0,
	sizeValue: 0,
	orderValue: 5,
};

/** JSON has no NaN or Infinity; write them as strings so they stay apart from null. */
function encode(value: unknown): unknown {
	if (typeof value === "number" && !Number.isFinite(value)) return String(value);
	if (Array.isArray(value)) return value.map(encode);
	if (value && typeof value === "object") {
		return Object.fromEntries(Object.entries(value).map(([key, v]) => [key, encode(v)]));
	}
	return value;
}

type Result = { valid: boolean; canSubmit: boolean; needsApproval: boolean; errors: { id: string; message: string }[] };

function outcome(run: () => Result) {
	try {
		const r = run();
		return {
			out: {
				valid: r.valid,
				canSubmit: r.canSubmit,
				needsApproval: r.needsApproval,
				errors: r.errors.map(({ id, message }) => ({ id, message })),
			},
		};
	} catch (error) {
		return { throws: String(error) };
	}
}

function perpCases() {
	const cases: { name: string; input: PerpOrderContext }[] = [];
	const add = (name: string, over: Partial<PerpOrderContext>) => cases.push({ name, input: { ...PERP, ...over } });

	add("valid limit", {});
	for (const orderType of ORDER_TYPES) {
		for (const side of SIDES) add(`type ${orderType} ${side}`, { ...typeFlags(orderType), side });
	}

	add("approval short-circuit valid", { needsAgentApproval: true });
	add("approval short-circuit with errors", { ...BAD_BASE, isDelisted: true, needsAgentApproval: true });

	add("not connected", { isConnected: false });
	add("wallet loading", { isWalletLoading: true });
	add("collateral pending", { collateralPending: true });
	add("no market", { hasMarket: false });
	add("market not ready", { hasAssetIndex: false });
	add("signer not ready", { isReadyToTrade: false });
	add("delisted", { isDelisted: true });
	for (const availableBalance of [0, -1, Number.NaN, 0.01, Number.POSITIVE_INFINITY]) {
		add(`balance ${availableBalance}`, { availableBalance });
	}

	for (const markPx of [0, -1, Number.NaN, 100]) {
		add(`market mark ${markPx}`, { ...typeFlags("market"), markPx });
		add(`limit mark ${markPx}`, { markPx });
	}

	for (const price of [0, -1, Number.NaN, 0.0001]) {
		add(`limit price ${price}`, { price });
		add(`no limit price ${price}`, { price, usesLimitPrice: false });
	}

	for (const triggerPriceNum of [null, 0, -1, Number.NaN, Number.POSITIVE_INFINITY, 105]) {
		add(`trigger num ${triggerPriceNum}`, { usesTriggerPrice: true, triggerPriceNum });
		add(`trigger num ${triggerPriceNum} unused`, { triggerPriceNum });
	}

	for (const sizeValue of [0, -1, Number.NaN, 10, 10.0001]) add(`size ${sizeValue}`, { sizeValue });
	for (const maxSize of [0.5, 1, 0, Number.NaN]) add(`max size ${maxSize}`, { maxSize });
	for (const orderValue of [0, -5, 5, 9.999999, 10, Number.NaN, Number.POSITIVE_INFINITY]) {
		add(`order value ${orderValue}`, { orderValue });
	}

	// TP/SL against the limit (fills before the mark) and the mark, both sides.
	const tpsl = ["", "120", "80", "100", "0.0000001", "abc", " 120 ", "-5"];
	for (const side of SIDES) {
		for (const uses of [true, false]) {
			for (const liveMarkPx of ["110", "90", null]) {
				for (const tpPriceInput of tpsl) {
					for (const slPriceInput of tpsl) {
						add(`tpsl ${side} limit=${uses} mark=${liveMarkPx} tp=${tpPriceInput} sl=${slPriceInput}`, {
							side,
							usesLimitPrice: uses,
							liveMarkPx,
							tpSlEnabled: true,
							tpPriceInput,
							slPriceInput,
						});
					}
				}
			}
		}
	}
	for (const limitPriceInput of ["abc", "", "100.123456", "95", "105"]) {
		for (const side of SIDES) {
			add(`tpsl limit input ${limitPriceInput} ${side}`, {
				side,
				limitPriceInput,
				tpSlEnabled: true,
				tpPriceInput: "102",
				slPriceInput: "98",
			});
		}
	}
	add("tpsl disabled with crossed input", { tpSlEnabled: false, tpPriceInput: "80", slPriceInput: "120" });
	add("tpsl not allowed", { tpSlEnabled: true, canUseTpSl: false });
	add("tpsl not allowed crossed", { tpSlEnabled: true, canUseTpSl: false, tpPriceInput: "80" });
	add("tpsl szDecimals 5", { tpSlEnabled: true, szDecimals: 5, tpPriceInput: "100.01", liveMarkPx: "100" });
	for (const liveMarkPx of ["", "abc"]) {
		add(`tpsl malformed mark ${JSON.stringify(liveMarkPx)}`, { tpSlEnabled: true, tpPriceInput: "120", liveMarkPx });
	}

	// Trigger entries: a stop fires on a move against the entry side, a take profit with it.
	const triggers = ["", "120", "80", "100", "0.0000001", "abc", " 120 ", "-5"];
	for (const orderType of ["stopMarket", "stopLimit", "takeProfitMarket", "takeProfitLimit"] as const) {
		for (const side of SIDES) {
			for (const liveMarkPx of ["100", null]) {
				for (const triggerPriceInput of triggers) {
					add(`trigger ${orderType} ${side} mark=${liveMarkPx} px=${triggerPriceInput}`, {
						...typeFlags(orderType),
						side,
						liveMarkPx,
						triggerPriceInput,
						triggerPriceNum: toNumber(triggerPriceInput),
					});
				}
			}
		}
	}
	add("trigger input without flag", { triggerPriceInput: "80" });
	add("trigger malformed mark", {
		usesTriggerPrice: true,
		triggerPriceInput: "120",
		triggerPriceNum: 120,
		liveMarkPx: "abc",
	});

	// Scale.
	const scale = { ...typeFlags("scale"), scaleStartPriceNum: 100, scaleEndPriceNum: 90, scaleLevelsNum: 5 };
	for (const scaleLevelsNum of [
		null,
		Number.NaN,
		Number.POSITIVE_INFINITY,
		Number.NEGATIVE_INFINITY,
		-3,
		0,
		1,
		1.4,
		1.5,
		2,
		10,
		11,
		20,
		20.5,
		21,
		1000,
	]) {
		add(`scale levels ${scaleLevelsNum}`, { ...scale, scaleLevelsNum });
	}
	const ends = [null, 0, -5, Number.NaN, Number.POSITIVE_INFINITY, 100, 90];
	for (const scaleStartPriceNum of ends) {
		for (const scaleEndPriceNum of ends) {
			add(`scale range ${scaleStartPriceNum}..${scaleEndPriceNum}`, {
				...scale,
				scaleStartPriceNum,
				scaleEndPriceNum,
			});
		}
	}
	for (const [sizeValue, scaleLevelsNum, scaleStartPriceNum, scaleEndPriceNum] of [
		[1, 10, 100, 200],
		[1, 11, 100, 200],
		[1, 10, 200, 100],
		[1, 10, 99.99, 200],
		[0.5, 5, 100, 110],
		[0.4999, 5, 100, 110],
		[0, 10, 1, 2],
		[-1, 10, 1, 2],
		[Number.NaN, 10, 100, 200],
		[Number.POSITIVE_INFINITY, 10, 100, 200],
		[1, 1, 1, 2],
		[0.3, 3, 100, 120],
	]) {
		add(`scale notional size=${sizeValue} levels=${scaleLevelsNum} ${scaleStartPriceNum}..${scaleEndPriceNum}`, {
			...scale,
			sizeValue,
			scaleLevelsNum,
			scaleStartPriceNum,
			scaleEndPriceNum,
		});
	}
	add("scale flags off with bad scale input", { scaleStartPriceNum: 0, scaleLevelsNum: 1 });

	// TWAP.
	for (const twapMinutesNum of [
		null,
		Number.NaN,
		Number.POSITIVE_INFINITY,
		-1,
		0,
		4,
		4.4,
		4.5,
		5,
		60,
		1440,
		1440.4,
		1440.5,
		1441,
	]) {
		for (const orderValue of [0, 49.99, 50, 600, 14400, Number.NaN]) {
			add(`twap minutes=${twapMinutesNum} value=${orderValue}`, {
				...typeFlags("twap"),
				twapMinutesNum,
				orderValue,
			});
		}
	}
	add("twap flag off with bad minutes", { twapMinutesNum: 1 });

	// Several failures at once: the sort decides the order, not the validator list.
	add("everything wrong", {
		...BAD_BASE,
		...typeFlags("market"),
		isDelisted: true,
		markPx: 0,
		maxSize: -1,
		usesTriggerPrice: true,
		tpSlEnabled: true,
		scaleOrder: true,
		twapOrder: true,
		twapMinutesNum: 1,
	});
	add("delisted before connection", { isDelisted: true, isConnected: false });
	add("twap before signer and mark", {
		...typeFlags("market"),
		twapOrder: true,
		twapMinutesNum: 5,
		orderValue: 20,
		isReadyToTrade: false,
		markPx: 0,
	});
	add("tpsl crossed with input errors", {
		price: 0,
		sizeValue: 0,
		tpSlEnabled: true,
		tpPriceInput: "80",
		slPriceInput: "120",
	});
	add("trigger crossed and scale and twap", {
		usesTriggerPrice: true,
		triggerPriceNum: 80,
		triggerPriceInput: "80",
		stopOrder: true,
		scaleOrder: true,
		twapOrder: true,
		twapMinutesNum: 2000,
	});

	return cases.map(({ name, input }) => ({ name, input, ...outcome(() => validatePerpOrder(input)) }));
}

function spotCases() {
	const cases: { name: string; input: SpotOrderContext }[] = [];
	const add = (name: string, over: Partial<SpotOrderContext>) => cases.push({ name, input: { ...SPOT, ...over } });

	add("valid buy", {});
	add("valid sell", { side: "sell" });
	add("approval short-circuit valid", { needsAgentApproval: true });
	add("approval short-circuit with errors", { ...BAD_BASE, needsAgentApproval: true });
	add("not connected", { isConnected: false });
	add("wallet loading", { isWalletLoading: true });
	add("collateral pending", { collateralPending: true });
	add("no balance", { availableBalance: 0 });
	add("no balance NaN", { availableBalance: Number.NaN });
	add("no market", { hasMarket: false });
	add("market not ready", { hasAssetIndex: false });
	add("signer not ready", { isReadyToTrade: false });
	for (const price of [0, -1, Number.NaN]) {
		add(`limit price ${price}`, { price });
		add(`market price ${price}`, { price, usesLimitPrice: false });
	}
	for (const side of SIDES) {
		for (const orderValue of [0, -5, 5, 10, 999.99, 1000, 1000.01, Number.NaN, Number.POSITIVE_INFINITY]) {
			add(`${side} value ${orderValue}`, { side, orderValue });
		}
		for (const sizeValue of [0, -1, 9.99, 10, 10.5, Number.NaN]) add(`${side} size ${sizeValue}`, { side, sizeValue });
		for (const [baseAvailable, quoteAvailable] of [
			[0, 0],
			[Number.NaN, Number.NaN],
			[-1, -1],
		]) {
			add(`${side} available ${baseAvailable}/${quoteAvailable}`, { side, baseAvailable, quoteAvailable });
		}
	}
	add("empty token names", { orderValue: 2000, baseToken: "", quoteToken: "" });
	add("sell empty base name", { side: "sell", sizeValue: 20, baseToken: "" });
	add("everything wrong buy", { ...BAD_BASE, orderValue: 5000 });
	add("everything wrong sell", { ...BAD_BASE, side: "sell", sizeValue: 50, orderValue: 5 });
	add("input before balance", { price: 0, orderValue: 5000 });

	return cases.map(({ name, input }) => ({ name, input, ...outcome(() => validateSpotOrder(input)) }));
}

function orderTypeTable() {
	return ORDER_TYPES.map((orderType) => ({
		orderType,
		isStop: isStopOrderType(orderType),
		isTakeProfit: isTakeProfitOrderType(orderType),
		isTrigger: isTriggerOrderType(orderType),
		isScale: isScaleOrderType(orderType),
		isTwap: isTwapOrderType(orderType),
		usesLimitPrice: usesLimitPrice(orderType),
		usesTriggerPrice: usesTriggerPrice(orderType),
		canUseTpSl: canUseTpSl(orderType),
		isTaker: isTakerOrderType(orderType),
		isMarketExecution: isMarketExecutionOrderType(orderType),
		label: isAdvancedOrderType(orderType) ? getAdvancedOrderTypeLabel(orderType) : null,
	}));
}

type Case = ReturnType<typeof perpCases>[number] | ReturnType<typeof spotCases>[number];

/** Fails the run unless every validator both fails and passes somewhere, and every message shows. */
function assertCoverage(stack: string, cases: Case[], ids: string[], messages: string[]) {
	const failed = new Map<string, number>();
	const seen = new Set<string>();
	let evaluated = 0;
	for (const c of cases) {
		if (!("out" in c) || !c.out || c.out.needsApproval) continue;
		evaluated++;
		for (const e of c.out.errors) {
			failed.set(e.id, (failed.get(e.id) ?? 0) + 1);
			seen.add(e.message);
		}
	}
	const neverFails = ids.filter((id) => !failed.has(id));
	const neverPasses = ids.filter((id) => failed.get(id) === evaluated);
	const missing = messages.filter((m) => !seen.has(m));
	const unknown = [...failed.keys()].filter((id) => !ids.includes(id));
	if (neverFails.length || neverPasses.length || missing.length || unknown.length) {
		throw new Error(
			`${stack} vectors miss coverage: ${JSON.stringify({ neverFails, neverPasses, missing, unknown })}`,
		);
	}
	if (!cases.some((c) => "out" in c && c.out?.needsApproval)) throw new Error(`${stack} lacks the approval case`);
	if (!cases.some((c) => "out" in c && (c.out?.errors.length ?? 0) >= 5)) throw new Error(`${stack} lacks a pile-up`);
}

export function orderFormVectors() {
	const perp = perpCases();
	const spot = spotCases();
	assertCoverage("perp", perp, PERP_IDS, [...TPSL_MESSAGES, ...TRIGGER_MESSAGES]);
	assertCoverage("spot", spot, SPOT_IDS, []);
	return encode({
		source: "apps/terminal/src/lib/errors/stacks/{perp,spot}-order.ts, lib/trade/order-types.ts",
		orderTypes: orderTypeTable(),
		perp,
		spot,
	});
}
