import { BadgeCount, Button, Tabs, TabsContent, TabsList, TabsTrigger } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { useState, useTransition } from "react";
import { useConnection } from "wagmi";
import { Spinner } from "@/components/ui/spinner";
import { HL_ALL_DEXS } from "@/config/app";
import type { ActivityFilter } from "@/domain/trade/activity-filter";
import { cn } from "@/lib/cn";
import { useSubscription, useUserPositions } from "@/lib/hyperliquid";
import { useGlobalSettingsActions, usePositionsActiveTab } from "@/stores/use-global-settings-store";
import { WalletModal } from "../components/wallet-modal";
import { MobileBottomNavSpacer } from "./mobile-bottom-nav";
import { MobileFundingTab } from "./mobile-funding-tab";
import { MobileHistoryTab } from "./mobile-history-tab";
import { MobileOrdersTab } from "./mobile-orders-tab";
import { MobilePositionsTab } from "./mobile-positions-tab";
import { MobileTwapTab } from "./mobile-twap-tab";

const ACTIVITY_TABS = ["positions", "orders", "twap", "history", "funding"] as const;
type ActivityTab = (typeof ACTIVITY_TABS)[number];

function toActivityTab(value: string): ActivityTab {
	return ACTIVITY_TABS.find((tab) => tab === value) ?? "positions";
}

function getTabLabel(tab: ActivityTab): string {
	switch (tab) {
		case "positions":
			return t`Positions`;
		case "orders":
			return t`Orders`;
		case "twap":
			return t`TWAP`;
		case "history":
			return t`History`;
		case "funding":
			return t`Funding`;
	}
}

interface Props {
	className?: string;
}

export function MobilePositionsView({ className }: Props) {
	const activeTab = toActivityTab(usePositionsActiveTab());
	const { setPositionsActiveTab } = useGlobalSettingsActions();
	const [isPending, startTransition] = useTransition();
	const [filter, setFilter] = useState<ActivityFilter>("all");
	const { address, isConnected } = useConnection();
	const { positions, isLoading: isLoadingPositions } = useUserPositions();

	const { data: ordersEvent, status: ordersStatus } = useSubscription(
		"openOrders",
		{ user: address ?? "0x0", dex: HL_ALL_DEXS },
		{ enabled: isConnected && !!address },
	);
	const isLoadingOrders = ordersStatus === "subscribing" || ordersStatus === "idle";

	function handleTabChange(value: string) {
		startTransition(() => setPositionsActiveTab(value));
	}

	function getTabCount(tab: ActivityTab): number | null {
		if (!isConnected) return null;
		if (tab === "positions") return positions.length;
		if (tab === "orders") return ordersEvent?.orders.filter((order) => !order.isPositionTpsl).length ?? 0;
		return null;
	}

	function isTabLoading(tab: ActivityTab): boolean {
		if (!isConnected) return false;
		if (tab === "positions") return isLoadingPositions;
		if (tab === "orders") return isLoadingOrders;
		return false;
	}

	const tabContentClass = cn("flex-1 min-h-0 flex flex-col mt-0", isPending && "opacity-70");
	const filterProps = { filter, onFilterChange: setFilter };

	return (
		<div className={cn("flex-1 min-h-0 flex flex-col bg-sunken", className)}>
			<Tabs value={activeTab} onValueChange={handleTabChange} size="xs" className="flex-1 min-h-0 flex flex-col">
				<div className="shrink-0 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
					<TabsList className="px-4 min-w-max">
						{ACTIVITY_TABS.map((tab) => {
							const count = getTabCount(tab);
							return (
								<TabsTrigger key={tab} value={tab} className="inline-flex items-center gap-1">
									<span>{getTabLabel(tab)}</span>
									{isTabLoading(tab) && <Spinner className="size-3" />}
									{!isTabLoading(tab) && count !== null && count > 0 && (
										<BadgeCount emphasis="weak" className="h-4 min-w-4 border-0 px-1 text-3xs font-semibold">
											{count}
										</BadgeCount>
									)}
								</TabsTrigger>
							);
						})}
					</TabsList>
				</div>
				<div className="flex-1 min-h-0 overflow-y-auto">
					{isConnected ? (
						<>
							<TabsContent value="positions" className={tabContentClass}>
								<MobilePositionsTab {...filterProps} />
							</TabsContent>
							<TabsContent value="orders" className={tabContentClass}>
								<MobileOrdersTab {...filterProps} />
							</TabsContent>
							<TabsContent value="twap" className={tabContentClass}>
								<MobileTwapTab {...filterProps} />
							</TabsContent>
							<TabsContent value="history" className={tabContentClass}>
								<MobileHistoryTab {...filterProps} />
							</TabsContent>
							<TabsContent value="funding" className={tabContentClass}>
								<MobileFundingTab {...filterProps} />
							</TabsContent>
						</>
					) : (
						<EmptyState />
					)}
					<MobileBottomNavSpacer />
				</div>
			</Tabs>
		</div>
	);
}

function EmptyState() {
	const [walletModalOpen, setWalletModalOpen] = useState(false);

	return (
		<>
			<div className="flex flex-col items-center gap-3 px-4 py-10 text-center">
				<p className="max-w-70 text-xs text-fg-muted text-pretty">
					{t`Connect a wallet to see your positions, orders and history.`}
				</p>
				<Button variant="filled" intent="brand" size="sm" onClick={() => setWalletModalOpen(true)}>
					{t`Connect wallet`}
				</Button>
			</div>
			<WalletModal open={walletModalOpen} onOpenChange={setWalletModalOpen} />
		</>
	);
}
