import type { TwapOrderParameters } from "@nktkas/hyperliquid";
import { TWAP_MINUTES_MAX, TWAP_MINUTES_MIN } from "@/config/trade";
import { getMarketCapabilities } from "@/domain/market/capabilities";
import type { ListedMarket } from "@/domain/market/model";
import { formatSizeForOrder, ORDER_PLAN_ERRORS, OrderBuildError, type OrderPlanError } from "@/domain/trade/orders";
import { clampInt, toSafeBig } from "@/lib/trade/numbers";
import type { Side } from "@/lib/trade/types";

export interface TwapIntent {
	market: ListedMarket;
	side: Side;
	sizeValue: string;
	markPx: string;
	reduceOnly: boolean;
	minutes: number | null;
	randomize: boolean;
}

type TwapAction = TwapOrderParameters & { twap: { s: string } };

export type TwapPlan = { action: TwapAction; errors: [] } | { action: null; errors: OrderPlanError[] };

function isBelowOutcomeMinimum({ market, markPx }: TwapIntent, size: string): boolean {
	return market.kind === "outcome" && toSafeBig(markPx).times(size).lt(getMarketCapabilities(market).minOrderValue);
}

export function buildTwapPlan(intent: TwapIntent): TwapPlan {
	try {
		const size = formatSizeForOrder(intent.sizeValue, intent.market);
		if (isBelowOutcomeMinimum(intent, size)) {
			return { action: null, errors: [ORDER_PLAN_ERRORS.belowOutcomeMinNotional] };
		}
		return {
			action: {
				twap: {
					a: intent.market.assetId,
					b: intent.side === "buy",
					s: size,
					r: intent.reduceOnly,
					m: clampInt(Math.round(intent.minutes ?? 0), TWAP_MINUTES_MIN, TWAP_MINUTES_MAX),
					t: intent.randomize,
				},
			},
			errors: [],
		};
	} catch (error) {
		if (error instanceof OrderBuildError) return { action: null, errors: [error.reason] };
		throw error;
	}
}
