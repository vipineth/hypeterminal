import { Button, ButtonIcon } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { CaretLeftIcon } from "@phosphor-icons/react";
import { useState } from "react";
import { useConnection } from "wagmi";
import { InfoRow } from "@/components/ui/info-row";
import { HL_ALL_DEXS } from "@/config/app";
import { APP_HEADER_HEIGHT_CLASS } from "@/config/layout";
import type { TransferRoute, Venue } from "@/domain/trade/dex-transfer";
import { getVenueSummary, getVenueTransferRoutes, isCoinInVenue, type VenueSummary } from "@/domain/trade/home-account";
import { getValueTone } from "@/domain/trade/position-view";
import { useAccountState } from "@/hooks/trade/use-account-balances";
import { useCancelOrders } from "@/hooks/trade/use-cancel-orders";
import { cn } from "@/lib/cn";
import { formatPercent, formatUSD } from "@/lib/format";
import { useMarkets, useSubscription, useUserPositions } from "@/lib/hyperliquid";
import { toSafeBig } from "@/lib/trade/numbers";
import { TransferModal } from "../positions/transfer-modal";
import { ListGroup } from "./list/list-group";
import { MobileBottomNavSpacer } from "./mobile-bottom-nav";
import { MobileSpotAssets } from "./mobile-spot-assets";
import { getVenueName } from "./mobile-venue-avatar";
import { OpenOrderRow } from "./open-order-row";
import { PositionList } from "./position-list";

const PNL_TONE_CLASSES = { up: "text-market-up", down: "text-market-down", neutral: "text-fg" } as const;

function getVenueCaption(venue: Venue, summary: VenueSummary | null): string {
	if (venue.kind === "spot") return t`Spot balances`;
	const collateral = summary?.kind === "perp" ? (summary.collateral?.displayName ?? "") : "";
	if (venue.dex === "") return t`Main perps · ${collateral} collateral`;
	return t`HIP-3 · ${collateral} collateral`;
}

interface Props {
	venue: Venue;
	onBack: () => void;
}

export function MobileVenueView({ venue, onBack }: Props) {
	const { address, isConnected } = useConnection();
	const account = useAccountState();
	const markets = useMarkets();
	const { positions } = useUserPositions();
	const [transfer, setTransfer] = useState<{ open: boolean; route?: TransferRoute }>({ open: false });
	const { cancel, cancellingOids, error: cancelError } = useCancelOrders();

	const summary = account.status === "ready" ? getVenueSummary(account, markets.dexes, venue) : null;
	const routes = summary ? getVenueTransferRoutes(summary) : null;

	const venuePositions =
		venue.kind === "perp"
			? positions.filter((position) => position.dex === venue.dex && !toSafeBig(position.szi).eq(0))
			: [];

	const { data: openOrdersEvent } = useSubscription(
		"openOrders",
		{ user: address ?? "0x0", dex: HL_ALL_DEXS },
		{ enabled: isConnected && !!address },
	);
	const venueOrders = (openOrdersEvent?.orders ?? []).filter((order) =>
		isCoinInVenue(order.coin, markets.getMarket(order.coin), venue),
	);

	return (
		<div className="flex h-full min-h-0 flex-col bg-sunken animate-view-push-in">
			<header className="shrink-0 border-b border-stroke-weak/60 bg-surface pt-[env(safe-area-inset-top)]">
				<div className={cn(APP_HEADER_HEIGHT_CLASS, "flex items-center gap-1 px-2")}>
					<ButtonIcon
						variant="ghost"
						intent="neutral"
						size="md"
						className="touch-target"
						aria-label={t`Back`}
						onClick={onBack}
					>
						<CaretLeftIcon className="size-4" />
					</ButtonIcon>
					<div className="flex min-w-0 flex-col">
						<span className="truncate text-sm font-semibold text-fg">{getVenueName(venue)}</span>
						<span className="truncate text-2xs text-fg-muted">{getVenueCaption(venue, summary)}</span>
					</div>
				</div>
			</header>

			<div className="min-h-0 flex-1 overflow-y-auto pb-4">
				<ListGroup label={t`Balance`} labelClassName="pt-2">
					<div className="divide-y divide-stroke-weak text-xs">
						<InfoRow
							className="px-4 py-2.5"
							label={t`Balance`}
							value={formatUSD(summary?.balance, { compact: false })}
							valueClassName="font-semibold"
						/>
						{summary?.kind === "perp" && (
							<>
								<InfoRow
									className="px-4 py-2.5"
									label={t`Unrealized PnL`}
									value={formatUSD(summary.unrealizedPnl, { signDisplay: "exceptZero" })}
									valueClassName={PNL_TONE_CLASSES[getValueTone(summary.unrealizedPnl) ?? "neutral"]}
								/>
								<InfoRow
									className="px-4 py-2.5"
									label={t`Margin used`}
									value={
										summary.marginUsage
											? `${formatUSD(summary.marginUsed)} · ${formatPercent(summary.marginUsage.ratio, { decimals: 0, signDisplay: "never" })}`
											: formatUSD(summary.marginUsed)
									}
								/>
								<InfoRow
									className="px-4 py-2.5"
									label={t`Withdrawable`}
									value={formatUSD(summary.withdrawable, { compact: false })}
								/>
							</>
						)}
					</div>
				</ListGroup>

				{routes && (
					<div className="mt-3 flex gap-2 px-4">
						<Button
							variant="filled"
							intent="brand"
							size="sm"
							className="flex-1"
							onClick={() => setTransfer({ open: true, route: routes.in })}
						>
							{t`Transfer in`}
						</Button>
						<Button
							variant="outline"
							intent="neutral"
							size="sm"
							className="flex-1"
							onClick={() => setTransfer({ open: true, route: routes.out })}
						>
							{t`Transfer out`}
						</Button>
					</div>
				)}

				{venue.kind === "spot" && <MobileSpotAssets />}

				{venuePositions.length > 0 && (
					<PositionList positions={venuePositions} label={t`Positions · ${venuePositions.length}`} />
				)}

				{venueOrders.length > 0 && (
					<ListGroup label={t`Orders · ${venueOrders.length}`}>
						{venueOrders.map((order) => (
							<OpenOrderRow
								key={order.oid}
								order={order}
								isCancelling={cancellingOids.has(order.oid)}
								onCancel={() => cancel(order)}
							/>
						))}
					</ListGroup>
				)}
				{cancelError && <p className="px-8 pt-2 text-2xs text-error">{cancelError.message}</p>}
			</div>
			<MobileBottomNavSpacer />

			<TransferModal
				open={transfer.open}
				onOpenChange={(open) => setTransfer((prev) => ({ ...prev, open }))}
				initialRoute={transfer.route}
			/>
		</div>
	);
}
