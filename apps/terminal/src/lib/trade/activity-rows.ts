import { t } from "@lingui/core/macro";
import Big from "big.js";
import type { Market } from "@/domain/market/model";
import { getAbsSize, getPositionSide, type PositionSide } from "@/domain/trade/position-view";
import { formatDateTime, formatNumber, formatPrice, formatToken, formatUSD } from "@/lib/format";
import type { Position } from "@/lib/hyperliquid";
import { toBig } from "@/lib/trade/numbers";
import {
	getOrderValue,
	isClosePositionOrder,
	isMarketTriggerOrder,
	isStopOrder,
	isTakeProfitOrder,
	type OpenOrder,
	type OrderSide,
} from "@/lib/trade/open-orders";

type RowPart = string | null | undefined | false;

export function joinRowParts(parts: readonly RowPart[]): string {
	return parts.filter(Boolean).join(" · ");
}

export function getActivityRowName(coin: string, market: Market | undefined): string {
	if (!market) return coin;
	if (market.kind === "spot") return market.pairName;
	return market.name;
}

export function getActivityVenueLabel(market: Market | undefined, includePerp: boolean): string | null {
	if (!market) return null;
	if (market.kind === "spot") return t`Spot`;
	if (market.kind === "builderPerp") return market.dex.name;
	return includePerp ? t`Perp` : null;
}

export function getBuySellLabel(side: OrderSide): string {
	return side === "B" ? t`Buy` : t`Sell`;
}

export function getOrderPositionSide(side: OrderSide): PositionSide {
	return side === "B" ? "long" : "short";
}

export function getOrderTitleMeta(orderType: string, side: OrderSide): string {
	return `${orderType} ${getBuySellLabel(side)}`;
}

export function getTriggerComparator(order: OpenOrder): "≥" | "≤" | null {
	if (!order.isTrigger) return null;
	const isBuy = order.side === "B";
	if (isStopOrder(order)) return isBuy ? "≥" : "≤";
	if (isTakeProfitOrder(order)) return isBuy ? "≤" : "≥";
	return null;
}

export function getOrderFilledPercent(order: OpenOrder): string | null {
	const orig = toBig(order.origSz);
	const remaining = toBig(order.sz);
	if (!orig || !remaining || orig.lte(0)) return null;
	const filled = orig.minus(remaining);
	if (filled.lte(0)) return null;
	return filled.div(orig).times(100).toFixed(0, Big.roundDown);
}

export function getOrdersNotional(orders: readonly OpenOrder[]): string {
	return orders.reduce((sum, order) => sum.plus(getOrderValue(order) ?? 0), Big(0)).toString();
}

export function getDayLabel(daysAgo: number, time: number): string {
	if (daysAgo === 0) return t`Today`;
	if (daysAgo === 1) return t`Yesterday`;
	return formatDateTime(time, { month: "short", day: "numeric" });
}

export function formatRowPrice(price: string, market: Market | undefined): string {
	return formatPrice(price, { decimals: market?.priceDecimals, style: "decimal" });
}

export function formatSizeAtPrice(size: string, price: string, market: Market | undefined): string {
	return `${formatNumber(size, market?.szDecimals)} @ ${formatRowPrice(price, market)}`;
}

export function formatOrderSizeAtPrice(
	size: string,
	limitPx: string,
	orderType: string,
	market: Market | undefined,
): string {
	if (orderType.endsWith("Market")) return formatNumber(size, market?.szDecimals);
	return formatSizeAtPrice(size, limitPx, market);
}

export function getOpenOrderSubtitle(order: OpenOrder, market: Market | undefined): string {
	const size = isClosePositionOrder(order) ? t`Close position` : formatNumber(order.origSz, market?.szDecimals);
	const sizeAndPrice = isMarketTriggerOrder(order) ? size : `${size} @ ${formatRowPrice(order.limitPx, market)}`;
	const comparator = getTriggerComparator(order);
	const triggerPx = formatRowPrice(order.triggerPx, market);
	const filled = getOrderFilledPercent(order);

	return joinRowParts([
		getActivityVenueLabel(market, false),
		sizeAndPrice,
		comparator && t`Trigger ${comparator} ${triggerPx}`,
		filled && t`${filled}% filled`,
		order.reduceOnly && !order.isPositionTpsl && t`Reduce only`,
	]);
}

export function getPositionSubtitle(position: Position, market: Market | undefined): string {
	const side = getPositionSide(position.szi) === "long" ? t`Long` : t`Short`;
	const size = `${formatNumber(getAbsSize(position.szi))} ${market?.shortName ?? position.coin}`;
	if (market?.kind === "builderPerp") {
		const mode = position.leverage.type === "isolated" ? t`Iso` : t`Cross`;
		return `${market.dex.name} · ${side} ${size} · ${mode}`;
	}
	const entry = formatNumber(position.entryPx, market?.priceDecimals);
	return t`${side} ${size} · Entry ${entry}`;
}

const SMALL_USD = { minimumFractionDigits: 2, maximumFractionDigits: 4, compact: false } as const;

export function formatSmallUsd(value: string, signed = false): string {
	return formatUSD(value, signed ? { ...SMALL_USD, signDisplay: "exceptZero" } : SMALL_USD);
}

export function formatFee(fee: string, feeToken: string): string {
	if (feeToken === "USDC") return formatSmallUsd(fee);
	return formatToken(fee, { symbol: feeToken });
}
