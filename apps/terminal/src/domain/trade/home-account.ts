import Big from "big.js";
import { DEFAULT_QUOTE_TOKEN } from "@/config/app";
import { type Dex, isPerpLike, type Market, type QuoteToken } from "@/domain/market/model";
import { parseOutcomeCoin } from "@/domain/market/outcome-coin";
import type { ClearinghouseState, ReadyAccount } from "@/domain/trade/account-mode";
import { getAccountSummary } from "@/domain/trade/balances";
import { dexVenue, MAIN_PERP, SPOT, type TransferRoute, type Venue } from "@/domain/trade/dex-transfer";
import { toSafeBig } from "@/lib/trade/numbers";

const MAIN_DEX = "";
const MAIN_COLLATERAL: QuoteToken = { name: DEFAULT_QUOTE_TOKEN, displayName: DEFAULT_QUOTE_TOKEN, tokenId: null };

export type MarginHealth = "healthy" | "caution" | "atRisk";

export interface MarginUsage {
	ratio: string;
	health: MarginHealth;
}

const MARGIN_HEALTH_THRESHOLDS: ReadonlyArray<{ health: Exclude<MarginHealth, "healthy">; fromRatio: number }> = [
	{ health: "atRisk", fromRatio: 0.8 },
	{ health: "caution", fromRatio: 0.5 },
];

export type VenueSummary =
	| {
			kind: "perp";
			venue: Extract<Venue, { kind: "perp" }>;
			collateral: QuoteToken | null;
			balance: string;
			unrealizedPnl: string;
			marginUsed: string;
			marginUsage: MarginUsage | null;
			withdrawable: string;
			positionCount: number;
	  }
	| {
			kind: "spot";
			venue: Extract<Venue, { kind: "spot" }>;
			balance: string;
			coins: string[];
			outcomeCount: number;
			canTransfer: boolean;
	  };

export interface VenueTransferRoutes {
	in: TransferRoute;
	out: TransferRoute;
}

function getMarginUsage(marginUsed: Big, accountValue: Big): MarginUsage | null {
	if (!accountValue.gt(0)) return null;
	const ratio = marginUsed.div(accountValue);
	const health = MARGIN_HEALTH_THRESHOLDS.find((threshold) => ratio.gte(threshold.fromRatio))?.health ?? "healthy";
	return { ratio: ratio.toFixed(), health };
}

function sumUnrealizedPnl(state: ClearinghouseState): Big {
	return state.assetPositions.reduce((sum, entry) => sum.plus(toSafeBig(entry.position.unrealizedPnl)), Big(0));
}

function countOpenPositions(state: ClearinghouseState): number {
	return state.assetPositions.filter((entry) => !toSafeBig(entry.position.szi).eq(0)).length;
}

export function getTotalEquity(account: ReadyAccount): string {
	const summary = getAccountSummary(account, undefined);
	if (summary.status !== "ready") return "0";
	return toSafeBig(summary.spotEquity).plus(toSafeBig(summary.perpsEquity)).toFixed();
}

export function getAccountMarginUsage(account: ReadyAccount): MarginUsage | null {
	if (account.ledger !== "perDex") return null;
	let marginUsed = Big(0);
	let accountValue = Big(0);
	for (const state of account.dexes.values()) {
		marginUsed = marginUsed.plus(toSafeBig(state.marginSummary.totalMarginUsed));
		accountValue = accountValue.plus(toSafeBig(state.marginSummary.accountValue));
	}
	return getMarginUsage(marginUsed, accountValue);
}

function getPerpVenue(name: string, state: ClearinghouseState, dexes: readonly Dex[]): VenueSummary {
	const accountValue = toSafeBig(state.marginSummary.accountValue);
	const marginUsed = toSafeBig(state.marginSummary.totalMarginUsed);
	return {
		kind: "perp",
		venue: { kind: "perp", dex: name },
		collateral:
			name === MAIN_DEX ? MAIN_COLLATERAL : (dexes.find((entry) => entry.name === name)?.collateralToken ?? null),
		balance: accountValue.toFixed(),
		unrealizedPnl: sumUnrealizedPnl(state).toFixed(),
		marginUsed: marginUsed.toFixed(),
		marginUsage: getMarginUsage(marginUsed, accountValue),
		withdrawable: toSafeBig(state.withdrawable).toFixed(),
		positionCount: countOpenPositions(state),
	};
}

function isEmptyVenue(summary: VenueSummary): boolean {
	if (summary.kind === "spot") return summary.coins.length === 0 && summary.outcomeCount === 0;
	return !toSafeBig(summary.balance).gt(0) && summary.positionCount === 0;
}

function getPerpVenues(account: ReadyAccount, dexes: readonly Dex[]): VenueSummary[] {
	if (account.ledger !== "perDex") return [];
	const venues = [...account.dexes].map(([name, state]) => getPerpVenue(name, state, dexes));
	return venues
		.filter((summary) => !isEmptyVenue(summary))
		.sort((a, b) => {
			if (a.kind === "perp" && a.venue.dex === MAIN_DEX) return -1;
			if (b.kind === "perp" && b.venue.dex === MAIN_DEX) return 1;
			return toSafeBig(b.balance).cmp(toSafeBig(a.balance));
		});
}

function getSpotVenue(account: ReadyAccount): VenueSummary {
	const held = account.spot.balances
		.filter((balance) => !toSafeBig(balance.total).eq(0))
		.map((balance) => balance.coin);
	const coins = held.filter((coin) => !parseOutcomeCoin(coin));
	const outcomeCount = held.length - coins.length;
	const summary = getAccountSummary(account, undefined);
	const balance = summary.status === "ready" ? summary.spotEquity : "0";
	return {
		kind: "spot",
		venue: { kind: "spot" },
		balance,
		coins,
		outcomeCount,
		canTransfer: account.ledger === "perDex",
	};
}

export function getVenueSummary(account: ReadyAccount, dexes: readonly Dex[], venue: Venue): VenueSummary | null {
	if (venue.kind === "spot") return getSpotVenue(account);
	if (account.ledger !== "perDex") return null;
	const state = account.dexes.get(venue.dex);
	return state ? getPerpVenue(venue.dex, state, dexes) : null;
}

export function getVenueSummaries(account: ReadyAccount, dexes: readonly Dex[]): VenueSummary[] {
	const perps = getPerpVenues(account, dexes);
	const spot = getSpotVenue(account);
	if (isEmptyVenue(spot)) return perps;
	const [main, ...builders] = perps;
	if (main?.kind === "perp" && main.venue.dex === MAIN_DEX) return [main, spot, ...builders];
	return [spot, ...perps];
}

export function getVenueTransferRoutes(summary: VenueSummary): VenueTransferRoutes | null {
	if (summary.kind === "spot") {
		return summary.canTransfer ? { in: { from: MAIN_PERP, to: SPOT }, out: { from: SPOT, to: MAIN_PERP } } : null;
	}
	if (summary.venue.dex === MAIN_DEX) return { in: { from: SPOT, to: MAIN_PERP }, out: { from: MAIN_PERP, to: SPOT } };
	if (!summary.collateral) return null;
	const source = summary.collateral.name === DEFAULT_QUOTE_TOKEN ? MAIN_PERP : SPOT;
	const dex = dexVenue(summary.venue.dex);
	return { in: { from: source, to: dex }, out: { from: dex, to: source } };
}

export function isCoinInVenue(coin: string, market: Market | undefined, venue: Venue): boolean {
	if (venue.kind === "spot") return market?.kind === "spot" || parseOutcomeCoin(coin) !== null;
	return market !== undefined && isPerpLike(market) && market.dex.name === venue.dex;
}
