import { Dropdown } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { CheckIcon, CopyIcon, DeviceMobileIcon, PlusCircleIcon, SignOutIcon } from "@phosphor-icons/react";
import { useState } from "react";
import { useConnection, useDisconnect, useEnsName } from "wagmi";
import { useCopyToClipboard } from "@/hooks/ui/use-copy-to-clipboard";
import { shortenAddress } from "@/lib/format";
import { useDepositModalActions } from "@/stores/use-global-modal-store";
import { MobileAgentSyncModal } from "../components/mobile-agent-sync-modal";

export function MobileAccountMenu() {
	const { address, isConnected } = useConnection();
	const disconnect = useDisconnect();
	const { data: ensName } = useEnsName({ address });
	const { open: openDepositModal } = useDepositModalActions();
	const [mobileSyncOpen, setMobileSyncOpen] = useState(false);
	const { copied, copy } = useCopyToClipboard();

	if (!isConnected || !address) return null;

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
							{
								label: t`Link mobile device`,
								icon: <DeviceMobileIcon className="size-3.5" />,
								onSelect: () => setMobileSyncOpen(true),
							},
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
			<MobileAgentSyncModal open={mobileSyncOpen} onOpenChange={setMobileSyncOpen} />
		</>
	);
}
