import { Button } from "@hypeterminal/ui";
import { plural, t } from "@lingui/core/macro";
import { TrendUpIcon } from "@phosphor-icons/react";
import { Skeleton } from "boneyard-js/react";
import { useConnection } from "wagmi";
import { type ActivityFilter, matchesActivityFilter } from "@/domain/trade/activity-filter";
import { getValueTone, sumUnrealizedPnl } from "@/domain/trade/position-view";
import { cn } from "@/lib/cn";
import { formatUSD } from "@/lib/format";
import { useMarkets, useUserPositions } from "@/lib/hyperliquid";
import { useGlobalSettingsActions } from "@/stores/use-global-settings-store";
import { ActivityEmptyState } from "./list/activity-empty-state";
import { ActivityFilterBar } from "./list/activity-filter-bar";
import { PositionList } from "./position-list";

type Props = { coin: string } | { filter: ActivityFilter; onFilterChange: (next: ActivityFilter) => void };

const TONE_CLASSES = { up: "text-market-up", down: "text-market-down" } as const;

export function MobilePositionsTab(props: Props) {
	const coin = "coin" in props ? props.coin : undefined;
	const filter = "filter" in props ? props.filter : "all";
	const onFilterChange = "filter" in props ? props.onFilterChange : undefined;
	const { isConnected } = useConnection();
	const { setMobileActiveTab } = useGlobalSettingsActions();
	const { positions: allPositions, isLoading, hasError } = useUserPositions();
	const markets = useMarkets();

	const scopedPositions = coin ? allPositions.filter((p) => p.coin === coin) : allPositions;
	const positions = scopedPositions.filter((p) => matchesActivityFilter(markets.getMarket(p.coin), filter));

	if (coin && (!isConnected || hasError || scopedPositions.length === 0)) return null;

	if (!isConnected) {
		return (
			<div className="flex-1 flex items-center justify-center p-6 text-sm text-fg-muted">
				{t`Connect your wallet to view positions.`}
			</div>
		);
	}

	if (hasError) {
		return (
			<div className="flex-1 flex items-center justify-center p-6 text-sm text-error">{t`Failed to load positions.`}</div>
		);
	}

	const totalPnl = sumUnrealizedPnl(positions);
	const totalTone = getValueTone(totalPnl);
	const positionCount = plural(positions.length, { one: "# position", other: "# positions" });

	return (
		<Skeleton name="positions-tab" loading={isLoading}>
			<div className="flex flex-col">
				{onFilterChange && (
					<>
						{positions.length > 0 && (
							<div className="px-4 pt-2.5 text-2xs tabular-nums text-fg-muted">
								{t`Unrealized PnL`}{" "}
								<span className={cn("font-semibold", totalTone && TONE_CLASSES[totalTone])}>
									{formatUSD(totalPnl, { signDisplay: "exceptZero" })}
								</span>
								{" · "}
								{positionCount}
							</div>
						)}
						<ActivityFilterBar value={filter} onChange={onFilterChange} />
					</>
				)}
				{positions.length === 0 ? (
					!isLoading && (
						<ActivityEmptyState
							message={t`No active positions.`}
							filteredMessage={(venue) => t`No positions on ${venue}`}
							filter={filter}
							onFilterChange={onFilterChange}
						>
							<Button
								variant="outline"
								intent="neutral"
								size="sm"
								iconLeft={<TrendUpIcon className="size-4" />}
								onClick={() => setMobileActiveTab("markets")}
							>
								{t`Browse Markets`}
							</Button>
						</ActivityEmptyState>
					)
				) : (
					<PositionList positions={positions} className={cn(coin && "-mx-4")} />
				)}
			</div>
		</Skeleton>
	);
}
