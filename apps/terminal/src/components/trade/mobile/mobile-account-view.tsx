import { t } from "@lingui/core/macro";
import { useConnection } from "wagmi";
import type { Venue } from "@/domain/trade/dex-transfer";
import { useAccountState } from "@/hooks/trade/use-account-balances";
import { MobileBottomNavSpacer } from "./mobile-bottom-nav";
import { MobileHomeConnected } from "./mobile-home-connected";
import { MobileHomeSignedOut } from "./mobile-home-signed-out";

interface Props {
	onOpenVenue: (venue: Venue) => void;
}

export function MobileAccountView({ onOpenVenue }: Props) {
	const { isConnected } = useConnection();
	const account = useAccountState();

	if (!isConnected) return <MobileHomeSignedOut />;

	return (
		<div className="flex h-full min-h-0 flex-col bg-sunken">
			<div className="min-h-0 flex-1 overflow-y-auto pb-4">
				{account.status === "error" && (
					<p className="px-4 pt-4 text-xs text-error">{t`Failed to load your account.`}</p>
				)}
				{account.status !== "error" && (
					<MobileHomeConnected account={account.status === "ready" ? account : null} onOpenVenue={onOpenVenue} />
				)}
			</div>
			<MobileBottomNavSpacer />
		</div>
	);
}
