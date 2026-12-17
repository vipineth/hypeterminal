import { t } from "@lingui/core/macro";
import { DesktopIcon, DeviceMobileIcon, type Icon } from "@phosphor-icons/react";

export const PHONE_LINK_ROUTE = "/link";

export const PHONE_LINK_VALIDITY_MS = 30 * 24 * 60 * 60 * 1000;

export const PHONE_LINK_QR_VISIBLE_MS = 60 * 1000;

export type LinkDevice = "phone" | "desktop";

interface LinkDeviceCopy {
	title: string;
	description: string;
	intro: string;
	instructions: string;
	warning: string;
	approveLabel: string;
	errorFallback: string;
}

interface LinkDeviceVariant {
	// Each device gets its own fixed name, so relinking a device replaces only that device's agent:
	// Hyperliquid deregisters a named agent when approveAgent is sent again with the same name.
	// Must stay at most 16 chars and must not be "Mobile QR", which Hyperliquid's own app uses.
	agentName: string;
	icon: Icon;
	delivery: "qr" | "copy";
	copy: (expiryLabel: string) => LinkDeviceCopy;
}

export const LINK_DEVICES: Record<LinkDevice, LinkDeviceVariant> = {
	phone: {
		agentName: "HT Mobile",
		icon: DeviceMobileIcon,
		delivery: "qr",
		copy: (expiryLabel) => {
			const qrSeconds = PHONE_LINK_QR_VISIBLE_MS / 1000;
			return {
				title: t`Link phone`,
				description: t`Trade this account from your phone without connecting your wallet there.`,
				intro: t`Your wallet signs once to approve a trading key for your phone, then this window shows a QR.`,
				instructions: t`Scan it with your phone camera, or in HypeTerminal on your phone under Connect Wallet, Link desktop wallet. This QR closes after ${qrSeconds} seconds.`,
				warning: t`Anyone who scans this QR can trade this account until ${expiryLabel}. It cannot withdraw or send funds. Do not share it or take a screenshot. Linking another phone replaces this one.`,
				approveLabel: t`Approve and show QR`,
				errorFallback: t`Could not link your phone.`,
			};
		},
	},
	desktop: {
		agentName: "HT Desktop",
		icon: DesktopIcon,
		delivery: "copy",
		copy: (expiryLabel) => ({
			title: t`Link desktop app`,
			description: t`Trade this account from HypeTerminal desktop without connecting your wallet there.`,
			intro: t`Your wallet signs once to approve a trading key for the desktop app, then you can copy its link.`,
			instructions: t`In HypeTerminal desktop, choose Connect Wallet, then Web link, and paste the link.`,
			warning: t`Anyone with this link can trade this account until ${expiryLabel}. It cannot withdraw or send funds. Do not share it. Linking another desktop app replaces this one.`,
			approveLabel: t`Approve and create link`,
			errorFallback: t`Could not link the desktop app.`,
		}),
	},
};

export function linkAgentName(device: LinkDevice, validUntil: number): string {
	return `${LINK_DEVICES[device].agentName} valid_until ${validUntil}`;
}
