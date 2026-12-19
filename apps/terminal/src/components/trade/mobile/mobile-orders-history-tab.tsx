import { t } from "@lingui/core/macro";
import { Skeleton } from "boneyard-js/react";
import type { ReactNode } from "react";
import { useConnection } from "wagmi";
import { MAX_HISTORY_ROWS } from "@/config/trade";
import { getCoinDecimals } from "@/domain/market/model";
import { parseOutcomeCoin } from "@/domain/market/outcome-coin";
import { type ActivityFilter, matchesActivityFilter } from "@/domain/trade/activity-filter";
import { cn } from "@/lib/cn";
import { formatDateTimeShort } from "@/lib/format";
import { useMarkets, useSubscription } from "@/lib/hyperliquid";
import {
	formatOrderSizeAtPrice,
	getActivityRowName,
	getActivityVenueLabel,
	getOrderPositionSide,
	getOrderTitleMeta,
	joinRowParts,
} from "@/lib/trade/activity-rows";
import { formatOrderHistoryStatus } from "@/lib/trade/order-history-status";
import { useExchangeScope } from "@/providers/exchange-scope";
import { useMarketActions } from "@/stores/use-market-store";
import { ActivityEmptyState } from "./list/activity-empty-state";
import { ActivityFilterBar } from "./list/activity-filter-bar";
import { CoinAvatar } from "./list/coin-avatar";
import { ListGroup } from "./list/list-group";
import { ListRow } from "./list/list-row";

const STATUS_CLASSES: Record<string, string> = {
	filled: "text-fg",
	open: "text-fg",
	triggered: "text-fg",
	rejected: "text-error",
};

interface Props {
	filter?: ActivityFilter;
	onFilterChange?: (next: ActivityFilter) => void;
	filterTrailing?: ReactNode;
	className?: string;
}

export function MobileOrdersHistoryTab({ filter = "all", onFilterChange, filterTrailing, className }: Props) {
	const { address, isConnected } = useConnection();
	const { scope } = useExchangeScope();
	const { setSelectedMarket } = useMarketActions();
	const markets = useMarkets();
	const {
		data: historicalOrdersEvent,
		status,
		error,
	} = useSubscription("userHistoricalOrders", { user: address ?? "0x0" }, { enabled: isConnected && !!address });

	const orders =
		historicalOrdersEvent?.orderHistory
			?.slice()
			.sort((a, b) => b.statusTimestamp - a.statusTimestamp)
			.slice(0, MAX_HISTORY_ROWS)
			.filter((entry) => matchesActivityFilter(markets.getMarket(entry.order.coin), filter)) ?? [];

	if (!isConnected) {
		return (
			<p className="px-4 py-10 text-center text-xs text-fg-muted">{t`Connect your wallet to view order history.`}</p>
		);
	}

	if (status === "error") {
		return (
			<div className={cn("flex-1 min-h-0 flex flex-col", className)}>
				{onFilterChange && <ActivityFilterBar value={filter} onChange={onFilterChange} trailing={filterTrailing} />}
				<div className="flex flex-col items-center gap-1 px-4 py-10 text-center text-xs">
					<span className="text-error">{t`Failed to load order history.`}</span>
					{error instanceof Error && <span className="text-fg-muted">{error.message}</span>}
				</div>
			</div>
		);
	}

	const isLoading = status === "subscribing" || status === "idle";

	return (
		<Skeleton name="orders-history-tab" loading={isLoading}>
			<div className={cn("flex-1 min-h-0 flex flex-col", className)}>
				{onFilterChange && <ActivityFilterBar value={filter} onChange={onFilterChange} trailing={filterTrailing} />}
				<div className="flex-1 min-h-0 overflow-y-auto pb-4">
					{orders.length === 0 ? (
						!isLoading && (
							<ActivityEmptyState
								message={t`No order history found.`}
								filteredMessage={(venue) => t`No order history on ${venue}`}
								filter={filter}
								onFilterChange={onFilterChange}
							/>
						)
					) : (
						<ListGroup>
							{orders.map((entry) => {
								const { order } = entry;
								const market = markets.getMarket(order.coin);
								const name = getActivityRowName(order.coin, market);
								const sizeAndPrice = formatOrderSizeAtPrice(
									order.origSz,
									order.limitPx,
									order.orderType,
									getCoinDecimals(markets, order.coin),
								);

								return (
									<ListRow
										key={`${order.oid}-${entry.statusTimestamp}`}
										leading={<CoinAvatar coin={order.coin} side={getOrderPositionSide(order.side)} />}
										title={name}
										titleMeta={getOrderTitleMeta(order.orderType, order.side)}
										subtitle={joinRowParts([
											getActivityVenueLabel(order.coin, market, true),
											sizeAndPrice,
											formatDateTimeShort(entry.statusTimestamp),
										])}
										value={
											<span className={cn("capitalize", STATUS_CLASSES[entry.status] ?? "text-fg-muted")}>
												{formatOrderHistoryStatus(entry.status)}
											</span>
										}
										onClick={parseOutcomeCoin(order.coin) ? undefined : () => setSelectedMarket(scope, order.coin)}
										aria-label={t`Switch to ${name} market`}
									/>
								);
							})}
						</ListGroup>
					)}
				</div>
			</div>
		</Skeleton>
	);
}
