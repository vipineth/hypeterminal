import { useInfo, useSubscription } from "@hypeterminal/hl-react";
import { useEffect, useMemo, useState } from "react";
import { STORAGE_KEYS } from "@/config/app";
import { MARKETS_STATS_TTL_MS } from "@/config/time";
import type { BuilderPerpMarket, PerpMarket, SpotMarket } from "@/domain/market/model";
import { findSpotCtx } from "@/domain/market/spot-ctx";
import { loadLastMark, saveLastMark } from "@/lib/last-mark-cache";
import { networkStorageKey } from "@/lib/network";
import { useExchangeScope } from "@/providers/exchange-scope";
import { useSelectedMarket } from "@/stores/use-market-store";
import type { AllDexsAssetCtxs, DexAssetCtx, SpotAssetCtx, SpotAssetCtxs } from "@/types/hyperliquid";
import { useMarkets } from "../markets/use-markets";
import { useMarketsInfoContext, useSelectedMarketInfoContext } from "./MarketsInfoProvider";

export type PerpMarketInfo = PerpMarket & Partial<DexAssetCtx>;
export type SpotMarketInfo = SpotMarket & Partial<SpotAssetCtx> & Partial<DexAssetCtx>;
export type BuilderPerpMarketInfo = BuilderPerpMarket & Partial<DexAssetCtx>;

export type UnifiedMarketInfo = PerpMarketInfo | SpotMarketInfo | BuilderPerpMarketInfo;

export interface BuilderPerpMarketsInfo {
	all: BuilderPerpMarketInfo[];
	[dexName: string]: BuilderPerpMarketInfo[];
}

export interface UseMarketsInfoOptions {
	updateInterval?: number;
	subscriptionKeepAliveMs?: number;
	alwaysSubscribeAll?: boolean;
}

interface MarketsInfoResult {
	perpMarkets: PerpMarketInfo[];
	spotMarkets: SpotMarketInfo[];
	builderPerpMarkets: BuilderPerpMarketsInfo;
	markets: UnifiedMarketInfo[];
}

interface StatsCache {
	allDexsCtxs: AllDexsAssetCtxs | undefined;
	spotCtxs: SpotAssetCtxs | undefined;
	savedAt: number;
}

function loadStatsCache(): StatsCache | null {
	if (typeof window === "undefined") return null;
	try {
		const json = localStorage.getItem(networkStorageKey(STORAGE_KEYS.MARKETS_STATS));
		if (!json) return null;
		const data = JSON.parse(json) as StatsCache;
		if (Date.now() - data.savedAt > MARKETS_STATS_TTL_MS) {
			localStorage.removeItem(networkStorageKey(STORAGE_KEYS.MARKETS_STATS));
			return null;
		}
		return data;
	} catch {
		return null;
	}
}

function saveStatsCache(allDexsCtxs: AllDexsAssetCtxs | undefined, spotCtxs: SpotAssetCtxs | undefined) {
	if (typeof window === "undefined") return;
	if (!allDexsCtxs && !spotCtxs) return;
	try {
		const data: StatsCache = { allDexsCtxs, spotCtxs, savedAt: Date.now() };
		localStorage.setItem(networkStorageKey(STORAGE_KEYS.MARKETS_STATS), JSON.stringify(data));
	} catch {}
}

function useSubscriptionWarmWindow(enabled: boolean, keepAliveMs: number) {
	const [isWarm, setIsWarm] = useState(enabled);

	useEffect(() => {
		if (enabled) {
			setIsWarm(true);
			return;
		}

		if (keepAliveMs <= 0) {
			setIsWarm(false);
			return;
		}

		const timeout = setTimeout(() => {
			setIsWarm(false);
		}, keepAliveMs);

		return () => clearTimeout(timeout);
	}, [enabled, keepAliveMs]);

	return isWarm;
}

export function useMarketsInfoInternal(options: UseMarketsInfoOptions = {}) {
	const { updateInterval = 5000, subscriptionKeepAliveMs = 10_000, alwaysSubscribeAll = false } = options;
	const { scope } = useExchangeScope();

	const needsPerp = alwaysSubscribeAll || scope === "all" || scope === "perp" || scope === "builders-perp";
	const needsSpot = alwaysSubscribeAll || scope === "all" || scope === "spot";
	const perpSubscriptionEnabled = useSubscriptionWarmWindow(needsPerp, subscriptionKeepAliveMs);
	const spotSubscriptionEnabled = useSubscriptionWarmWindow(needsSpot, subscriptionKeepAliveMs);

	const markets = useMarkets();
	const { data: allDexsCtxsEvent } = useSubscription("allDexsAssetCtxs", undefined, {
		enabled: perpSubscriptionEnabled,
		throttleMs: updateInterval,
	});
	const { data: spotCtxsEvent } = useSubscription("spotAssetCtxs", undefined, {
		enabled: spotSubscriptionEnabled,
		throttleMs: updateInterval,
	});

	const [cachedStats] = useState(() => loadStatsCache());

	// HTTP snapshots bridge the gap until the first WS push (~2-10s after load).
	// Disabled once WS data or a cached copy exists; main perp dex + spot only —
	// builder-dex stats fill in when allDexsAssetCtxs arrives.
	const { data: perpSnapshot } = useInfo("metaAndAssetCtxs", undefined, {
		staleTime: Infinity,
		enabled: !allDexsCtxsEvent && !cachedStats?.allDexsCtxs,
	});
	const { data: spotSnapshot } = useInfo("spotMetaAndAssetCtxs", undefined, {
		staleTime: Infinity,
		enabled: !spotCtxsEvent && !cachedStats?.spotCtxs,
	});

	useEffect(() => {
		saveStatsCache(allDexsCtxsEvent?.ctxs, spotCtxsEvent);
	}, [allDexsCtxsEvent, spotCtxsEvent]);

	const snapshotDexsCtxs: AllDexsAssetCtxs | undefined = perpSnapshot ? [["", perpSnapshot[1]]] : undefined;
	const allDexsCtxs = allDexsCtxsEvent?.ctxs ?? cachedStats?.allDexsCtxs ?? snapshotDexsCtxs;
	const spotCtxs = spotCtxsEvent ?? cachedStats?.spotCtxs ?? spotSnapshot?.[1];

	const result = useMemo((): MarketsInfoResult => {
		const ctxsByDex = new Map(allDexsCtxs);
		const perpCtxs = ctxsByDex.get("");
		const perpMarketsInfo: PerpMarketInfo[] = [];
		const spotMarketsInfo: SpotMarketInfo[] = [];
		const builderPerpMarketsInfo: BuilderPerpMarketsInfo = { all: [] };

		for (const market of markets.listed) {
			if (market.kind === "perp") {
				perpMarketsInfo.push({ ...market, ...perpCtxs?.[market.ctxIndex] });
				continue;
			}
			if (market.kind === "spot") {
				spotMarketsInfo.push({ ...market, ...findSpotCtx(spotCtxs, market) });
				continue;
			}
			if (market.kind !== "builderPerp") continue;
			const marketInfo: BuilderPerpMarketInfo = {
				...market,
				...ctxsByDex.get(market.dex.name)?.[market.ctxIndex],
			};
			builderPerpMarketsInfo.all.push(marketInfo);
			builderPerpMarketsInfo[market.dex.name] ??= [];
			builderPerpMarketsInfo[market.dex.name].push(marketInfo);
		}

		return {
			perpMarkets: perpMarketsInfo,
			spotMarkets: spotMarketsInfo,
			builderPerpMarkets: builderPerpMarketsInfo,
			markets: [...perpMarketsInfo, ...spotMarketsInfo, ...builderPerpMarketsInfo.all],
		};
	}, [markets.listed, allDexsCtxs, spotCtxs]);

	const marketByName = useMemo(
		() => new Map<string, UnifiedMarketInfo>(result.markets.map((market) => [market.name, market])),
		[result.markets],
	);

	function getMarketInfo(name: string): UnifiedMarketInfo | undefined {
		const market = marketByName.get(name) ?? markets.byName.get(name);
		return market?.kind === "outcome" ? undefined : market;
	}

	return {
		...result,
		isLoading: markets.isLoading,
		error: markets.error,
		getMarketInfo,
	};
}

export type UseMarketsInfoReturn = ReturnType<typeof useMarketsInfoInternal>;

export function useMarketsInfo(): UseMarketsInfoReturn {
	return useMarketsInfoContext();
}

export { useSelectedMarketInfoContext as useSelectedMarketInfo };

export function useSelectedMarketMetadata() {
	const markets = useMarkets();
	const name = useSelectedMarket();
	const market = markets.getMarket(name);
	return market?.kind === "outcome" ? undefined : market;
}

export function useSelectedMarketInfoInternal() {
	const selectedMarketName = useSelectedMarket();
	const { getMarketInfo, isLoading, error } = useMarketsInfo();

	const market = getMarketInfo(selectedMarketName);

	useEffect(() => {
		if (!selectedMarketName || !market || market.name !== selectedMarketName) return;
		const liveMark = market.markPx;
		if (!liveMark) return;
		saveLastMark(selectedMarketName, liveMark, market.oraclePx);
	}, [selectedMarketName, market]);

	const data = useMemo(() => {
		if (!market) return undefined;
		if (market.markPx) return market;
		const cached = selectedMarketName ? loadLastMark(selectedMarketName) : null;
		if (!cached) return market;
		return { ...market, markPx: cached.markPx, oraclePx: market.oraclePx ?? cached.oraclePx };
	}, [market, selectedMarketName]);

	return {
		data,
		isLoading,
		error,
		isResolved: !!market,
	};
}
