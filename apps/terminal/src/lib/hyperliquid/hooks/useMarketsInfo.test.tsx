import { readFileSync } from "node:fs";
import { renderToString } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { type MetaPayloads, parseMarkets } from "@/domain/market/model";
import { MarketsInfoProvider } from "@/lib/hyperliquid/hooks/MarketsInfoProvider";
import { useMarketSearch } from "@/lib/hyperliquid/hooks/useMarketSearch";
import {
	type UseMarketsInfoReturn,
	useMarketsInfo,
	useSelectedMarketInfo,
	useSelectedMarketMetadata,
} from "@/lib/hyperliquid/hooks/useMarketsInfo";
import { type Markets, MarketsProvider, useMarkets } from "@/lib/hyperliquid/markets/use-markets";

const snapshot = vi.hoisted(
	(): MetaPayloads => ({ perpDexs: [], allPerpMetas: [], spotMeta: { tokens: [], universe: [] } }),
);
const pending = vi.hoisted(() => new Set<string>());

vi.mock("@hypeterminal/hl-react", () => ({
	useInfo: (method: string) => ({
		data: method in snapshot && !pending.has(method) ? snapshot[method as keyof MetaPayloads] : undefined,
		isLoading: pending.has(method),
		error: null,
	}),
	useSubscription: (method: string) => ({
		data:
			method === "allDexsAssetCtxs"
				? {
						ctxs: [
							["io", []],
							["", [{ markPx: "43700.12" }]],
						],
					}
				: undefined,
	}),
}));

Object.assign(
	snapshot,
	JSON.parse(readFileSync(new URL("../../../../fixtures/hl-mainnet-meta.json", import.meta.url), "utf8")),
);

let rendered: {
	info?: UseMarketsInfoReturn;
	markets?: Markets;
	selected?: ReturnType<typeof useSelectedMarketInfo>;
	metadata?: ReturnType<typeof useSelectedMarketMetadata>;
	matches?: ReturnType<typeof useMarketSearch>;
} = {};

function Probe({ query }: { query: string }) {
	rendered.matches = useMarketSearch(query);
	rendered.selected = useSelectedMarketInfo();
	rendered.metadata = useSelectedMarketMetadata();
	rendered.info = useMarketsInfo();
	rendered.markets = useMarkets();
	return null;
}

function renderMarketsInfo(): UseMarketsInfoReturn {
	return renderProviders().info;
}

function renderProviders(query = "") {
	rendered = {};
	renderToString(
		<MarketsProvider>
			<MarketsInfoProvider>
				<Probe query={query} />
			</MarketsInfoProvider>
		</MarketsProvider>,
	);
	const { info, markets, selected, matches, metadata } = rendered;
	if (!info || !markets || !selected || !matches) throw new Error("the markets providers did not render");
	return { info, markets, selected, matches, metadata };
}

describe("useMarketsInfo", () => {
	const delisted = parseMarkets(snapshot).markets.find((market) => market.isDelisted && market.kind === "perp");

	it("returns the live price in search results and the selected market regardless of DEX order", () => {
		const { selected, matches, metadata, markets } = renderProviders(" btc ");
		expect(metadata).toBe(markets.getMarket("BTC"));
		expect(matches[0]).toMatchObject({ name: "BTC", markPx: "43700.12" });
		expect(selected.data).toEqual(matches[0]);
	});

	it("shows all listed markets for a whitespace-only search", () => {
		const { info, matches } = renderProviders("  ");
		expect(matches).toEqual(info.markets);
		expect(matches.some((market) => market.isDelisted)).toBe(false);
	});

	it("resolves a delisted deep link to its own market so the page can mark it delisted", () => {
		if (!delisted) throw new Error("fixture has no delisted main perp");
		const info = renderMarketsInfo();

		expect(info.markets.some((market) => market.name === delisted.name)).toBe(false);
		expect(info.getMarketInfo(delisted.name)).toMatchObject({
			name: delisted.name,
			assetId: delisted.assetId,
			isDelisted: true,
		});
	});

	it("still resolves a listed market and nothing for an unknown coin", () => {
		const info = renderMarketsInfo();

		expect(info.getMarketInfo("BTC")).toMatchObject({ name: "BTC", assetId: 0, isDelisted: false });
		expect(info.getMarketInfo("NOT-A-COIN")).toBeUndefined();
	});

	it("serves perps before spotMeta lands and no spot market until it parses", () => {
		pending.add("spotMeta");
		const before = renderProviders();
		pending.delete("spotMeta");

		expect(before.info.getMarketInfo("BTC")).toMatchObject({ name: "BTC", assetId: 0, pairName: "BTC-USDC" });
		expect(before.markets.getMarket("io:NVDA")).toMatchObject({ name: "io:NVDA", assetId: 200014 });
		expect(before.info.getMarketInfo("@107")).toBeUndefined();
		expect(before.markets.getMarket("@107")).toBeUndefined();
		expect(before.info.spotMarkets).toEqual([]);

		const after = renderProviders();
		expect(after.info.getMarketInfo("@107")).toMatchObject({ kind: "spot", assetId: 10107 });
		expect(after.markets.getMarket("@107")).toMatchObject({ kind: "spot", assetId: 10107 });
	});
});
