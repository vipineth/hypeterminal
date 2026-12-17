import type { HyperliquidEnv } from "@hypeterminal/hl-react";
import {
	AdaptiveModal,
	Button,
	ModalContent,
	ModalDescription,
	ModalFooter,
	ModalHeader,
	ModalTitle,
} from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { useLingui } from "@lingui/react";
import { Trans } from "@lingui/react/macro";
import { CheckIcon, CopyIcon, ShieldWarningIcon, SpinnerGapIcon, WarningCircleIcon } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import type { Address } from "viem";
import { generatePrivateKey, privateKeyToAccount } from "viem/accounts";
import { useConnection } from "wagmi";
import {
	LINK_DEVICES,
	type LinkDevice,
	linkAgentName,
	PHONE_LINK_QR_VISIBLE_MS,
	PHONE_LINK_VALIDITY_MS,
} from "@/config/phone-link";
import { useCopyToClipboard } from "@/hooks/ui/use-copy-to-clipboard";
import { useExchange, useHyperliquid } from "@/lib/hyperliquid";
import { createPhoneLinkUrl } from "@/lib/phone-link/link-payload";

interface Props {
	device: LinkDevice;
	open: boolean;
	onOpenChange: (open: boolean) => void;
}

type LinkState =
	| { status: "idle" }
	| { status: "approving" }
	| { status: "ready"; url: string; qrDataUrl: string | null; validUntil: number }
	| { status: "error"; message: string };

function formatExpiry(validUntil: number, locale: string): string {
	return new Date(validUntil).toLocaleDateString(locale, { month: "short", day: "numeric", year: "numeric" });
}

export function PhoneLinkModal({ device, open, onOpenChange }: Props) {
	const { address } = useConnection();
	const { env } = useHyperliquid();
	return (
		<AdaptiveModal open={open && !!address} onOpenChange={onOpenChange} size="sm">
			{open && address && (
				<LinkSession
					key={`${device}:${env}:${address}`}
					device={device}
					address={address}
					env={env}
					onOpenChange={onOpenChange}
				/>
			)}
		</AdaptiveModal>
	);
}

// A wallet approval can finish after closing the dialog or changing accounts.
// Keep its trading link inside the session that requested it.
function LinkSession({
	device,
	address,
	env,
	onOpenChange,
}: Omit<Props, "open"> & { address: Address; env: HyperliquidEnv }) {
	const { i18n } = useLingui();
	const approveAgent = useExchange("approveAgent");
	const [state, setState] = useState<LinkState>({ status: "idle" });
	const { copied, copy } = useCopyToClipboard();
	const variant = LINK_DEVICES[device];
	const expiryLabel = formatExpiry(
		state.status === "ready" ? state.validUntil : Date.now() + PHONE_LINK_VALIDITY_MS,
		i18n.locale,
	);
	const text = variant.copy(expiryLabel);
	const DeviceIcon = variant.icon;

	const shownQrUntil = state.status === "ready" && state.qrDataUrl ? state.validUntil : null;

	useEffect(() => {
		if (shownQrUntil === null) return;
		const timer = window.setTimeout(() => onOpenChange(false), PHONE_LINK_QR_VISIBLE_MS);
		return () => window.clearTimeout(timer);
	}, [shownQrUntil, onOpenChange]);

	async function handleCreate() {
		if (state.status === "approving") return;
		setState({ status: "approving" });
		try {
			const agentKey = generatePrivateKey();
			const validUntil = Date.now() + PHONE_LINK_VALIDITY_MS;
			await approveAgent.mutateAsync({
				agentAddress: privateKeyToAccount(agentKey).address,
				agentName: linkAgentName(device, validUntil),
			});
			const url = createPhoneLinkUrl(window.location.origin, { address, agentKey, network: env, validUntil });
			const qrDataUrl =
				variant.delivery === "qr"
					? await import("qrcode").then((QRCode) =>
							QRCode.toDataURL(url, { errorCorrectionLevel: "M", margin: 1, width: 256 }),
						)
					: null;
			setState({ status: "ready", url, qrDataUrl, validUntil });
		} catch (error) {
			setState({ status: "error", message: error instanceof Error ? error.message : text.errorFallback });
		}
	}

	return (
		<>
			<ModalHeader>
				<div className="flex items-center gap-2">
					<DeviceIcon className="size-4 text-brand" weight="duotone" aria-hidden />
					<ModalTitle>{text.title}</ModalTitle>
				</div>
				<ModalDescription>{text.description}</ModalDescription>
			</ModalHeader>

			<ModalContent className="space-y-3">
				{state.status === "ready" ? (
					<>
						{state.qrDataUrl ? (
							<div className="flex justify-center rounded-xs border border-stroke-weak bg-white p-3">
								<img src={state.qrDataUrl} alt={t`Phone link QR code`} className="size-64 max-w-full" />
							</div>
						) : (
							<Button
								type="button"
								variant="filled"
								intent="brand"
								size="sm"
								className="w-full"
								onClick={() => copy(state.url)}
								iconLeft={copied ? <CheckIcon className="size-3.5" /> : <CopyIcon className="size-3.5" />}
							>
								{copied ? <Trans>Copied</Trans> : <Trans>Copy link</Trans>}
							</Button>
						)}
						<p className="text-xs text-fg-muted">{text.instructions}</p>
					</>
				) : (
					<p className="text-xs text-fg-muted">{text.intro}</p>
				)}

				<div className="flex items-start gap-2 rounded-xs border border-stroke-warning-weak bg-warning-soft p-3 text-xs text-fg">
					<ShieldWarningIcon className="mt-0.5 size-4 shrink-0 text-warning" weight="fill" aria-hidden />
					<p>{text.warning}</p>
				</div>

				{state.status === "error" && (
					<div
						role="alert"
						className="flex items-start gap-2 rounded-xs border border-stroke-error-weak bg-error-soft p-3 text-xs text-error"
					>
						<WarningCircleIcon className="mt-0.5 size-4 shrink-0" weight="fill" aria-hidden />
						<p className="min-w-0 break-words">{state.message}</p>
					</div>
				)}
			</ModalContent>

			{state.status !== "ready" && (
				<ModalFooter className="border-t border-stroke-weak">
					<Button
						type="button"
						variant="filled"
						intent="brand"
						size="sm"
						onClick={handleCreate}
						disabled={state.status === "approving"}
						iconLeft={
							state.status === "approving" ? (
								<SpinnerGapIcon className="size-3.5 animate-spin" />
							) : (
								<DeviceIcon className="size-3.5" />
							)
						}
					>
						{state.status === "approving" ? <Trans>Approve in wallet...</Trans> : text.approveLabel}
					</Button>
				</ModalFooter>
			)}
		</>
	);
}
