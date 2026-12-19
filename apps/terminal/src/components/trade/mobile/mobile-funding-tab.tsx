import { t } from "@lingui/core/macro";
import { Skeleton } from "boneyard-js/react";
import { useConnection } from "wagmi";
import { MAX_HISTORY_ROWS } from "@/config/trade";
import { type ActivityFilter, matchesActivityFilter } from "@/domain/trade/activity-filter";
import { getAbsSize, getPositionSide, getValueTone } from "@/domain/trade/position-view";
import { cn } from "@/lib/cn";
import { formatDateTimeShort, formatNumber, formatPercent, formatUSD } from "@/lib/format";
import { useMarkets, useSubscription } from "@/lib/hyperliquid";
import { formatSmallUsd, getActivityRowName, getActivityVenueLabel, joinRowParts } from "@/lib/trade/activity-rows";
import { toNumberOrZero } from "@/lib/trade/numbers";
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

export function MobileFundingTab({ filter = "all", onFilterChange, className }: Props) {
	const { address, isConnected } = useConnection();
	const { scope } = useExchangeScope();
	const { setSelectedMarket } = useMarketActions();
	const {
		data: fundingEvent,
		status,
		error,
	} = useSubscription("userFundings", { user: address ?? "0x0" }, { enabled: isConnected && !!address });
	const markets = useMarkets();

	const updates =
		fundingEvent?.fundings
			?.slice()
			.sort((a, b) => b.time - a.time)
			.slice(0, MAX_HISTORY_ROWS)
			.filter((update) => matchesActivityFilter(markets.getMarket(update.coin), filter)) ?? [];
	const totalFunding = updates.reduce((acc, f) => acc + toNumberOrZero(f.usdc), 0);
	const total = formatUSD(totalFunding, { signDisplay: "exceptZero", compact: false });
	const count = updates.length;

	if (!isConnected) {
		return (
			<p className="px-4 py-10 text-center text-xs text-fg-muted">{t`Connect your wallet to view funding payments.`}</p>
		);
	}

	if (status === "error") {
		return (
			<div className="flex flex-col items-center gap-1 px-4 py-10 text-center text-xs">
				<span className="text-error">{t`Failed to load funding history.`}</span>
				{error instanceof Error && <span className="text-fg-muted">{error.message}</span>}
			</div>
		);
	}

	const isLoading = status === "subscribing" || status === "idle";

	return (
		<Skeleton name="funding-tab" loading={isLoading}>
			<div className={cn("flex-1 min-h-0 flex flex-col", className)}>
				{count > 0 && (
					<p className="px-4 pt-2.5 text-2xs text-fg-muted tabular-nums">{t`${count} payments · ${total} net`}</p>
				)}
				{onFilterChange && <ActivityFilterBar value={filter} onChange={onFilterChange} />}
				<div className="flex-1 min-h-0 overflow-y-auto pb-4">
					{count === 0 ? (
						!isLoading && (
							<ActivityEmptyState
								message={t`No funding payments found.`}
								filteredMessage={(venue) => t`No funding payments on ${venue}`}
								filter={filter}
								onFilterChange={onFilterChange}
							/>
						)
					) : (
						<ListGroup>
							{updates.map((update) => {
								const market = markets.getMarket(update.coin);
								const name = getActivityRowName(update.coin, market);
								const positionSize = formatNumber(getAbsSize(update.szi), market?.szDecimals);

								return (
									<ListRow
										key={`${update.coin}-${update.time}-${update.usdc}`}
										leading={<CoinAvatar coin={update.coin} side={getPositionSide(update.szi)} />}
										title={name}
										subtitle={joinRowParts([
											getActivityVenueLabel(update.coin, market, true),
											positionSize,
											formatDateTimeShort(update.time),
										])}
										value={formatSmallUsd(update.usdc, true)}
										valueTone={getValueTone(update.usdc, 4)}
										valueSub={formatPercent(update.fundingRate, {
											minimumFractionDigits: 4,
											maximumFractionDigits: 4,
										})}
										onClick={() => setSelectedMarket(scope, update.coin)}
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
