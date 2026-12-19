import { Dropdown } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { CheckIcon, CopyIcon, DesktopIcon, DeviceMobileIcon, PlusCircleIcon, SignOutIcon } from "@phosphor-icons/react";
import { useState } from "react";
import { useConnection, useEnsName } from "wagmi";
import type { LinkDevice } from "@/config/phone-link";
import { useCopyToClipboard } from "@/hooks/ui/use-copy-to-clipboard";
import { useDisconnectWallet } from "@/hooks/use-disconnect-wallet";
import { useIsPhoneLinked } from "@/hooks/use-is-phone-linked";
import { shortenAddress } from "@/lib/format";
import { useAgentStatus } from "@/lib/hyperliquid";
import { useDepositModalActions } from "@/stores/use-global-modal-store";
import { PhoneLinkModal } from "../components/phone-link-modal";

export function MobileAccountMenu() {
	const { address, isConnected } = useConnection();
	const disconnect = useDisconnectWallet();
	const { data: ensName } = useEnsName({ address });
	const { open: openDepositModal } = useDepositModalActions();
	const { isReady: isTradingReady } = useAgentStatus();
	const isPhoneLinked = useIsPhoneLinked();
	const [linkOpen, setLinkOpen] = useState(false);
	const [linkDevice, setLinkDevice] = useState<LinkDevice>("phone");
	const { copied, copy } = useCopyToClipboard();

	if (!isConnected || !address) return null;

	function openLink(device: LinkDevice) {
		setLinkDevice(device);
		setLinkOpen(true);
	}

	const linkItems =
		isTradingReady && !isPhoneLinked
			? [
					{
						label: t`Link phone`,
						icon: <DeviceMobileIcon className="size-3.5" />,
						onSelect: () => openLink("phone"),
					},
					{
						label: t`Link desktop app`,
						icon: <DesktopIcon className="size-3.5" />,
						onSelect: () => openLink("desktop"),
					},
				]
			: [];

	return (
		<>
			<Dropdown
				align="end"
				size="sm"
				triggerVariant="minimal"
				className="flex shrink-0 items-center"
				triggerClassName="h-7 rounded-xs bg-transparent px-2 py-0 font-mono text-xs font-medium text-fg hover:bg-fill-hover active:bg-fill-press"
				triggerAriaLabel={t`Account and wallet`}
				trigger={<span className="max-w-28 truncate">{ensName ?? shortenAddress(address)}</span>}
				groups={[
					{
						items: [
							{
								label: copied ? t`Copied!` : t`Copy Address`,
								icon: copied ? <CheckIcon className="size-3.5" /> : <CopyIcon className="size-3.5" />,
								onSelect: () => copy(address),
							},
							{
								label: t`Add funds`,
								icon: <PlusCircleIcon className="size-3.5" />,
								onSelect: () => openDepositModal("deposit"),
							},
							...linkItems,
						],
					},
					{
						items: [
							{
								label: t`Disconnect`,
								icon: <SignOutIcon className="size-3.5" />,
								danger: true,
								onSelect: () => disconnect.mutate(),
							},
						],
					},
				]}
			/>
			<PhoneLinkModal device={linkDevice} open={linkOpen} onOpenChange={setLinkOpen} />
		</>
	);
}
