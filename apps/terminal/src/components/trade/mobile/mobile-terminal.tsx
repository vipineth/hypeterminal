import { useState } from "react";
import { useConnection } from "wagmi";
import { HL_ALL_DEXS } from "@/config/app";
import type { MobileTab } from "@/config/nav";
import type { Venue } from "@/domain/trade/dex-transfer";
import { cn } from "@/lib/cn";
import { useSubscription, useUserPositions } from "@/lib/hyperliquid";
import { toNumber } from "@/lib/trade/numbers";
import { useGlobalSettingsActions, useMobileActiveTab, useMobileMarketOpen } from "@/stores/use-global-settings-store";
import { OrderToast } from "../tradebox/order-toast";
import { MobileAccountView } from "./mobile-account-view";
import { MobileBottomNav } from "./mobile-bottom-nav";
import { MobileHeader } from "./mobile-header";
import { MobileMarketPage } from "./mobile-market-page";
import { MobileMarketsView } from "./mobile-markets-view";
import { MobilePositionsView } from "./mobile-positions-view";
import { MobileVenueView } from "./mobile-venue-view";
import { OfflineBanner } from "./offline-banner";

interface Props {
	className?: string;
}

export function MobileTerminal({ className }: Props) {
	const activeTab = useMobileActiveTab();
	const marketOpen = useMobileMarketOpen();
	const { setMobileActiveTab } = useGlobalSettingsActions();
	const { address, isConnected } = useConnection();
	const { positions } = useUserPositions();
	const [homeVenue, setHomeVenue] = useState<Venue | null>(null);
	const venueOpen = activeTab === "home" && isConnected && homeVenue !== null;

	function handleTabChange(tab: MobileTab) {
		setHomeVenue(null);
		setMobileActiveTab(tab);
	}

	const { data: ordersEvent } = useSubscription(
		"openOrders",
		{ user: address ?? "0x0", dex: HL_ALL_DEXS },
		{ enabled: isConnected && !!address },
	);

	const positionsCount = isConnected
		? positions.reduce((count, entry) => (toNumber(entry.szi) ? count + 1 : count), 0)
		: 0;

	const ordersCount = isConnected ? (ordersEvent?.orders?.length ?? 0) : 0;

	return (
		<div className={cn("h-dvh w-full flex flex-col bg-background text-fg font-sans", "overflow-hidden", className)}>
			{!marketOpen && !venueOpen && <MobileHeader />}
			<OfflineBanner />
			<main className="flex-1 min-h-0 flex flex-col overflow-hidden">
				{marketOpen ? (
					<MobileMarketPage />
				) : (
					<>
						{venueOpen && <MobileVenueView venue={homeVenue} onBack={() => setHomeVenue(null)} />}
						{activeTab === "home" && !venueOpen && <MobileAccountView onOpenVenue={setHomeVenue} />}
						{activeTab === "markets" && <MobileMarketsView />}
						{activeTab === "activity" && <MobilePositionsView />}
					</>
				)}
			</main>
			<MobileBottomNav
				activeTab={activeTab}
				onTabChange={handleTabChange}
				badges={{ activity: positionsCount + ordersCount }}
			/>
			<OrderToast />
		</div>
	);
}
