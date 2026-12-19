import { ButtonIcon } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { XIcon } from "@phosphor-icons/react";
import { Skeleton } from "boneyard-js/react";
import { useMemo } from "react";
import { useConnection } from "wagmi";
import { TimeTicker } from "@/components/ui/time-ticker";
import { HL_ALL_DEXS } from "@/config/app";
import { getAvgPrice } from "@/domain/market";
import { getCoinAssetId } from "@/domain/market/model";
import { type ActivityFilter, matchesActivityFilter } from "@/domain/trade/activity-filter";
import { cn } from "@/lib/cn";
import { formatDuration, formatNumber, formatPrice } from "@/lib/format";
import { useExchange, useMarkets, useSubscription } from "@/lib/hyperliquid";
import {
	getActivityRowName,
	getActivityVenueLabel,
	getBuySellLabel,
	getOrderPositionSide,
	joinRowParts,
} from "@/lib/trade/activity-rows";
import { useExchangeScope } from "@/providers/exchange-scope";
import { useMarketActions } from "@/stores/use-market-store";
import { ActivityEmptyState } from "./list/activity-empty-state";
import { ActivityFilterBar } from "./list/activity-filter-bar";
import { CoinAvatar } from "./list/coin-avatar";
import { ListGroup } from "./list/list-group";
import { ListRow } from "./list/list-row";

interface Props {
	filter?: ActivityFilter;
	onFilterChange?: (next: ActivityFilter) => void;
	className?: string;
}

export function MobileTwapTab({ filter = "all", onFilterChange, className }: Props) {
	const { address, isConnected } = useConnection();
	const { scope } = useExchangeScope();
	const { setSelectedMarket } = useMarketActions();
	const { data: twapStatesEvent } = useSubscription(
		"twapStates",
		{ user: address ?? "0x0", dex: HL_ALL_DEXS },
		{ enabled: isConnected && !!address },
	);
	const markets = useMarkets();
	const { mutate: cancelTwap, isPending: isCancelling } = useExchange("twapCancel");

	const twapStates = twapStatesEvent?.states ?? [];
	const activeOrders = useMemo(
		() =>
			twapStates.map(([twapId, state]) => ({ twapId, state })).sort((a, b) => b.state.timestamp - a.state.timestamp),
		[twapStates],
	);
	const visibleOrders = activeOrders.filter(({ state }) =>
		matchesActivityFilter(markets.getMarket(state.coin), filter),
	);
	const visibleCount = visibleOrders.length;
	const isLoading = !twapStatesEvent;

	if (!isConnected) {
		return (
			<p className="px-4 py-10 text-center text-xs text-fg-muted">{t`Connect your wallet to view TWAP orders.`}</p>
		);
	}

	return (
		<Skeleton name="twap-tab" loading={isLoading}>
			<div className={cn("flex-1 min-h-0 flex flex-col", className)}>
				{visibleCount > 0 && (
					<p className="px-4 pt-2.5 text-2xs text-fg-muted tabular-nums">{t`${visibleCount} active`}</p>
				)}
				{onFilterChange && <ActivityFilterBar value={filter} onChange={onFilterChange} />}
				<div className="flex-1 min-h-0 overflow-y-auto pb-4">
					{visibleCount === 0 ? (
						!isLoading && (
							<ActivityEmptyState
								message={t`No active TWAP orders.`}
								filteredMessage={(venue) => t`No active TWAP orders on ${venue}`}
								filter={filter}
								onFilterChange={onFilterChange}
							/>
						)
					) : (
						<ListGroup>
							{visibleOrders.map(({ twapId, state }) => {
								const market = markets.getMarket(state.coin);
								const name = getActivityRowName(state.coin, market);
								const sideLabel = getBuySellLabel(state.side);
								const executed = `${formatNumber(state.executedSz, market?.szDecimals)} / ${formatNumber(state.sz, market?.szDecimals)}`;
								const avgPrice = formatPrice(getAvgPrice(state.executedNtl, state.executedSz), {
									decimals: market?.priceDecimals,
								});

								return (
									<ListRow
										key={twapId}
										leading={<CoinAvatar coin={state.coin} side={getOrderPositionSide(state.side)} />}
										title={name}
										titleMeta={joinRowParts([t`TWAP ${sideLabel}`, state.reduceOnly && t`Reduce only`])}
										subtitle={
											<>
												{joinRowParts([getActivityVenueLabel(state.coin, market, false), executed])}
												{" · "}
												<TimeTicker
													startTime={state.timestamp}
													durationMs={state.minutes * 60 * 1000}
													isActive={true}
												/>
												{" / "}
												{formatDuration(state.minutes)}
											</>
										}
										value={avgPrice}
										valueSub={t`Avg price`}
										onClick={() => setSelectedMarket(scope, state.coin)}
										aria-label={t`Switch to ${name} market`}
										trailing={
											<ButtonIcon
												variant="ghost"
												intent="error"
												size="sm"
												className="-mr-2"
												aria-label={t`Cancel ${name} TWAP`}
												disabled={isCancelling}
												onClick={() => {
													const assetId = getCoinAssetId(markets, state.coin);
													if (typeof assetId !== "number") return;
													cancelTwap({ a: assetId, t: twapId });
												}}
											>
												<XIcon className="size-4" />
											</ButtonIcon>
										}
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
