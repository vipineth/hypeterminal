import { get24hChange } from "@/domain/market/calculations";
import type { UnifiedMarketInfo } from "@/lib/hyperliquid/hooks/useMarketsInfo";
import { toSafeBig } from "@/lib/trade/numbers";

const MIN_MOVER_VOLUME_USD = 1_000_000;

export interface Mover {
	market: UnifiedMarketInfo;
	changePercent: number;
}

export function getTopMovers(markets: readonly UnifiedMarketInfo[], count: number): Mover[] {
	const movers: Mover[] = [];
	for (const market of markets) {
		if (market.isDelisted) continue;
		if (toSafeBig(market.dayNtlVlm).lt(MIN_MOVER_VOLUME_USD)) continue;
		const changePercent = get24hChange(market.prevDayPx, market.markPx);
		if (changePercent === null) continue;
		movers.push({ market, changePercent });
	}
	return movers
		.sort((a, b) => Math.abs(b.changePercent) - Math.abs(a.changePercent))
		.slice(0, count)
		.sort((a, b) => b.changePercent - a.changePercent);
}
