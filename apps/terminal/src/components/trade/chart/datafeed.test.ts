import { readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";
import { createDatafeed } from "@/components/trade/chart/datafeed";
import { type MetaPayloads, parseMarkets } from "@/domain/market/model";
import { getCandleStore } from "@/lib/chart/store";
import type { Bar, LibrarySymbolInfo, ResolutionString } from "@/types/charting_library";

vi.mock("@/lib/hyperliquid", () => ({
	getInfoClient: () => ({
		allMids: async () => ({}),
		candleSnapshot: async () => [{ t: 60_000, o: "80", h: "81", l: "79", c: "80", v: "1" }],
	}),
}));

const snapshot: MetaPayloads = JSON.parse(
	readFileSync(new URL("../../../../fixtures/hl-mainnet-meta.json", import.meta.url), "utf8"),
);
const model = parseMarkets(snapshot);
const datafeed = createDatafeed((coin) => model.byName.get(coin));

function resolve(coin: string): Promise<LibrarySymbolInfo> {
	return new Promise((onResolve, onError) => datafeed.resolveSymbol(coin, onResolve, onError, undefined));
}

it.each([60_000, 120_000])("keeps the live candle at %i when a history request finishes late", async (time) => {
	const symbol = await resolve("SOL");
	const history = new Promise<Bar[]>((done, reject) =>
		datafeed.getBars(
			symbol,
			"1" as ResolutionString,
			{ from: 60, to: 120, countBack: 1, firstDataRequest: false },
			done,
			reject,
		),
	);
	const live = { time, open: 80, high: 81, low: 79, close: 81, volume: 2 };
	const store = getCandleStore().getState();
	store.setLastBar("SOL:1", live);
	expect(await history).toMatchObject([{ time: 60_000, close: 80 }]);
	expect(store.getLastBar("SOL:1")).toEqual(live);
});

describe("chart symbol labels", () => {
	it("labels a spot chart with the pair's own quote and keeps the coin as ticker", async () => {
		expect(await resolve("@232")).toMatchObject({ name: "HYPE/USDH", description: "HYPE/USDH", ticker: "@232" });
		expect(await resolve("PURR/USDC")).toMatchObject({ name: "PURR/USDC", ticker: "PURR/USDC" });
		expect(await resolve("@142")).toMatchObject({ name: "BTC/USDC", ticker: "@142" });
	});

	it("keeps the dex on a builder perp label", async () => {
		expect(await resolve("xyz:NVDA")).toMatchObject({ ticker: "xyz:NVDA" });
		expect((await resolve("xyz:NVDA")).name).not.toBe((await resolve("io:NVDA")).name);
	});

	it("gives every listed market its own chart label", async () => {
		const labels = await Promise.all(model.listed.map(async (market) => (await resolve(market.name)).name));

		expect(labels.filter((label, index) => labels.indexOf(label) !== index)).toEqual([]);
	});
});
