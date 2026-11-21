import { t } from "@lingui/core/macro";
import { parseOutcomeCoin } from "@/domain/market/outcome-coin";
import type { MarketKind } from "@/lib/hyperliquid/markets";
import type { OrderSide } from "@/lib/trade/open-orders";

export function getSideLabel(side: OrderSide, coin: string, kind: MarketKind | undefined): string {
	if (kind === "spot" || parseOutcomeCoin(coin)) return side === "B" ? t`Buy` : t`Sell`;
	return side === "B" ? t`Long` : t`Short`;
}
