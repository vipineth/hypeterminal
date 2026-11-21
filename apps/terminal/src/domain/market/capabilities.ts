import { ORDER_MIN_NOTIONAL_USD } from "@/config/trade";
import type { Market } from "@/domain/market/model";

export const OUTCOME_PRICE_DECIMALS = 5;
export const OUTCOME_SIZE_DECIMALS = 0;
export const OUTCOME_MIN_ORDER_VALUE = 1;

export interface MarketCapabilities {
	isLeveraged: boolean;
	hasMarginMode: boolean;
	hasFunding: boolean;
	hasTpSl: boolean;
	hasReduceOnly: boolean;
	maxLeverage: number;
	allowsCrossMargin: boolean;
	isOnlyIsolated: boolean;
	isCanonical: boolean | null;
	minOrderValue: number;
}

const UNLEVERAGED: MarketCapabilities = {
	isLeveraged: false,
	hasMarginMode: false,
	hasFunding: false,
	hasTpSl: false,
	hasReduceOnly: false,
	maxLeverage: 1,
	allowsCrossMargin: false,
	isOnlyIsolated: false,
	isCanonical: null,
	minOrderValue: ORDER_MIN_NOTIONAL_USD,
};

export function getMarketCapabilities(market: Market | null | undefined): MarketCapabilities {
	if (!market) return UNLEVERAGED;

	switch (market.kind) {
		case "spot":
			return { ...UNLEVERAGED, isCanonical: market.isCanonical };
		case "outcome":
			return { ...UNLEVERAGED, minOrderValue: OUTCOME_MIN_ORDER_VALUE };
		case "perp":
		case "builderPerp":
			return {
				isLeveraged: true,
				hasMarginMode: market.crossAllowed,
				hasFunding: true,
				hasTpSl: true,
				hasReduceOnly: true,
				maxLeverage: market.maxLeverage,
				allowsCrossMargin: market.crossAllowed,
				isOnlyIsolated: !market.crossAllowed,
				isCanonical: null,
				minOrderValue: ORDER_MIN_NOTIONAL_USD,
			};
	}
}
