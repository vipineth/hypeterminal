import { HyperliquidProvider, PERSISTED_QUERY_PREFIX } from "@hypeterminal/hl-react";
import { useHyperliquidStoreApi } from "@hypeterminal/hl-react/provider";
import { i18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { createSyncStoragePersister } from "@tanstack/query-sync-storage-persister";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { PersistQueryClientProvider } from "@tanstack/react-query-persist-client";
import { useEffect } from "react";
import { useConnection, WagmiContext } from "wagmi";
import { APP_NAME, RQ_CACHE_BUSTER, STORAGE_KEYS } from "@/config/app";
import { DEFAULT_BUILDER_CONFIG } from "@/config/hyperliquid";
import { RQ_CACHE_MAX_AGE_MS } from "@/config/time";
import { config } from "@/config/wagmi";
import { MarketsProvider } from "@/lib/hyperliquid/markets";
import { getNetwork, networkStorageKey } from "@/lib/network";
import { hydrateAndReconnectRecent } from "@/lib/wallet-reconnect";
import { OutcomesGateProvider } from "@/providers/outcomes-gate";
import { PhoneLinkGuard } from "@/providers/phone-link-guard";
import { trackCollateralReceipts } from "@/stores/use-collateral-generation-store";
import "@/lib/i18n";

const network = getNetwork();
const env = network === "testnet" ? "Testnet" : "Mainnet";

const isServer = typeof document === "undefined";

if (!isServer) {
	try {
		for (const key of [
			STORAGE_KEYS.LEGACY_METADATA,
			STORAGE_KEYS.RQ_CACHE,
			STORAGE_KEYS.MARKETS_STATS,
			STORAGE_KEYS.LAST_MARK,
		]) {
			localStorage.removeItem(key);
		}
	} catch {}
}

const persister = isServer
	? null
	: createSyncStoragePersister({
			storage: window.localStorage,
			key: networkStorageKey(STORAGE_KEYS.RQ_CACHE, network),
			throttleTime: 1000,
		});

export function getRootProviderContext() {
	const queryClient = new QueryClient();
	return { queryClient };
}

function CollateralReceipts() {
	const store = useHyperliquidStoreApi();
	useEffect(() => trackCollateralReceipts(store), [store]);
	return null;
}

function WalletProvider({ children }: { children: React.ReactNode }) {
	useEffect(() => {
		void hydrateAndReconnectRecent(config);
	}, []);

	return <WagmiContext.Provider value={config}>{children}</WagmiContext.Provider>;
}

function HyperliquidBridge({ children }: { children: React.ReactNode }) {
	const { address } = useConnection();

	return (
		<HyperliquidProvider env={env} userAddress={address} builderConfig={DEFAULT_BUILDER_CONFIG} agentName={APP_NAME}>
			<CollateralReceipts />
			<PhoneLinkGuard />
			<OutcomesGateProvider>
				<MarketsProvider>{children}</MarketsProvider>
			</OutcomesGateProvider>
		</HyperliquidProvider>
	);
}

export function RootProvider({ children, queryClient }: { children: React.ReactNode; queryClient: QueryClient }) {
	if (isServer || !persister) {
		return (
			<WalletProvider>
				<QueryClientProvider client={queryClient}>
					<I18nProvider i18n={i18n}>
						<HyperliquidBridge>{children}</HyperliquidBridge>
					</I18nProvider>
				</QueryClientProvider>
			</WalletProvider>
		);
	}

	return (
		<WalletProvider>
			<PersistQueryClientProvider
				client={queryClient}
				persistOptions={{
					persister,
					maxAge: RQ_CACHE_MAX_AGE_MS,
					buster: RQ_CACHE_BUSTER,
					dehydrateOptions: {
						shouldDehydrateQuery: (query) => query.queryKey[0] === PERSISTED_QUERY_PREFIX,
					},
				}}
			>
				<I18nProvider i18n={i18n}>
					<HyperliquidBridge>{children}</HyperliquidBridge>
				</I18nProvider>
			</PersistQueryClientProvider>
		</WalletProvider>
	);
}
