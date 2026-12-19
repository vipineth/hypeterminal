import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { Skeleton } from "boneyard-js/react";
import { useConnection } from "wagmi";
import { HL_ALL_DEXS } from "@/config/app";
import { type ActivityFilter, matchesActivityFilter } from "@/domain/trade/activity-filter";
import { useCancelOrders } from "@/hooks/trade/use-cancel-orders";
import { cn } from "@/lib/cn";
import { formatUSD } from "@/lib/format";
import { useMarkets, useSubscription } from "@/lib/hyperliquid";
import { getOrdersNotional } from "@/lib/trade/activity-rows";
import { getOrderCancels } from "@/lib/trade/open-orders";
import { ActivityEmptyState } from "./list/activity-empty-state";
import { ActivityFilterBar } from "./list/activity-filter-bar";
import { ListGroup } from "./list/list-group";
import { OpenOrderRow } from "./open-order-row";

interface Props {
	filter?: ActivityFilter;
	onFilterChange?: (next: ActivityFilter) => void;
	className?: string;
}

export function MobileOrdersTab({ filter = "all", onFilterChange, className }: Props) {
	const { address, isConnected } = useConnection();
	const markets = useMarkets();
	const { cancel, cancelAll, cancellingOids, isCancellingAll, error: cancelError } = useCancelOrders();

	const {
		data: openOrdersEvent,
		status,
		error,
	} = useSubscription(
		"openOrders",
		{ user: address ?? "0x0", dex: HL_ALL_DEXS },
		{ enabled: isConnected && !!address },
	);

	const openOrders = openOrdersEvent?.orders ?? [];

	const visibleOrders = openOrders.filter(
		(order) => !order.isPositionTpsl && matchesActivityFilter(markets.getMarket(order.coin), filter),
	);
	const hasHiddenTpSl = openOrders.some((order) => order.isPositionTpsl);
	const actionError = cancelError?.message;

	if (!isConnected) {
		return (
			<p className="px-4 py-10 text-center text-xs text-fg-muted">{t`Connect your wallet to view open orders.`}</p>
		);
	}

	if (status === "error") {
		return (
			<div className="flex flex-col items-center gap-1 px-4 py-10 text-center text-xs">
				<span className="text-error">{t`Failed to load open orders.`}</span>
				{error instanceof Error && <span className="text-fg-muted">{error.message}</span>}
			</div>
		);
	}

	const notional = formatUSD(getOrdersNotional(visibleOrders), { compact: false });
	const visibleCount = visibleOrders.length;

	const isLoading = status === "subscribing" || status === "idle";

	return (
		<Skeleton name="orders-tab" loading={isLoading}>
			<div className={cn("flex-1 min-h-0 flex flex-col", className)}>
				{visibleCount > 0 && (
					<p className="px-4 pt-2.5 text-2xs text-fg-muted tabular-nums">{t`${visibleCount} open · ${notional} notional`}</p>
				)}
				{onFilterChange && (
					<ActivityFilterBar
						value={filter}
						onChange={onFilterChange}
						trailing={
							visibleCount > 0 && (
								<Button
									variant="link"
									intent="error"
									size="xs"
									className="px-0"
									onClick={() => cancelAll(visibleOrders)}
									disabled={isCancellingAll || !getOrderCancels(visibleOrders, markets)}
								>
									{isCancellingAll ? t`Canceling...` : t`Cancel all`}
								</Button>
							)
						}
					/>
				)}
				{actionError && <p className="px-4 pb-1 text-2xs text-error">{actionError}</p>}
				<div className="flex-1 min-h-0 overflow-y-auto pb-4">
					{visibleCount === 0 ? (
						!isLoading && (
							<ActivityEmptyState
								message={t`No open orders.`}
								filteredMessage={(venue) => t`No open orders on ${venue}`}
								filter={filter}
								onFilterChange={onFilterChange}
							/>
						)
					) : (
						<ListGroup>
							{visibleOrders.map((order) => (
								<OpenOrderRow
									key={order.oid}
									order={order}
									isCancelling={cancellingOids.has(order.oid)}
									onCancel={() => cancel(order)}
								/>
							))}
						</ListGroup>
					)}
					{hasHiddenTpSl && (
						<p className="px-8 pt-2.5 text-2xs text-fg-muted">
							{t`TP/SL orders attached to a position live in its detail sheet.`}
						</p>
					)}
				</div>
			</div>
		</Skeleton>
	);
}
