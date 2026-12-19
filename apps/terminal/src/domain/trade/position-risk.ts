import type Big from "big.js";
import { type Numeric, toBig } from "@/lib/trade/numbers";

export type PositionRiskLevel = "none" | "warn" | "hot";

const RISK_THRESHOLDS: ReadonlyArray<{ level: Exclude<PositionRiskLevel, "none">; belowPercent: number }> = [
	{ level: "hot", belowPercent: 5 },
	{ level: "warn", belowPercent: 15 },
];

export interface PositionRisk {
	liqDistancePercent: string;
	level: PositionRiskLevel;
}

export function getPositionRisk(markPx: Numeric, liquidationPx: Numeric): PositionRisk | null {
	const mark = toBig(markPx);
	const liq = toBig(liquidationPx);
	if (!mark || !liq || mark.lte(0) || liq.lte(0)) return null;
	const distance = mark.minus(liq).abs().div(mark).times(100);
	const level = RISK_THRESHOLDS.find((threshold) => distance.lt(threshold.belowPercent))?.level ?? "none";
	return { liqDistancePercent: distance.toString(), level };
}

export interface PriceTrackInput {
	liqPx: string;
	entryPx: string;
	markPx: string;
	endPx?: string;
	slPx?: string;
}

export interface PriceTrackLayout {
	entry: number;
	mark: number;
	sl: number | null;
	band: { left: number; width: number; tone: "gain" | "loss" };
}

function farEnd(liq: Big, entry: Big, mark: Big): Big {
	const mirrored = entry.times(2).minus(liq);
	return mark.minus(liq).abs().gt(mirrored.minus(liq).abs()) ? mark : mirrored;
}

function percentAlong(px: Big, start: Big, end: Big): number {
	const span = end.minus(start);
	if (span.eq(0)) return 0;
	const ratio = px.minus(start).div(span).times(100).toNumber();
	return Math.min(100, Math.max(0, ratio));
}

export function getPriceTrackLayout({ liqPx, entryPx, markPx, endPx, slPx }: PriceTrackInput): PriceTrackLayout | null {
	const liq = toBig(liqPx);
	const entry = toBig(entryPx);
	const mark = toBig(markPx);
	if (!liq || !entry || !mark) return null;
	const end = toBig(endPx) ?? farEnd(liq, entry, mark);
	const sl = toBig(slPx);
	const entryAt = percentAlong(entry, liq, end);
	const markAt = percentAlong(mark, liq, end);
	return {
		entry: entryAt,
		mark: markAt,
		sl: sl ? percentAlong(sl, liq, end) : null,
		band: {
			left: Math.min(entryAt, markAt),
			width: Math.abs(markAt - entryAt),
			tone: markAt >= entryAt ? "gain" : "loss",
		},
	};
}
