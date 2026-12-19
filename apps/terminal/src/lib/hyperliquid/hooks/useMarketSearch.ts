import { useMemo } from "react";
import { marketSearchConfig } from "@/config/search";
import { createSearcher } from "@/lib/search";
import { useMarkets } from "../markets/use-markets";
import { useMarketsInfo } from "./useMarketsInfo";

export function useMarketSearch(query: string) {
	const { listed } = useMarkets();
	const { markets, getMarketInfo } = useMarketsInfo();
	const searching = query.trim().length > 0;
	const searcher = useMemo(() => {
		if (!searching) return null;
		return createSearcher(
			listed.filter((market) => market.kind !== "outcome"),
			marketSearchConfig,
		);
	}, [listed, searching]);
	const matches = useMemo(() => searcher?.search(query), [searcher, query]);

	return useMemo(() => {
		if (!matches) return markets;
		return matches.map(({ item }) => getMarketInfo(item.name)).filter((market) => market !== undefined);
	}, [markets, getMarketInfo, matches]);
}
