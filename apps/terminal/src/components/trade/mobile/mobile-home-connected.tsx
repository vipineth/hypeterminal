import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { ArrowsLeftRightIcon, CaretRightIcon } from "@phosphor-icons/react";
import { useState } from "react";
import type { ReadyAccount } from "@/domain/trade/account-mode";
import type { Venue } from "@/domain/trade/dex-transfer";
import {
	getAccountMarginUsage,
	getTotalEquity,
	getVenueSummaries,
	type MarginHealth,
	type VenueSummary,
} from "@/domain/trade/home-account";
import { getValueTone } from "@/domain/trade/position-view";
import { useIsPhoneLinked } from "@/hooks/use-is-phone-linked";
import { cn } from "@/lib/cn";
import { formatPercent, formatUSD } from "@/lib/format";
import { useMarkets, useUserPositions } from "@/lib/hyperliquid";
import { joinRowParts } from "@/lib/trade/activity-rows";
import { toSafeBig } from "@/lib/trade/numbers";
import { useDepositModalActions } from "@/stores/use-global-modal-store";
import { useGlobalSettingsActions } from "@/stores/use-global-settings-store";
import { MainWalletOnlyNotice } from "../components/main-wallet-only-notice";
import { TransferModal } from "../positions/transfer-modal";
import { ListGroup } from "./list/list-group";
import { ListRow } from "./list/list-row";
import { getVenueName, MobileVenueAvatar } from "./mobile-venue-avatar";
import { PositionList } from "./position-list";

const HOME_POSITIONS_LIMIT = 3;

const HEALTH_CLASSES: Record<MarginHealth, { text: string; bar: string }> = {
	healthy: { text: "text-market-up", bar: "bg-market-up" },
	caution: { text: "text-warning", bar: "bg-warning" },
	atRisk: { text: "text-error", bar: "bg-error" },
};

function getHealthLabel(health: MarginHealth): string {
	if (health === "atRisk") return t`At risk`;
	if (health === "caution") return t`Caution`;
	return t`Healthy`;
}

function getPositionCountLabel(count: number): string {
	if (count === 0) return t`No positions`;
	if (count === 1) return t`1 position`;
	return t`${count} positions`;
}

function getOutcomeCountLabel(count: number): string | null {
	if (count === 0) return null;
	if (count === 1) return t`1 outcome`;
	return t`${count} outcomes`;
}

function getVenueSubtitle(summary: VenueSummary): string {
	if (summary.kind === "spot")
		return joinRowParts([summary.coins.join(", "), getOutcomeCountLabel(summary.outcomeCount)]);
	const collateral = summary.collateral?.displayName;
	const positions = getPositionCountLabel(summary.positionCount);
	return collateral ? `${collateral} · ${positions}` : positions;
}

interface Props {
	account: ReadyAccount | null;
	onOpenVenue: (venue: Venue) => void;
}

export function MobileHomeConnected({ account, onOpenVenue }: Props) {
	const { dexes } = useMarkets();
	const { positions } = useUserPositions();
	const { open: openDepositModal } = useDepositModalActions();
	const { setMobileActiveTab } = useGlobalSettingsActions();
	const isPhoneLinked = useIsPhoneLinked();
	const [transferOpen, setTransferOpen] = useState(false);

	const openPositions = positions.filter((position) => !toSafeBig(position.szi).eq(0));

	const equity = account ? getTotalEquity(account) : null;
	const marginUsage = account ? getAccountMarginUsage(account) : null;
	const venues = account ? getVenueSummaries(account, dexes) : [];
	const marginPercent = formatPercent(marginUsage?.ratio, { decimals: 0, signDisplay: "never" });

	return (
		<>
			<div className="flex flex-col px-4 pt-3">
				<span className="text-2xs text-fg-muted">{t`Total equity`}</span>
				<span className="text-lg font-semibold tabular-nums text-fg">{formatUSD(equity, { compact: false })}</span>
			</div>

			{marginUsage && (
				<button
					type="button"
					onClick={() => onOpenVenue({ kind: "perp", dex: "" })}
					className="mt-3 flex min-h-6 w-full cursor-pointer items-center gap-2 px-4 text-left active:bg-fill-press"
				>
					<span className="h-1 w-10 shrink-0 overflow-hidden rounded-full bg-fill-weak">
						<span
							className={cn("block h-full rounded-full", HEALTH_CLASSES[marginUsage.health].bar)}
							style={{ width: `${Math.min(100, toSafeBig(marginUsage.ratio).times(100).toNumber())}%` }}
						/>
					</span>
					<span className="flex-1 text-2xs tabular-nums text-fg-muted">
						{t`Margin ${marginPercent} used`} ·{" "}
						<span className={cn("font-medium", HEALTH_CLASSES[marginUsage.health].text)}>
							{getHealthLabel(marginUsage.health)}
						</span>
					</span>
					<CaretRightIcon className="size-3.5 text-icon" />
				</button>
			)}

			<div className="mt-3 flex gap-2 px-4">
				<Button
					variant="filled"
					intent="brand"
					size="sm"
					className="flex-1"
					onClick={() => openDepositModal("deposit")}
					disabled={isPhoneLinked}
				>
					{t`Deposit`}
				</Button>
				<Button
					variant="outline"
					intent="neutral"
					size="sm"
					className="flex-1"
					onClick={() => openDepositModal("withdraw")}
					disabled={isPhoneLinked}
				>
					{t`Withdraw`}
				</Button>
				<Button
					variant="outline"
					intent="neutral"
					size="sm"
					className="flex-1"
					iconLeft={<ArrowsLeftRightIcon className="size-3.5" />}
					onClick={() => setTransferOpen(true)}
				>
					{t`Transfer`}
				</Button>
			</div>

			{isPhoneLinked && <MainWalletOnlyNotice className="mt-2 justify-center px-4" />}

			{openPositions.length > 0 && (
				<PositionList
					positions={openPositions.slice(0, HOME_POSITIONS_LIMIT)}
					label={t`Positions · ${openPositions.length}`}
					labelTrailing={
						<button
							type="button"
							onClick={() => setMobileActiveTab("activity")}
							className="cursor-pointer font-medium text-brand"
						>
							{t`See all`}
						</button>
					}
				/>
			)}

			{venues.length > 0 && (
				<ListGroup label={t`Balances`} labelTrailing={venues.length === 1 ? t`1 venue` : t`${venues.length} venues`}>
					{venues.map((summary) => (
						<ListRow
							key={summary.kind === "spot" ? "spot" : summary.venue.dex}
							leading={<MobileVenueAvatar venue={summary.venue} />}
							title={getVenueName(summary.venue)}
							subtitle={getVenueSubtitle(summary)}
							value={formatUSD(summary.balance, { compact: false })}
							valueSub={
								summary.kind === "perp" && !toSafeBig(summary.unrealizedPnl).eq(0)
									? formatUSD(summary.unrealizedPnl, { signDisplay: "exceptZero" })
									: undefined
							}
							valueSubTone={summary.kind === "perp" ? getValueTone(summary.unrealizedPnl) : undefined}
							accessory={<CaretRightIcon aria-hidden className="size-3.5 text-icon" />}
							onClick={() => onOpenVenue(summary.venue)}
						/>
					))}
				</ListGroup>
			)}

			<TransferModal open={transferOpen} onOpenChange={setTransferOpen} />
		</>
	);
}
