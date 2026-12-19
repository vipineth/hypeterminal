import type { TradesWsEvent } from "@nktkas/hyperliquid";

export type RawTrade = TradesWsEvent[number];

const tradeTime = new Intl.DateTimeFormat([], {
	hour: "2-digit",
	minute: "2-digit",
	second: "2-digit",
});

export function getTradeKey(hash: string, tid: number | string): string {
	return `${hash}:${tid}`;
}

export function formatTradeTime(time: number): string {
	const date = new Date(time);
	return Number.isNaN(date.getTime()) ? date.toString() : tradeTime.format(date);
}
