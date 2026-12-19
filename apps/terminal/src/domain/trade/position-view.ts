import Big from "big.js";
import { BIG_ZERO, type Numeric, toBig } from "@/lib/trade/numbers";

export type PositionSide = "long" | "short";
export type ValueTone = "up" | "down";

export const CLOSE_PERCENTS = [25, 50, 75, 100] as const;
export type ClosePercent = (typeof CLOSE_PERCENTS)[number];

export function getPositionSide(szi: Numeric): PositionSide {
	return toBig(szi)?.lt(0) ? "short" : "long";
}

export function getValueTone(value: Numeric, displayDecimals = 2): ValueTone | undefined {
	const num = toBig(value);
	if (!num || num.round(displayDecimals).eq(0)) return undefined;
	return num.gt(0) ? "up" : "down";
}

export function getAbsSize(szi: Numeric): string {
	return toBig(szi)?.abs().toFixed() ?? "0";
}

export function sumUnrealizedPnl(positions: readonly { unrealizedPnl: string }[]): string {
	return positions.reduce((sum, position) => sum.plus(toBig(position.unrealizedPnl) ?? BIG_ZERO), BIG_ZERO).toString();
}

export function getFundingPaid(cumFundingSinceOpen: Numeric): string | null {
	return toBig(cumFundingSinceOpen)?.neg().toString() ?? null;
}

export function getCloseSize(szi: Numeric, percent: ClosePercent, szDecimals: number): string {
	const abs = toBig(szi)?.abs();
	if (!abs) return "";
	if (percent === 100) return abs.toFixed();
	return abs.times(percent).div(100).round(szDecimals, Big.roundDown).toFixed();
}

export function isFullClose(szi: Numeric, size: Numeric): boolean {
	const abs = toBig(szi)?.abs();
	const closeSize = toBig(size);
	return !!abs && !!closeSize && closeSize.eq(abs);
}

export function isValidCloseSize(szi: Numeric, size: Numeric): boolean {
	const abs = toBig(szi)?.abs();
	const closeSize = toBig(size);
	return !!abs && !!closeSize && closeSize.gt(0) && closeSize.lte(abs);
}

interface CloseEstimateInput {
	szi: Numeric;
	entryPx: Numeric;
	marginUsed: Numeric;
	exitPx: Numeric;
	size: Numeric;
	feeRate: number;
}

export interface CloseEstimate {
	pnl: string;
	roe: string | null;
	fee: string;
}

export function getCloseEstimate({
	szi,
	entryPx,
	marginUsed,
	exitPx,
	size,
	feeRate,
}: CloseEstimateInput): CloseEstimate | null {
	const position = toBig(szi);
	const entry = toBig(entryPx);
	const exit = toBig(exitPx);
	const closeSize = toBig(size);
	if (!position || position.eq(0) || !entry || !exit || !closeSize || closeSize.lte(0)) return null;

	const direction = position.gt(0) ? 1 : -1;
	const pnl = exit.minus(entry).times(closeSize).times(direction);
	const margin = toBig(marginUsed);
	const closedMargin = margin?.times(closeSize).div(position.abs());
	const roe = closedMargin?.gt(0) ? pnl.div(closedMargin).toString() : null;
	const fee = exit.times(closeSize).times(feeRate);

	return { pnl: pnl.toString(), roe, fee: fee.toString() };
}

export function isSizeOverPosition(szi: Numeric, size: Numeric): boolean {
	const abs = toBig(szi)?.abs();
	const closeSize = toBig(size);
	return !!abs && !!closeSize && closeSize.gt(abs);
}
