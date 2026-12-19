// Account vectors: big.js itself, then the web app's account math (ledgers, balances,
// collateral, transfers, TP/SL, open orders) over the captured account fixtures and a grid of
// synthetic accounts. Every expected value comes from running the TS; inputs are data only.
import { readFileSync } from "node:fs";
import { relative, resolve } from "node:path";
import type {
	ActiveAssetDataResponse,
	AllDexsClearinghouseStateWsEvent,
	FrontendOpenOrdersResponse,
	OutcomeMetaResponse,
	SettledOutcomeResponse,
	SpotClearinghouseStateResponse,
} from "@nktkas/hyperliquid";
import type BigJs from "big.js";
// Activates the English catalog, as the app and its tests do, so labels are the shipped copy.
import "@/lib/i18n";
import { type Market, type MetaPayloads, parseMarkets, type QuoteToken } from "@/domain/market/model";
import {
	indexOutcomeMeta,
	type OutcomeInfo,
	parseOutcomeCoin,
	parseOutcomeTime,
	toSettledOutcomeInfo,
} from "@/domain/market/outcome-coin";
import {
	type AccountMode,
	type AccountState,
	buildAccountState,
	getCollateralSource,
	getSpotAvailable,
	getTradeCollateral,
	getTransferLimit,
	locksOrderEntry,
	parseAccountMode,
	type QuoteCheck,
	type ReadyAccount,
	type Shortfall,
	type TransferLimit,
} from "@/domain/trade/account-mode";
import {
	type BalanceRow,
	getAccountSummary,
	getBalanceDecimals,
	getBalances,
	getHeldOutcomes,
	getSettledLookups,
	getSpendableSpotTokens,
	getSpendLimit,
	getUnlistedOutcomes,
	isWithinSpendLimit,
} from "@/domain/trade/balances";
import {
	buildSendAsset,
	getDexWithdrawCap,
	getFundDexPlan,
	getFundingNeed,
	getRouteToken,
	getTradableDexes,
	getTransferVenues,
	getVenueLimit,
	isBuilderVenue,
	MAIN_PERP,
	SPOT,
	sameVenue,
	type TransferRoute,
	toWireDex,
	type Venue,
} from "@/domain/trade/dex-transfer";
import { getLiquidationInfo, getOrderMetrics } from "@/domain/trade/order/metrics";
import type { TpSl } from "@/domain/trade/orders";
import { exceedsBalance, getAvgPrice, getRiskRewardRatio, isAmountWithinBalance } from "@/domain/market/calculations";
import {
	BIG_ZERO,
	floor,
	floorToString,
	isPositive,
	limitDecimalInput,
	toBig,
	toNumber,
	toNumberOrZero,
	toSafeBig,
	truncateDecimals,
} from "@/lib/trade/numbers";
import {
	buildTpSlOrdersByCoin,
	getOrderCancels,
	getOrderLineLabel,
	getOrderTypeConfig,
	getOrderValue,
	isClosePositionOrder,
	isMarketTriggerOrder,
	isStopOrder,
	isTakeProfitOrder,
	type OpenOrder,
} from "@/lib/trade/open-orders";
import { formatOrderHistoryStatus, isCanceledOrderHistoryStatus } from "@/lib/trade/order-history-status";
import { getOutcomeLabel } from "@/lib/trade/outcome-label";
import {
	calculateEstimatedPnl,
	calculateSlPrice,
	calculateTpPrice,
	checkTrigger,
	formatRiskRewardRatio,
	getEntryTriggerReference,
} from "@/lib/trade/tpsl";
import type { Side } from "@/lib/trade/types";

// The app's own big.js instance; a bare "big.js" import from this folder does not resolve.
const Big = BIG_ZERO.constructor as typeof BigJs;

// Runs `fn` and records what it returned or that it threw.
function outcome<T>(fn: () => T): { ok: T } | { throws: true } {
	try {
		return { ok: fn() };
	} catch {
		return { throws: true };
	}
}

const BIG_INPUTS = [
	"0",
	"-0",
	"1",
	"-1",
	"2",
	"3",
	"7",
	"10",
	"0.1",
	"-0.001",
	"0.5",
	"2.5",
	"-2.5",
	"0.3333",
	"123.456",
	"-98765.4321",
	"99999.99999",
	"9.99999999999999999999",
	"1.0000000000000000000001",
	"0.00000001",
	"-0.00000009",
	"1e-7",
	"6e-21",
	"1e-25",
	"1e21",
	"166666666666666666666",
	"123456789012345678901234567890",
	"0.045",
	"66901.0",
	"-15.8697",
];

const BIG_NUMBERS = [
	0,
	-0,
	1,
	-1,
	0.1,
	0.1 + 0.2,
	1 / 3,
	-2 / 3,
	4.35,
	1e-7,
	1.5e-7,
	123.456,
	1e21,
	1.5e21,
	2 ** 53 + 2,
	5e-324,
	1.7976931348623157e308,
	0.00045,
	66901,
	-1234.5,
	2.5,
	-2.5,
	0.05,
	4.4999999999,
	999999999999999.9,
];

const TO_BIG_INPUTS = [
	"",
	" ",
	" 1.5 ",
	"abc",
	"1e",
	".5",
	"5.",
	"+5",
	"-0",
	"1,5",
	"0x10",
	"Infinity",
	"NaN",
	"\t2\n",
];

function bigVectors() {
	const pairs = [];
	for (const x of BIG_INPUTS) {
		for (const y of BIG_INPUTS) {
			const a = Big(x);
			pairs.push({
				x,
				y,
				plus: a.plus(y).toFixed(),
				minus: a.minus(y).toFixed(),
				times: a.times(y).toFixed(),
				div: outcome(() => a.div(y).toFixed()),
				cmp: a.cmp(y),
			});
		}
	}
	const unary = BIG_INPUTS.map((x) => {
		const a = Big(x);
		return {
			x,
			toFixed: a.toFixed(),
			toString: a.toString(),
			toNumber: a.toNumber(),
			abs: a.abs().toFixed(),
			fixed: [0, 1, 2, 8, 20].map((dp) => ({ dp, out: a.toFixed(dp) })),
			round: [-1, 0, 1, 2, 5].flatMap((dp) =>
				[0, 1, 2, 3].map((rm) => ({ dp, rm, out: a.round(dp, rm as 0).toFixed() })),
			),
		};
	});
	const numbers = BIG_NUMBERS.map((n) => ({
		n,
		negativeZero: Object.is(n, -0),
		big: Big(n).toFixed(),
		string: String(n),
		fixed1: n.toFixed(1),
		fixed2: n.toFixed(2),
		round: Math.round(n),
	}));
	const toBigCases = [...TO_BIG_INPUTS, ...BIG_INPUTS].map((text) => ({
		in: text,
		toBig: toBig(text)?.toFixed() ?? null,
		toSafeBig: toSafeBig(text).toFixed(),
	}));
	return {
		source: "big.js 7 and apps/terminal/src/lib/trade/numbers.ts toBig, toSafeBig",
		pairs,
		unary,
		numbers,
		toBig: toBigCases,
	};
}

const terminal = resolve(import.meta.dirname, "../../terminal");
const repo = resolve(terminal, "../..");

const FIXTURES = {
	meta: resolve(terminal, "fixtures/hl-mainnet-meta.json"),
	outcomeMainnet: resolve(terminal, "src/domain/market/__fixtures__/outcome-meta-mainnet.json"),
	outcomeTestnet: resolve(terminal, "src/domain/market/__fixtures__/outcome-meta-testnet.json"),
	outcomeHoldings: resolve(terminal, "src/domain/trade/__fixtures__/outcomes/mainnet-0x3bf3.json"),
	account: (name: string) => resolve(terminal, `src/domain/trade/__fixtures__/account/${name}.json`),
};

const ACCOUNT_FIXTURES = [
	"mainnet-disabled-main-only",
	"mainnet-disabled-two-dexes",
	"mainnet-unified-0x8c60",
	"p1-disabled",
	"p3-default",
];

function readJson<T>(path: string): T {
	return JSON.parse(readFileSync(path, "utf8")) as T;
}

/// A JS number as text, so NaN, infinities and minus zero survive JSON.
function num(n: number): string {
	return Object.is(n, -0) ? "-0" : String(n);
}

/// Tokens as their declared `QuoteToken` shape: perp, outcome and spot quotes may hold a whole
/// SpotToken at runtime.
function clean(value: unknown): unknown {
	if (Array.isArray(value)) return value.map(clean);
	if (value instanceof Map) return Array.from(value.entries()).map(clean);
	if (value && typeof value === "object") {
		const record = value as Record<string, unknown>;
		if ("displayName" in record && "tokenId" in record && "name" in record) {
			return { name: record.name, displayName: record.displayName, tokenId: record.tokenId ?? null };
		}
		return Object.fromEntries(Object.entries(record).map(([key, entry]) => [key, clean(entry)]));
	}
	return value;
}

const { fetchedAt: _, ...META } = readJson<MetaPayloads & { fetchedAt: string }>(FIXTURES.meta);
const MODEL = parseMarkets({ ...META, outcomeMeta: readJson<OutcomeMetaResponse>(FIXTURES.outcomeMainnet) });

function market(name: string): Market {
	const found = MODEL.byName.get(name);
	if (!found) throw new Error(`no market ${name}`);
	return found;
}

const OUTCOME_MARKET = MODEL.markets.find((entry) => entry.kind === "outcome")?.name ?? "";
// Main perp, USDC / USDH / USDE builder perps, two spot pairs, an outcome side.
const MARKETS = ["BTC", "xyz:NVDA", "flx:TSLA", "hyna:BTC", "PURR/USDC", "@107", OUTCOME_MARKET];
const SIDES: Side[] = ["buy", "sell"];

interface HoldingsFixture {
	user: string;
	spot: SpotClearinghouseStateResponse;
	outcomeMeta: OutcomeMetaResponse;
	settledOutcomes: NonNullable<SettledOutcomeResponse>[];
}

// What `useOutcomeInfos` hands `getBalances`: the catalog with settled outcomes laid over it.
function outcomeInfos(): Map<number, OutcomeInfo> {
	const holdings = readJson<HoldingsFixture>(FIXTURES.outcomeHoldings);
	const infos = new Map(indexOutcomeMeta(holdings.outcomeMeta));
	for (const outcome of holdings.settledOutcomes) infos.set(outcome.spec.outcome, toSettledOutcomeInfo(outcome));
	return infos;
}

const OUTCOME_INFOS = outcomeInfos();

type ClearinghouseState = AllDexsClearinghouseStateWsEvent["clearinghouseStates"][number][1];
type Position = ClearinghouseState["assetPositions"][number];

const USER = "0x00000000000000000000000000000000000000a1";
const OTHER_USER = "0x0000000000000000000000000000000000000002";

function position(
	coin: string,
	szi: string,
	unrealizedPnl: string,
	extra: Partial<Position["position"]> = {},
): Position {
	return {
		type: "oneWay",
		position: {
			coin,
			szi,
			leverage: { type: "cross", value: 10 },
			entryPx: "100.0",
			positionValue: "1000.0",
			unrealizedPnl,
			returnOnEquity: "0.0",
			liquidationPx: null,
			marginUsed: "100.0",
			maxLeverage: 40,
			cumFunding: { allTime: "0.0", sinceOpen: "0.0", sinceChange: "0.0" },
			...extra,
		},
	};
}

interface LedgerShape {
	value: string;
	withdrawable?: string;
	marginUsed?: string;
	ntl?: string;
	maintenance?: string;
	crossValue?: string;
	positions?: Position[];
}

function ledger({
	value,
	withdrawable = value,
	marginUsed = "0.0",
	ntl = "0.0",
	maintenance = "0.0",
	crossValue = value,
	positions = [],
}: LedgerShape): ClearinghouseState {
	return {
		marginSummary: { accountValue: value, totalNtlPos: ntl, totalRawUsd: value, totalMarginUsed: marginUsed },
		crossMarginSummary: { accountValue: crossValue, totalNtlPos: ntl, totalRawUsd: value, totalMarginUsed: marginUsed },
		crossMaintenanceMarginUsed: maintenance,
		withdrawable,
		assetPositions: positions,
		time: 0,
	};
}

type SpotBalance = SpotClearinghouseStateResponse["balances"][number];

function balance(coin: string, token: number | null, total: string, hold = "0.0", entryNtl = "0.0"): SpotBalance {
	return (token === null ? { coin, total, hold, entryNtl } : { coin, token, total, hold, entryNtl }) as SpotBalance;
}

const STANDARD: AccountMode = { kind: "standard", raw: "default" };
const MODES: Record<string, AccountMode> = {
	standard: STANDARD,
	disabled: { kind: "standard", raw: "disabled" },
	legacy: { kind: "legacyDexAbstraction" },
	unified: { kind: "unified" },
	portfolio: { kind: "portfolio" },
	unknown: { kind: "unknown", raw: "somethingNew" },
};

interface AccountInput {
	status: "ready" | "loading" | "error";
	fixture?: string;
	user?: string;
	clearinghouseStates?: AllDexsClearinghouseStateWsEvent["clearinghouseStates"];
	spot?: SpotClearinghouseStateResponse;
	replace?: AllDexsClearinghouseStateWsEvent["clearinghouseStates"];
	mode?: AccountMode;
	spotCurrent?: boolean;
	perpCurrent?: boolean;
}

interface Captured {
	user: string;
	clearinghouseStates?: AllDexsClearinghouseStateWsEvent["clearinghouseStates"];
	spot: SpotClearinghouseStateResponse;
	activeAssetData?: Record<string, ActiveAssetDataResponse>;
	userAbstraction?: string | null;
	webData3UserState?: { abstraction?: string; dexAbstractionEnabled?: boolean };
}

function accountOf(input: AccountInput): AccountState {
	if (input.status !== "ready") return { status: input.status };
	const captured = input.fixture ? readJson<Captured>(resolve(repo, input.fixture)) : undefined;
	const replace = new Map(input.replace ?? []);
	const states = (input.clearinghouseStates ?? captured?.clearinghouseStates ?? []).map(
		([dex, state]): [string, ClearinghouseState] => [dex, replace.get(dex) ?? state],
	);
	return buildAccountState({
		user: input.user ?? captured?.user ?? USER,
		mode: input.mode ?? STANDARD,
		spotCurrent: input.spotCurrent ?? true,
		perpCurrent: input.perpCurrent ?? true,
		clearinghouseStates: states,
		spot: input.spot ?? captured?.spot ?? { balances: [] },
	});
}

function liveQuote(user: string, coin: string, available: [string, string], maxSizes: [string, string]): QuoteCheck {
	return {
		status: "live",
		quote: {
			user: user as `0x${string}`,
			coin,
			leverage: { type: "cross", value: 10 },
			availableToTrade: available,
			maxTradeSzs: maxSizes,
			markPx: "100.0",
		},
	};
}

function quotesFor(input: AccountInput, user: string, coin: string): QuoteCheck[] {
	const captured = input.fixture ? readJson<Captured>(resolve(repo, input.fixture)) : undefined;
	const recorded = captured?.activeAssetData?.[coin];
	return [
		...(recorded ? [{ status: "live", quote: recorded } as QuoteCheck] : []),
		liveQuote(user, coin, ["1234.5", "0.0"], ["12.3", "0.0"]),
		liveQuote(user.toUpperCase(), coin, ["0", "7.25"], ["0", "1"]),
		liveQuote(OTHER_USER, coin, ["1", "1"], ["1", "1"]),
		liveQuote(user, "NOT-A-COIN", ["1", "1"], ["1", "1"]),
		{ status: "waiting" },
		{ status: "unavailable" },
	];
}

const ROUTES: TransferRoute[] = [
	{ from: MAIN_PERP, to: SPOT },
	{ from: SPOT, to: { kind: "perp", dex: "flx" } },
	{ from: { kind: "perp", dex: "xyz" }, to: { kind: "perp", dex: "km" } },
];

const TRADABLE = [new Set<string>(), getTradableDexes(MODEL.listed), new Set(["cash", "io"])];

function venuesOf(account: AccountState): Venue[] {
	const dexes = account.status === "ready" && account.ledger === "perDex" ? [...account.dexes.keys()] : [];
	return [
		SPOT,
		MAIN_PERP,
		...dexes.filter((dex) => dex !== "").map((dex): Venue => ({ kind: "perp", dex })),
		{ kind: "perp", dex: "nope" },
	];
}

const VENUE_TOKENS = ["USDC", "USDH", "HYPE", "NOPE"].map((name) => ({ name, displayName: name, tokenId: null }));

function tokensOf(account: AccountState): string[] {
	const coins = account.status === "ready" ? account.spot.balances.map((entry) => entry.coin) : [];
	return [...new Set([...coins, "USDC", "USDH", "NOPE"])];
}

function fundPlans(shortfall: Shortfall | null) {
	if (shortfall?.kind !== "dexEmpty") return undefined;
	return [0, -1, Number.NaN, 0.004, 12.345678, 1e9, Number.POSITIVE_INFINITY].flatMap((need) =>
		[0, 2, 6].map((decimals) => ({
			need: num(need),
			decimals,
			out: outcome(() => clean(getFundDexPlan(shortfall, need, decimals))),
		})),
	);
}

function accountCase(name: string, input: AccountInput) {
	const account = accountOf(input);
	const user = account.status === "ready" ? account.user : USER;
	const ready = account.status === "ready" ? account : null;
	const collateral = MARKETS.flatMap((coin) =>
		SIDES.flatMap((side) =>
			quotesFor(input, user, coin).map((quote) => {
				const out = getTradeCollateral(account, market(coin), side, quote);
				const shortfall = out.status === "ready" ? out.shortfall : null;
				return {
					market: coin,
					side,
					quote,
					out: clean(out),
					locks: locksOrderEntry(shortfall),
					fundPlans: fundPlans(shortfall),
				};
			}),
		),
	);
	return {
		name,
		input,
		spotAvailable: ready ? tokensOf(account).map((token) => ({ token, out: getSpotAvailable(ready, token) })) : [],
		collateralSource: ready
			? MARKETS.map((coin) => ({ market: coin, out: clean(getCollateralSource(ready, market(coin))) }))
			: [],
		collateral,
		transferLimits: (["perpToSpot", "spotToPerp", "withdraw"] as const).map((route) => ({
			route,
			out: getTransferLimit(account, route),
		})),
		spendLimits: [
			{ place: "perp", token: "USDC", out: getSpendLimit(account, "perp", "USDC") },
			...tokensOf(account).map((token) => ({ place: "spot", token, out: getSpendLimit(account, "spot", token) })),
		],
		spendable: ready ? getSpendableSpotTokens(ready) : null,
		held: getHeldOutcomes(account),
		balances: [false, true].flatMap((dexesLoading) =>
			[false, true].flatMap((hideSmall) =>
				[false, true].map((withOutcomes) => ({
					dexesLoading,
					hideSmall,
					withOutcomes,
					out: clean(
						getBalances(account, MODEL.dexes, dexesLoading, hideSmall, withOutcomes ? OUTCOME_INFOS : undefined),
					),
				})),
			),
		),
		summary: [...MARKETS, null].map((coin) => ({
			market: coin,
			out: clean(getAccountSummary(account, coin === null ? undefined : market(coin))),
		})),
		venueLimits: venuesOf(account).flatMap((venue) =>
			VENUE_TOKENS.map((token) => ({ venue, token: token.name, out: getVenueLimit(account, venue, token) })),
		),
		transferVenues: ROUTES.flatMap((route) =>
			TRADABLE.map((tradable) => ({
				route,
				tradable: [...tradable].sort(),
				out: getTransferVenues(account, MODEL.dexes, tradable, route),
			})),
		),
		withdrawCaps:
			ready?.ledger === "perDex"
				? [...ready.dexes].map(([dex, state]) => ({ dex, out: getDexWithdrawCap(state) }))
				: [],
	};
}

function fixtureInput(fixture: string, mode: AccountMode, extra: Partial<AccountInput> = {}): AccountInput {
	return { status: "ready", fixture: relative(repo, FIXTURES.account(fixture)), mode, ...extra };
}

function capturedMode(fixture: string): AccountMode {
	const captured = readJson<Captured>(FIXTURES.account(fixture));
	return parseAccountMode(captured.webData3UserState?.abstraction, captured.webData3UserState?.dexAbstractionEnabled);
}

const FUNDED_LEDGERS: AllDexsClearinghouseStateWsEvent["clearinghouseStates"] = [
	["", ledger({ value: "1000.5", withdrawable: "800.25", marginUsed: "150.0", ntl: "1500.0", maintenance: "75.0" })],
	["xyz", ledger({ value: "250", withdrawable: "200", marginUsed: "50", ntl: "2000" })],
	["flx", ledger({ value: "99.99", marginUsed: "120", ntl: "100" })],
	["hyna", ledger({ value: "0.0" })],
	["km", ledger({ value: "0.5", withdrawable: "0.75" })],
	["cash", ledger({ value: "3", withdrawable: "1", marginUsed: "0.5", ntl: "40" })],
];

const FUNDED_SPOT: SpotClearinghouseStateResponse = {
	balances: [
		balance("USDC", 0, "120.5", "20.0"),
		balance("USDH", 360, "33.0"),
		balance("HYPE", 150, "2.5", "0.5", "90.1"),
		balance("USDE", 235, "0.0"),
		balance("USDT0", 268, "0.40000001", "0.0", "0.4"),
	],
};

const SHARED_LEDGERS: AllDexsClearinghouseStateWsEvent["clearinghouseStates"] = [
	["", ledger({ value: "0.0", positions: [position("BTC", "-0.5", "-12.5"), position("ETH", "2", "3.25")] })],
	["xyz", ledger({ value: "0.0", positions: [position("xyz:NVDA", "10", "-1.125")] })],
];

const SHARED_SPOT: SpotClearinghouseStateResponse = {
	balances: [
		balance("USDC", 0, "1000.0", "100.0"),
		balance("USDH", 360, "50.0"),
		balance("HYPE", 150, "3.0", "0.0", "120.0"),
	],
	tokenToAvailableAfterMaintenance: [
		[0, "850.5"],
		[360, "-3.0"],
	],
};

const HOLDINGS_SPOT: SpotClearinghouseStateResponse = {
	balances: [
		balance("USDC", 0, "15.0"),
		balance("+14880", null, "325.0", "325.0", "49.29275"),
		balance("+14881", null, "12.0", "2.0", "0.5"),
		balance("+393890", null, "110.0", "0.0", "92.6387"),
		balance("+373130", null, "612.0", "493.0", "134.34584897"),
		balance("+199901", null, "0.0", "0.0", "0.0"),
		balance("o23693", null, "4.0", "0.0", "1.2"),
		balance("o19993", null, "1.0", "0.0", "0.3"),
		balance("+99990", null, "2.0", "0.0", "0.9"),
		balance("#55", null, "1.0", "0.0", "0.1"),
		balance("+14880", null, "1.0", "0.0", "0.2"),
	],
};

function syntheticCases(): [string, AccountInput][] {
	const ready = (extra: Partial<AccountInput>): AccountInput => ({ status: "ready", user: USER, ...extra });
	return [
		["loading", { status: "loading" }],
		["error", { status: "error" }],
		["empty standard", ready({ mode: STANDARD, clearinghouseStates: [], spot: { balances: [] } })],
		["empty unified", ready({ mode: MODES.unified, clearinghouseStates: [], spot: { balances: [] } })],
		[
			"zero equity main dex",
			ready({
				mode: MODES.disabled,
				clearinghouseStates: [["", ledger({ value: "0.0" })]],
				spot: { balances: [balance("USDC", 0, "0.0")] },
			}),
		],
		...Object.entries(MODES).map(([mode, value]): [string, AccountInput] => [
			`builder dexes, ${mode}`,
			ready({ mode: value, clearinghouseStates: FUNDED_LEDGERS, spot: FUNDED_SPOT }),
		]),
		[
			"builder dexes, stale spot",
			ready({ mode: STANDARD, clearinghouseStates: FUNDED_LEDGERS, spot: FUNDED_SPOT, spotCurrent: false }),
		],
		[
			"builder dexes, stale perps",
			ready({ mode: STANDARD, clearinghouseStates: FUNDED_LEDGERS, spot: FUNDED_SPOT, perpCurrent: false }),
		],
		[
			"empty builder dexes, funds elsewhere",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					["", ledger({ value: "500", withdrawable: "400" })],
					["xyz", ledger({ value: "0.0" })],
					["flx", ledger({ value: "0.0" })],
				],
				spot: { balances: [balance("USDC", 0, "10.0"), balance("USDH", 360, "5.5")] },
			}),
		],
		[
			"empty builder dexes, spot richer than main",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					["", ledger({ value: "3", withdrawable: "2" })],
					["xyz", ledger({ value: "0.0" })],
				],
				spot: { balances: [balance("USDC", 0, "90.0", "10.0")] },
			}),
		],
		...(["unified", "portfolio", "unknown"] as const).flatMap((mode): [string, AccountInput][] => [
			[`shared ledger, ${mode}`, ready({ mode: MODES[mode], clearinghouseStates: SHARED_LEDGERS, spot: SHARED_SPOT })],
			[
				`shared ledger without after-maintenance, ${mode}`,
				ready({
					mode: MODES[mode],
					clearinghouseStates: SHARED_LEDGERS,
					spot: { balances: SHARED_SPOT.balances },
				}),
			],
		]),
		[
			"shared ledger, stale perps",
			ready({ mode: MODES.unified, clearinghouseStates: SHARED_LEDGERS, spot: SHARED_SPOT, perpCurrent: false }),
		],
		[
			"negative pnl",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					[
						"",
						ledger({
							value: "800.0",
							withdrawable: "100.0",
							marginUsed: "600.0",
							ntl: "-8000.5",
							maintenance: "400.0",
							positions: [position("BTC", "-0.5", "-1234.56789"), position("ETH", "2.0", "15.5")],
						}),
					],
				],
				spot: { balances: [balance("USDC", 0, "1.0")] },
			}),
		],
		[
			"liquidation edge",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					[
						"",
						ledger({
							value: "333.333333",
							withdrawable: "0.0",
							marginUsed: "333.333333",
							ntl: "6666.66666",
							maintenance: "333.333333",
							positions: [position("BTC", "0.1", "-999.999999", { liquidationPx: "66000.0" })],
						}),
					],
				],
				spot: { balances: [] },
			}),
		],
		[
			"cross value differs from margin value",
			ready({
				mode: STANDARD,
				clearinghouseStates: [["", ledger({ value: "100", crossValue: "7", ntl: "21", maintenance: "3" })]],
				spot: { balances: [] },
			}),
		],
		[
			"negative equity",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					["", ledger({ value: "-5.5", withdrawable: "0.0", positions: [position("BTC", "1", "-20")] })],
				],
				spot: { balances: [balance("USDC", 0, "-1.0")] },
			}),
		],
		[
			"outcome holdings",
			ready({ mode: STANDARD, clearinghouseStates: [["", ledger({ value: "0.0" })]], spot: HOLDINGS_SPOT }),
		],
		["outcome holdings, unified", ready({ mode: MODES.unified, clearinghouseStates: [], spot: HOLDINGS_SPOT })],
		[
			"duplicate dex entries",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					["", ledger({ value: "10" })],
					["xyz", ledger({ value: "5" })],
					["", ledger({ value: "20", withdrawable: "15" })],
				],
				spot: { balances: [] },
			}),
		],
		[
			"hold above total",
			ready({ mode: STANDARD, clearinghouseStates: [], spot: { balances: [balance("USDC", 0, "5.0", "7.0")] } }),
		],
		[
			"lenient numbers",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					["", ledger({ value: " 12.5 ", withdrawable: "", marginUsed: "abc", ntl: "1e2", maintenance: "" })],
				],
				spot: { balances: [balance("USDC", 0, "1e3", "1.5", " 2 ")] },
			}),
		],
		[
			"unknown builder dex",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					["", ledger({ value: "1" })],
					["zzz", ledger({ value: "7" })],
				],
				spot: { balances: [] },
			}),
		],
		[
			"small balances",
			ready({
				mode: STANDARD,
				clearinghouseStates: [
					["", ledger({ value: "0.99" })],
					["xyz", ledger({ value: "1" })],
				],
				spot: {
					balances: [
						balance("USDC", 0, "0.999999"),
						balance("HYPE", 150, "0.01", "0.0", "1.0"),
						balance("PURR", 1, "5.0", "0.0", "0.5"),
					],
				},
			}),
		],
	];
}

function fixtureCases(): [string, AccountInput][] {
	return [
		...ACCOUNT_FIXTURES.flatMap((fixture): [string, AccountInput][] => [
			[`${fixture}, captured mode`, fixtureInput(fixture, capturedMode(fixture))],
			...Object.entries(MODES).map(([mode, value]): [string, AccountInput] => [
				`${fixture}, ${mode}`,
				fixtureInput(fixture, value),
			]),
		]),
		[
			"p3-default, flx funded",
			fixtureInput("p3-default", MODES.disabled, { replace: [["flx", ledger({ value: "250.5" })]] }),
		],
		["p3-default, stale", fixtureInput("p3-default", STANDARD, { spotCurrent: false, perpCurrent: false })],
		[
			"outcome holdings fixture",
			{ status: "ready", fixture: relative(repo, FIXTURES.outcomeHoldings), mode: STANDARD },
		],
	];
}

// The TS parses `hold` strictly; Rust reads it like every other amount. Recorded, not matched.
function malformedHoldVectors() {
	return [" 1 ", "", "abc"].map((hold) => {
		const account = accountOf({
			status: "ready",
			user: USER,
			mode: STANDARD,
			clearinghouseStates: [],
			spot: { balances: [balance("USDC", 0, "5.0", hold)] },
		});
		return { hold, out: outcome(() => getSpotAvailable(account as ReadyAccount, "USDC")) };
	});
}

function accountStateVectors() {
	return {
		source:
			"apps/terminal/src/domain/trade/{account-mode,balances,dex-transfer}.ts over the account fixtures and synthetic accounts",
		model: { meta: relative(repo, FIXTURES.meta), outcomeMeta: relative(repo, FIXTURES.outcomeMainnet) },
		outcomeInfos: relative(repo, FIXTURES.outcomeHoldings),
		cases: [...fixtureCases(), ...syntheticCases()].map(([name, input]) => accountCase(name, input)),
		malformedHold: malformedHoldVectors(),
	};
}

const ABSTRACTIONS = [
	undefined,
	null,
	"default",
	"disabled",
	"unifiedAccount",
	"portfolioMargin",
	"dexAbstraction",
	"somethingNew",
	"",
];

const AMOUNTS = ["", "0", "-1", "0.5", "1", "1.0", "100", "100.000001", " 2 ", "abc", "1e2"];
const LIMITS: TransferLimit[] = [
	{ status: "pending" },
	{ status: "unverifiedTransferLimit" },
	{ status: "ready", amount: "100" },
	{ status: "ready", amount: "0" },
	{ status: "ready", amount: "" },
];

const VENUES: Venue[] = [
	SPOT,
	MAIN_PERP,
	{ kind: "perp", dex: "xyz" },
	{ kind: "perp", dex: "flx" },
	{ kind: "perp", dex: "spot" },
	{ kind: "perp", dex: "nope" },
];
const USDC_QUOTE: QuoteToken = { name: "USDC", displayName: "USDC", tokenId: "0x6d1e7cde53ba9467b783cb7c530ce054" };

function transferVectors() {
	const routes = VENUES.flatMap((from) => VENUES.map((to) => ({ from, to })));
	const tokens = [
		USDC_QUOTE,
		{ name: "USDH", displayName: "USDH", tokenId: "0x01" } as QuoteToken,
		{ name: "X", displayName: "X", tokenId: null },
	];
	const legs = [
		[],
		[{ side: "buy" as Side, size: "1", price: "100" }],
		[{ side: "buy" as Side, size: "0.5", price: "105.5" }],
		[{ side: "sell" as Side, size: "2", price: "95" }],
		[
			{ side: "sell" as Side, size: "2", price: "110" },
			{ side: "buy" as Side, size: "1.25", price: "90" },
		],
		[{ side: "buy" as Side, size: "", price: "abc" }],
	];
	return {
		venues: VENUES.map((venue) => ({ venue, wire: toWireDex(venue), builder: isBuilderVenue(venue) })),
		same: routes.map((route) => ({ ...route, out: sameVenue(route.from, route.to) })),
		routeTokens: routes.map((route) => ({ route, out: clean(getRouteToken(route, MODEL.dexes, USDC_QUOTE)) })),
		sendAssets: routes.slice(0, 12).flatMap((route) =>
			tokens.map((token) => ({
				route,
				token,
				out: buildSendAsset(USER as `0x${string}`, route, token, "12.5"),
			})),
		),
		tradableDexes: [...getTradableDexes(MODEL.listed)].sort(),
		fundingNeeds: legs.flatMap((legSet) =>
			["100", "0", "-1", "abc"].flatMap((markPx) =>
				[0, 1, 3, 20, -2, Number.NaN, Number.POSITIVE_INFINITY].flatMap((leverage) =>
					[0, 0.00045, Number.NaN].map((feeRate) => ({
						order: { legs: legSet, markPx, leverage: num(leverage), feeRate: num(feeRate) },
						out: outcome(() => num(getFundingNeed({ legs: legSet, markPx, leverage, feeRate }))),
					})),
				),
			),
		),
	};
}

function balanceVectors() {
	const rows = ["perp", "spot", "outcome"].flatMap((type) =>
		[undefined, 0, 5].map((tokenDecimals) => ({
			type,
			tokenDecimals: tokenDecimals ?? null,
			out: getBalanceDecimals({ type } as BalanceRow, tokenDecimals),
		})),
	);
	const helds = [
		{ active: [], settled: [] },
		{ active: [1, 2, 3], settled: [9] },
		{ active: [1488, 4], settled: [] },
	];
	const metas = [null, OUTCOME_INFOS];
	return {
		spendChecks: AMOUNTS.flatMap((amount) =>
			LIMITS.map((limit) => ({ amount, limit, out: isWithinSpendLimit(amount, limit) })),
		),
		decimals: rows,
		unlisted: helds.flatMap((held) =>
			metas.map((meta) => ({ held, withMeta: meta !== null, out: getUnlistedOutcomes(held, meta) })),
		),
		settledLookups: helds.flatMap((held) =>
			[[], [true], [false, true, true], [true, false]].map((checked) => ({
				held,
				unlisted: held.active,
				checked,
				out: getSettledLookups(held, held.active, checked),
			})),
		),
	};
}

function accountMathVectors() {
	return {
		source: "apps/terminal/src/domain/trade/{account-mode,balances,dex-transfer}.ts pure helpers over input grids",
		model: { meta: relative(repo, FIXTURES.meta), outcomeMeta: relative(repo, FIXTURES.outcomeMainnet) },
		outcomeInfos: relative(repo, FIXTURES.outcomeHoldings),
		modes: ABSTRACTIONS.flatMap((abstraction) =>
			[undefined, false, true].map((legacy) => ({
				abstraction: abstraction ?? null,
				legacy: legacy ?? null,
				out: parseAccountMode(abstraction, legacy),
			})),
		),
		transfer: transferVectors(),
		balances: balanceVectors(),
	};
}

const PRICES = ["100", "97123.456789", "0.0001234", "1", "0", "-5", "", "abc", " 50 ", "1e3"];
const PERCENTS = ["10", "0.5", "100", "150", "0", "-1", "33.333", ""];
const TRIGGERS = ["101", "99", "100", "100.000001", "0", "abc", "", "1e40", "97000.123456"];
const REFERENCES = ["100", "97000", "0.5"];

function tpslVectors() {
	return {
		prices: PRICES.flatMap((reference) =>
			PERCENTS.flatMap((percent) =>
				SIDES.flatMap((side) =>
					[0, 2, 6].map((decimals) => ({
						reference,
						percent,
						side,
						decimals,
						tp: calculateTpPrice(reference, side, percent, decimals),
						sl: calculateSlPrice(reference, side, percent, decimals),
					})),
				),
			),
		),
		pnl: PRICES.flatMap((reference) =>
			["105", "95.5", "0", "abc"].flatMap((target) =>
				["1", "0.25", "0", "-1"].flatMap((size) =>
					SIDES.map((side) => {
						const pnl = calculateEstimatedPnl({ referencePrice: reference, side, size }, target);
						return { reference, target, size, side, out: pnl === null ? null : num(pnl) };
					}),
				),
			),
		),
		triggers: TRIGGERS.flatMap((triggerPx) =>
			[...REFERENCES, "abc", " 100"].flatMap((referencePx) =>
				SIDES.flatMap((side) =>
					(["tp", "sl"] as TpSl[]).flatMap((tpsl) =>
						[0, 2, 5].map((szDecimals) => ({
							triggerPx,
							referencePx,
							side,
							tpsl,
							szDecimals,
							out: outcome(() => checkTrigger({ triggerPx, referencePx, side, tpsl, szDecimals })),
						})),
					),
				),
			),
		),
		entryReferences: [null, ...TRIGGERS].flatMap((limitPriceInput) =>
			[...REFERENCES, "abc"].flatMap((markPx) =>
				SIDES.flatMap((side) =>
					[0, 3].map((szDecimals) => ({
						side,
						limitPriceInput,
						markPx,
						szDecimals,
						out: outcome(() => getEntryTriggerReference({ side, limitPriceInput, markPx, szDecimals })),
					})),
				),
			),
		),
		riskReward: [
			"",
			"abc",
			"0",
			"-1",
			"1",
			"0.5",
			"2",
			"2.25",
			"2.95",
			"0.4",
			"0.3333",
			"0.05",
			"1.04",
			"0.97",
			"1e25",
			"123456.789",
			"1e-7",
		].map((ratio) => {
			const out = formatRiskRewardRatio(ratio);
			return { ratio, out: out && { ...out, risk: num(out.risk), reward: num(out.reward) } };
		}),
	};
}

function metricsVectors() {
	const numbers = [0, -0, 1, 0.1, 2.5, 100, 97123.45, -3, Number.NaN, Number.POSITIVE_INFINITY, 1e300];
	return {
		orderMetrics: [0, 0.5, 3, Number.NaN].flatMap((sizeValue) =>
			[0, 100, 0.1, Number.POSITIVE_INFINITY, 1e300].flatMap((price) =>
				[null, 0, 1, 20, -2, Number.NaN, Number.POSITIVE_INFINITY].flatMap((leverage) =>
					[0, 0.00045, Number.NaN].map((feeRate) => {
						const out = outcome(() => getOrderMetrics({ sizeValue, price, leverage, feeRate }));
						return {
							sizeValue: num(sizeValue),
							price: num(price),
							leverage: leverage === null ? null : num(leverage),
							feeRate: num(feeRate),
							out:
								"ok" in out
									? {
											ok: {
												orderValue: num(out.ok.orderValue),
												marginRequired: num(out.ok.marginRequired),
												estimatedFee: num(out.ok.estimatedFee),
											},
										}
									: out,
						};
					}),
				),
			),
		),
		liquidation: numbers.flatMap((price) =>
			[0, 1, -1, Number.NaN].flatMap((sizeValue) =>
				[null, 0, 1, 3, 50, -2, Number.NaN].flatMap((leverage) =>
					SIDES.map((side) => {
						const out = outcome(() => getLiquidationInfo({ price, sizeValue, leverage, side }));
						return {
							price: num(price),
							sizeValue: num(sizeValue),
							leverage: leverage === null ? null : num(leverage),
							side,
							out:
								"ok" in out
									? {
											ok: {
												liqPrice: out.ok.liqPrice === null ? null : num(out.ok.liqPrice),
												liqWarning: out.ok.liqWarning,
											},
										}
									: out,
						};
					}),
				),
			),
		),
	};
}

function order(fields: Partial<OpenOrder>): OpenOrder {
	return {
		coin: "BTC",
		side: "B",
		limitPx: "100.0",
		sz: "1.0",
		oid: 1,
		timestamp: 1_765_000_000_000,
		origSz: "1.0",
		triggerCondition: "N/A",
		isTrigger: false,
		triggerPx: "0.0",
		children: [],
		isPositionTpsl: false,
		reduceOnly: false,
		orderType: "Limit",
		tif: "Gtc",
		cloid: null,
		...fields,
	};
}

const ORDERS: FrontendOpenOrdersResponse = [
	order({ oid: 1 }),
	order({ oid: 2, side: "A", reduceOnly: true, limitPx: "97123.5", origSz: "0.25" }),
	order({
		oid: 3,
		side: "A",
		isTrigger: true,
		triggerPx: "110.0",
		orderType: "Take Profit Market",
		isPositionTpsl: true,
		origSz: "0.0",
		reduceOnly: true,
	}),
	order({
		oid: 4,
		side: "A",
		isTrigger: true,
		triggerPx: "90.0",
		orderType: "Stop Market",
		isPositionTpsl: true,
		origSz: "0.0",
		reduceOnly: true,
	}),
	order({ oid: 5, side: "A", isTrigger: true, triggerPx: "120.0", orderType: "Take Profit Limit" }),
	order({
		oid: 6,
		side: "A",
		isTrigger: true,
		triggerPx: "85.0",
		orderType: "Stop Limit",
		isPositionTpsl: true,
		origSz: "0.5",
	}),
	order({ oid: 7, coin: "xyz:NVDA", isTrigger: true, triggerPx: "0.0", orderType: "Stop Market" }),
	order({ oid: 8, coin: "xyz:NVDA", isTrigger: true, triggerPx: "", orderType: "Take Profit Market" }),
	order({ oid: 9, coin: "ETH", isTrigger: true, triggerPx: "3000", orderType: "Limit" }),
	order({ oid: 10, coin: "@107", orderType: "Market", tif: "FrontendMarket", limitPx: "", origSz: "abc" }),
	order({ oid: 11, coin: "ETH", isTrigger: true, triggerPx: "2500.5", orderType: "Stop Market" }),
	order({ oid: 12, coin: OUTCOME_MARKET, orderType: "Twap Slice", limitPx: "0.55", origSz: "100" }),
	order({ oid: 13, coin: "NOPE", orderType: "Vault Close" }),
];

const HISTORY_STATUSES = ["open", "filled", "canceled", "outcomeSettledCanceled", "marginCanceled", "rejected", ""];

function openOrderVectors() {
	return {
		orders: ORDERS,
		perOrder: ORDERS.map((entry) => {
			const value = getOrderValue(entry);
			return {
				oid: entry.oid,
				takeProfit: isTakeProfitOrder(entry),
				stop: isStopOrder(entry),
				marketTrigger: isMarketTriggerOrder(entry),
				closePosition: isClosePositionOrder(entry),
				value: value === null ? null : num(value),
				lineLabel: getOrderLineLabel(entry),
				typeConfig: (({ triggerClass: _, ...config }) => config)(getOrderTypeConfig(entry)),
			};
		}),
		tpslByCoin: Array.from(buildTpSlOrdersByCoin(ORDERS).entries()),
		cancels: [ORDERS.slice(0, 12), ORDERS, []].map((orders) => ({
			oids: orders.map((entry) => entry.oid),
			out: getOrderCancels(orders, MODEL),
		})),
		historyStatuses: HISTORY_STATUSES.map((status) => ({
			status,
			label: formatOrderHistoryStatus(status),
			canceled: isCanceledOrderHistoryStatus(status),
		})),
	};
}

const OUTCOME_TIMES = [
	"20261001-1600",
	"20261399-9999",
	"00990101-0000",
	"00000101-0000",
	"99991231-2359",
	"20260229-2500",
	"20260001-0000",
	"20260100-0000",
	"2026101-16000",
	"20261001 1600",
	"abcd1001-1600",
	"",
];

function edgeOutcome(outcome: number, name: string, description: string, sides = ["Yes", "No"]) {
	return { outcome, name, description, sideSpecs: sides.map((side) => ({ name: side })), quoteToken: "USDC" };
}

// One outcome per event kind and label branch the captured metas miss. Inputs only: the labels
// still come from the TS.
const EDGE_OUTCOME_META = {
	outcomes: [
		edgeOutcome(1, "template:priceTouch", "perp:BTC|target:120000|time:20261001-1600"),
		edgeOutcome(2, "template:binaryPriceExternal", "shortName:SPX|threshold:6000|time:20261001-1600"),
		edgeOutcome(3, "template:scalarPrice", "perp:ETH|low:3000|high:3000|time:20261001-1600"),
		edgeOutcome(4, "template:scalePrice", "perp:ETH|low:3000|high:3500|time:20261001-1600"),
		edgeOutcome(5, "Bucket", "index:0"),
		edgeOutcome(6, "Bucket", "index:2"),
		edgeOutcome(7, "Bucket", "index:3"),
		edgeOutcome(8, "Bucket", "index:2"),
		edgeOutcome(9, "template:sportsSpread", "participantA:Lions|participantB:Tigers|spread:-3.5|scheduledStart:20261001-1600", ["{participantA}", "{participantB}"]),
		edgeOutcome(10, "template:sportsTotal", "participantA:Lions|participantB:Tigers|line:210.5", ["Over", "Under"]),
		edgeOutcome(11, "template:sportsScalarMarket", "measure:Goals|low:0|high:10|scheduledStart:20261001-1600"),
		edgeOutcome(12, "template:sportsScalarMarket", "event:Rain|low:1|high:2"),
		edgeOutcome(13, "template:companyNextExecutivePerson", "person:Ada Lovelace"),
		edgeOutcome(14, "template:awardCandidate", "candidate:Dune"),
		edgeOutcome(15, "template:sportsContestDraw", ""),
		edgeOutcome(16, "template:companyNextExecutiveOther", ""),
		edgeOutcome(17, "template:sportsTournamentWinner", "competition:World Cup|season:2026|resolutionDeadline:20260719-2000"),
		edgeOutcome(18, "template:sportsTournamentWinner", "competition:Open"),
		edgeOutcome(19, "template:companyIpoFirstDayMarketCap", "company:Acme|marketCapThresholdB:10|listingDeadline:20270101-0000"),
		edgeOutcome(20, "template:companyIpoFirstDayMarketCap", "company:Acme|marketCapThresholdB:25"),
		edgeOutcome(21, "template:policyRateDecision", "institution:Fed|decisionLabel:Cut 25|scheduledDecision:20261210-1900"),
		edgeOutcome(22, "template:policyRateDecrease", ""),
		edgeOutcome(23, "template:policyRateNoChange", ""),
		edgeOutcome(24, "template:companyNextExecutive", "company:Acme|role:CEO|deadline:20270101-0000"),
		edgeOutcome(25, "template:awardWinner", "award:Best Picture|period:2026|resolutionDeadline:20270301-0000"),
		edgeOutcome(26, "template:awardWinner", "award:Best Actor"),
		edgeOutcome(27, "Plain outcome name", "no fields"),
		edgeOutcome(28, "template:unknownThing", "a:b"),
		edgeOutcome(29, "Fallback", ""),
		edgeOutcome(30, "template:aiModelHeadToHead", "modelA:Alpha|modelB:Beta|dateTime:20261001-1600", ["{modelA}", "{modelB}", "{missing}"]),
		edgeOutcome(31, "template:sportsContestWinner", "participantA:Lions|participantB:Tigers|competition:NFL|scheduledStart:20261001-1600", ["template:{participantA}", "{nope}"]),
		edgeOutcome(32, "Bucket", "index:1"),
		edgeOutcome(33, "Bucket", "index:2"),
		edgeOutcome(34, "template:binaryPrice", "perp:HYPE|threshold:40|time:20261001-1600", ["", "No"]),
	],
	questions: [
		{ question: 1, name: "Bucket question", description: "class:priceBucket|underlying:BTC|priceThresholds:90000,100000|expiry:20261001-1600", fallbackOutcome: 29, namedOutcomes: [5, 6, 7], settledNamedOutcomes: [] },
		{ question: 2, name: "template:sportsContestResult", description: "participantA:Lions|participantB:Tigers|competition:NFL", fallbackOutcome: 15, namedOutcomes: [9, 10], settledNamedOutcomes: [] },
		{ question: 3, name: "Odd bucket", description: "class:priceBucket|underlying:SOL|priceThresholds:,|expiry:20261001-1600", fallbackOutcome: 99, namedOutcomes: [32, 33], settledNamedOutcomes: [] },
		{ question: 4, name: "template:policyRateDecision", description: "institution:ECB|decisionLabel:Hold", fallbackOutcome: 98, namedOutcomes: [22, 23], settledNamedOutcomes: [] },
		{ question: 5, name: "Same bucket twice", description: "class:priceBucket|underlying:BTC|priceThresholds:5,5|expiry:20261001-1600", fallbackOutcome: 97, namedOutcomes: [8], settledNamedOutcomes: [] },
	],
} as unknown as OutcomeMetaResponse;

function labelsFor(infos: Map<number, OutcomeInfo>) {
	const coins = [...infos.keys()].flatMap((outcome) => [
		...[0, 1, 2].map((side) => `+${outcome * 10 + side}`),
		`#${outcome * 10}`,
		`o${outcome}`,
	]);
	return [...coins, "+9999990", "o9999999"].map((coin) => {
		const parsed = parseOutcomeCoin(coin);
		return { coin, out: parsed && getOutcomeLabel(parsed, infos.get(parsed.outcome)) };
	});
}

function outcomeLabelVectors() {
	const fixtures = [FIXTURES.outcomeMainnet, FIXTURES.outcomeTestnet];
	return {
		times: OUTCOME_TIMES.map((value) => ({ value, out: parseOutcomeTime(value) })),
		fixtures: fixtures.map((fixture) => ({
			fixture: relative(repo, fixture),
			labels: labelsFor(indexOutcomeMeta(readJson<OutcomeMetaResponse>(fixture))),
		})),
		edgeMeta: EDGE_OUTCOME_META,
		edgeLabels: labelsFor(indexOutcomeMeta(EDGE_OUTCOME_META)),
		settledInfos: (() => {
			const infos = OUTCOME_INFOS;
			return [...HOLDINGS_SPOT.balances.map((entry) => entry.coin), "o1488"].map((coin) => {
				const parsed = parseOutcomeCoin(coin);
				return { coin, out: parsed && getOutcomeLabel(parsed, infos.get(parsed.outcome)) };
			});
		})(),
	};
}

const NUMERIC = ["", " ", "0", "-0", "1", "-1", "0.5", "1.23456789", "-9.87654321", " 42.5 ", "1e3", "1e-9", "1e400", "abc", "123456.999999"];

function numbersVectors() {
	return {
		values: NUMERIC.map((value) => ({
			value,
			toNumber: (() => {
				const n = toNumber(value);
				return n === null ? null : num(n);
			})(),
			toNumberOrZero: num(toNumberOrZero(value)),
			isPositive: isPositive(value),
			decimals: [0, 2, 6].map((decimals) => {
				const floored = floor(value, decimals);
				return {
					decimals,
					floor: floored === null ? null : num(floored),
					floorToString: outcome(() => floorToString(value, decimals)),
					truncate: truncateDecimals(value, decimals),
				};
			}),
		})),
		limitInputs: ["", "1", "1.", "1.23456", ".5", "12.3.4", "1.2é45", "１.２３４"].flatMap((input) =>
			[0, 2, 4].map((maxDecimals) => ({ input, maxDecimals, out: limitDecimalInput(input, maxDecimals) })),
		),
		balanceChecks: NUMERIC.slice(0, 10).flatMap((amount) =>
			["0", "1", "100", "", "abc"].map((available) => ({
				amount,
				available,
				within: isAmountWithinBalance(amount, available),
				exceeds: exceedsBalance(amount, available),
			})),
		),
		avgPrices: ["1000", "0", "-50", "", "abc"].flatMap((notional) =>
			["3", "0", "-0.5", "", "7"].map((size) => {
				const out = getAvgPrice(notional, size);
				return { notional, size, out: out === null ? null : num(out) };
			}),
		),
		riskRewards: [null, 0, 50, -50, 12.5].flatMap((tpPnl) =>
			[null, 0, -10, 10, -0.3].map((slPnl) => {
				const out = getRiskRewardRatio(tpPnl, slPnl);
				return { tpPnl, slPnl, out: out === null ? null : num(out) };
			}),
		),
	};
}

function tradeMathVectors() {
	return {
		source:
			"apps/terminal/src/lib/trade/{tpsl,open-orders,order-history-status,outcome-label}.ts and domain/trade/order/metrics.ts",
		model: { meta: relative(repo, FIXTURES.meta), outcomeMeta: relative(repo, FIXTURES.outcomeMainnet) },
		outcomeInfos: relative(repo, FIXTURES.outcomeHoldings),
		tpsl: tpslVectors(),
		metrics: metricsVectors(),
		openOrders: openOrderVectors(),
		outcomeLabels: outcomeLabelVectors(),
		numbers: numbersVectors(),
	};
}

export function accountVectors(): Record<string, unknown> {
	return {
		"account-big.json": bigVectors(),
		"account-state.json": accountStateVectors(),
		"account-math.json": accountMathVectors(),
		"account-trade.json": tradeMathVectors(),
	};
}
