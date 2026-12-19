import { i18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { TradesPanel } from "./trades-panel";

const trades = [
	{ hash: "0xaaa", tid: 1, time: 1_700_000_001_000, side: "A", px: "12.34", sz: "2.5" },
	{ hash: "0xbbb", tid: 2, time: 1_700_000_000_000, side: "B", px: "12.30", sz: "1.25" },
];

vi.mock("@/lib/hyperliquid", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/lib/hyperliquid")>()),
	useSelectedMarketInfo: () => ({
		data: { name: "BTC", pairName: "BTC/USDC", kind: "perp", szDecimals: 3, priceDecimals: 2 },
	}),
	useSubscription: () => ({ data: trades, status: "active" }),
}));

const settings = { showOrderbookInQuote: false, numberFormatLocale: "en-US" };
vi.mock("@/stores/use-global-settings-store", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/stores/use-global-settings-store")>()),
	useGlobalSettings: () => settings,
}));

function renderTrades() {
	return renderToStaticMarkup(
		<I18nProvider i18n={i18n}>
			<TradesPanel />
		</I18nProvider>,
	);
}

it("uses the selected separators for existing prices and sizes", () => {
	settings.showOrderbookInQuote = false;
	settings.numberFormatLocale = "de-DE";
	const markup = renderTrades();
	expect(markup).toContain(">12,34<");
	expect(markup).toContain(">2,500<");
});

it.each([
	{ quote: false, sizes: ["2.500", "1.250"] },
	{ quote: true, sizes: ["30.85", "15.38"] },
])("keeps the feed order and displays each trade in its selected unit, quote=$quote", ({ quote, sizes }) => {
	settings.showOrderbookInQuote = quote;
	settings.numberFormatLocale = "en-US";
	const rows = renderTrades().match(/<a .*?<\/a>/g) ?? [];
	expect(rows).toHaveLength(2);
	expect(rows[0]).toContain("trade-row-sell");
	expect(rows[1]).toContain("trade-row-buy");
	expect(rows[0]).toContain(">12.34<");
	expect(rows[1]).toContain(">12.30<");
	for (const [index, trade] of trades.entries()) {
		const time = new Date(trade.time).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
		expect(rows[index]).toContain(time);
		expect(rows[index]).toContain(`/explorer/tx/${trade.hash}`);
		expect(rows[index]).toContain(`>${sizes[index]}<`);
	}
});
