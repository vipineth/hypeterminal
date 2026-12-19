import { STORAGE_KEYS } from "@/config/app";

export type Network = "mainnet" | "testnet";

function getEnvNetwork(): Network {
	return typeof import.meta !== "undefined" && import.meta.env?.VITE_HYPERLIQUID_TESTNET === "true"
		? "testnet"
		: "mainnet";
}

function readStoredNetwork(): Network {
	try {
		const stored = localStorage.getItem(STORAGE_KEYS.GLOBAL_SETTINGS);
		if (stored && JSON.parse(stored)?.state?.network === "testnet") return "testnet";
	} catch {}
	return getEnvNetwork();
}

let pageNetwork: Network | undefined;

// Switching network reloads the page, so the first client read is this page's network.
// Re-reading would let a write that lands before the reload go to the next network's keys.
export function getNetwork(): Network {
	if (typeof window === "undefined") return getEnvNetwork();
	pageNetwork ??= readStoredNetwork();
	return pageNetwork;
}

export function isTestnet(): boolean {
	return getNetwork() === "testnet";
}

export function networkStorageKey(key: string, network: Network = getNetwork()): string {
	return `${key}:${network}`;
}
