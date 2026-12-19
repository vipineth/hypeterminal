import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { CaretUpDownIcon } from "@phosphor-icons/react";
import Big from "big.js";
import { Skeleton } from "boneyard-js/react";
import { type ReactNode, useState } from "react";
import { useConnection } from "wagmi";
import { MAX_HISTORY_ROWS } from "@/config/trade";
import { getCoinDecimals } from "@/domain/market/model";
import { parseOutcomeCoin } from "@/domain/market/outcome-coin";
import { type ActivityFilter, matchesActivityFilter } from "@/domain/trade/activity-filter";
import { groupFillsByDay, isRealizingFill } from "@/domain/trade/fill-days";
import { getValueTone } from "@/domain/trade/position-view";
import { cn } from "@/lib/cn";
import { formatTime, formatUSD } from "@/lib/format";
import { useMarkets, useSubscription } from "@/lib/hyperliquid";
import {
	formatFee,
	formatSizeAtPrice,
	getActivityRowName,
	getActivityVenueLabel,
	getDayLabel,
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
import { MobileOrdersHistoryTab } from "./mobile-orders-history-tab";

type HistoryView = "fills" | "orders";

const TONE_CLASSES = { up: "text-market-up", down: "text-market-down" };

interface Props {
	filter?: ActivityFilter;
	onFilterChange?: (next: ActivityFilter) => void;
	className?: string;
}

export function MobileHistoryTab({ filter = "all", onFilterChange, className }: Props) {
	const [view, setView] = useState<HistoryView>("fills");

	const viewToggle = (
		<Button
			variant="ghost"
			intent="neutral"
			size="xs"
			className="-mr-2"
			iconRight={<CaretUpDownIcon className="size-3 text-fg-muted" />}
			onClick={() => setView(view === "fills" ? "orders" : "fills")}
		>
			<span className="text-fg-muted">{view === "fills" ? t`Fills` : t`Order history`}</span>
		</Button>
	);

	if (view === "orders") {
		return (
			<MobileOrdersHistoryTab
				filter={filter}
				onFilterChange={onFilterChange}
				filterTrailing={viewToggle}
				className={className}
			/>
		);
	}

	return <FillsHistory filter={filter} onFilterChange={onFilterChange} trailing={viewToggle} className={className} />;
}

interface FillsHistoryProps {
	filter: ActivityFilter;
	onFilterChange?: (next: ActivityFilter) => void;
	trailing: ReactNode;
	className?: string;
}

function FillsHistory({ filter, onFilterChange, trailing, className }: FillsHistoryProps) {
	const { address, isConnected } = useConnection();
	const { scope } = useExchangeScope();
	const { setSelectedMarket } = useMarketActions();
	const markets = useMarkets();
	const {
		data: fillsEvent,
		status,
		error,
	} = useSubscription(
		"userFills",
		{ user: address ?? "0x0", aggregateByTime: true },
		{ enabled: isConnected && !!address },
	);

	const fills =
		fillsEvent?.fills
			?.slice()
			.sort((a, b) => b.time - a.time)
			.slice(0, MAX_HISTORY_ROWS)
			.filter((fill) => matchesActivityFilter(markets.getMarket(fill.coin), filter)) ?? [];
	const days = groupFillsByDay(fills, (fill) => isRealizingFill(fill, markets.getMarket(fill.coin)?.kind));

	if (!isConnected) {
		return (
			<p className="px-4 py-10 text-center text-xs text-fg-muted">{t`Connect your wallet to view trade history.`}</p>
		);
	}

	if (status === "error") {
		return (
			<div className={cn("flex-1 min-h-0 flex flex-col", className)}>
				{onFilterChange && <ActivityFilterBar value={filter} onChange={onFilterChange} trailing={trailing} />}
				<div className="flex flex-col items-center gap-1 px-4 py-10 text-center text-xs">
					<span className="text-error">{t`Failed to load trade history.`}</span>
					{error instanceof Error && <span className="text-fg-muted">{error.message}</span>}
				</div>
			</div>
		);
	}

	const isLoading = status === "subscribing" || status === "idle";

	return (
		<Skeleton name="history-tab" loading={isLoading}>
			<div className={cn("flex-1 min-h-0 flex flex-col", className)}>
				{onFilterChange && <ActivityFilterBar value={filter} onChange={onFilterChange} trailing={trailing} />}
				<div className="flex-1 min-h-0 overflow-y-auto pb-4">
					{!isLoading && days.length === 0 && (
						<ActivityEmptyState
							message={t`No fills found.`}
							filteredMessage={(venue) => t`No fills on ${venue}`}
							filter={filter}
							onFilterChange={onFilterChange}
						/>
					)}
					{days.map((day) => {
						const realizedTone = getValueTone(day.realizedPnl);
						const realized = formatUSD(day.realizedPnl, { signDisplay: "exceptZero", compact: false });

						return (
							<ListGroup
								key={day.key}
								label={getDayLabel(day.daysAgo, day.time)}
								labelTrailing={
									realizedTone && (
										<span className={cn("tabular-nums", TONE_CLASSES[realizedTone])}>{t`${realized} realized`}</span>
									)
								}
							>
								{day.fills.map((fill) => {
									const market = markets.getMarket(fill.coin);
									const name = getActivityRowName(fill.coin, market);
									const showsPnl = isRealizingFill(fill, market?.kind);
									const notional = Big(fill.px).times(fill.sz).toString();
									const fee = formatFee(fill.fee, fill.feeToken);
									const sizeAndPrice = formatSizeAtPrice(fill.sz, fill.px, getCoinDecimals(markets, fill.coin));

									return (
										<ListRow
											key={`${fill.hash}-${fill.tid}`}
											leading={<CoinAvatar coin={fill.coin} side={getOrderPositionSide(fill.side)} />}
											title={name}
											titleMeta={fill.liquidation ? t`Liquidated` : fill.dir}
											subtitle={joinRowParts([
												getActivityVenueLabel(fill.coin, market, true),
												sizeAndPrice,
												formatTime(fill.time, { hour: "2-digit", minute: "2-digit", hour12: false }),
											])}
											value={
												showsPnl
													? formatUSD(fill.closedPnl, { signDisplay: "exceptZero", compact: false })
													: formatUSD(notional, { compact: false })
											}
											valueTone={showsPnl ? getValueTone(fill.closedPnl) : undefined}
											valueSub={t`Fee ${fee}`}
											onClick={parseOutcomeCoin(fill.coin) ? undefined : () => setSelectedMarket(scope, fill.coin)}
											aria-label={t`Switch to ${name} market`}
										/>
									);
								})}
							</ListGroup>
						);
					})}
				</div>
			</div>
		</Skeleton>
	);
}
