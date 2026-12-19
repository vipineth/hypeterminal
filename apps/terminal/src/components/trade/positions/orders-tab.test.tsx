import { readFileSync } from "node:fs";
import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { MobileOrdersTab } from "@/components/trade/mobile/mobile-orders-tab";
import { OrdersTab } from "@/components/trade/positions/orders-tab";
import type { OutcomesGate } from "@/domain/outcomes/gate";
import { MarketsProvider } from "@/lib/hyperliquid/markets/use-markets";

interface Cancel {
	a: number;
	o: number;
}

const state = vi.hoisted(() => ({
	gate: { status: "allowed" } as OutcomesGate,
	metadataLoaded: true,
	orders: [] as { coin: string; side: "B" | "A"; limitPx: string }[],
	buttons: [] as { label: string; enabled: boolean; click: () => void }[],
	sent: [] as Cancel[][],
}));

function readFixture(path: string) {
	return JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
}

const meta = readFixture("../../../../fixtures/hl-mainnet-meta.json");
const outcomeMeta = readFixture("../../../domain/market/__fixtures__/outcome-meta-mainnet.json");

vi.mock("wagmi", () => ({
	useConnection: () => ({ address: "0x1111111111111111111111111111111111111111", isConnected: true }),
}));

vi.mock("@/providers/outcomes-gate", () => ({ useOutcomesGate: () => state.gate }));

vi.mock("@hypeterminal/hl-react", () => ({
	useInfo: (method: string) => {
		const data = method === "outcomeMeta" ? outcomeMeta : state.metadataLoaded ? meta[method] : undefined;
		return { data, isLoading: !data, error: null };
	},
}));

vi.mock("@hypeterminal/ui", async (load) => {
	const ui = await load<typeof import("@hypeterminal/ui")>();
	function Button(props: ComponentProps<typeof ui.Button>) {
		const label = props["aria-label"] ?? (typeof props.children === "string" ? props.children : "");
		state.buttons.push({ label, enabled: !props.disabled, click: () => props.onClick?.({} as never) });
		return <ui.Button {...props} />;
	}
	function ButtonIcon(props: ComponentProps<typeof ui.ButtonIcon>) {
		const label = props["aria-label"] ?? "";
		state.buttons.push({ label, enabled: !props.disabled, click: () => props.onClick?.({} as never) });
		return <ui.ButtonIcon {...props} />;
	}
	return { ...ui, Button, ButtonIcon };
});

vi.mock("@/lib/hyperliquid", async () => ({
	useMarkets: (await import("@/lib/hyperliquid/markets/use-markets")).useMarkets,
	useExchange: () => ({
		reset() {},
		error: null,
		mutate: ({ cancels }: { cancels: Cancel[] }) => state.sent.push(cancels),
	}),
	useSubscription: () => ({
		status: "active",
		error: null,
		data: {
			orders: state.orders.map((order, index) => ({
				...order,
				oid: index + 1,
				orderType: "Limit",
				origSz: "10",
				sz: "10",
				timestamp: 1795276800000,
				reduceOnly: false,
				isTrigger: false,
			})),
		},
	}),
}));

function MobileView() {
	return <MobileOrdersTab filter="all" onFilterChange={() => {}} />;
}

const views = { desktop: OrdersTab, mobile: MobileView };
const CANCEL_ALL = { desktop: /^Cancel all orders$/, mobile: /^Cancel all$/ };
const CANCEL_ROW = { desktop: /^Cancel order$/, mobile: /^Cancel .+ order$/ };

function render(view: keyof typeof views) {
	state.buttons = [];
	const View = views[view];
	return renderToStaticMarkup(
		<MarketsProvider>
			<View />
		</MarketsProvider>,
	);
}

function buttons(label: RegExp) {
	return state.buttons.filter((button) => label.test(button.label));
}

function rows(html: string) {
	return Array.from(html.matchAll(/<tr\b[^>]*>([\s\S]*?)<\/tr>/g), ([, row]) => row).slice(1);
}

function textOf(html: string) {
	return html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
}

beforeEach(() => {
	state.gate = { status: "allowed" };
	state.metadataLoaded = true;
	state.sent = [];
	state.orders = ["BTC", "@107", "xyz:NVDA", "#14880"].map((coin) => ({ coin, side: "B", limitPx: "0.25" }));
});

describe.each(["desktop", "mobile"] as const)("%s Open Orders cancel", (view) => {
	it("holds Cancel all until every order's asset resolves, while a resolvable row still cancels", () => {
		state.metadataLoaded = false;
		render(view);

		expect(buttons(CANCEL_ALL[view]).map((button) => button.enabled)).toEqual([false]);
		expect(buttons(CANCEL_ROW[view]).map((button) => button.enabled)).toEqual([false, false, false, true]);

		buttons(CANCEL_ROW[view])[3].click();
		expect(state.sent).toEqual([[{ a: 100_014_880, o: 4 }]]);
	});

	it("cancels every order once metadata has loaded", () => {
		render(view);
		const [cancelAll] = buttons(CANCEL_ALL[view]);

		expect(cancelAll.enabled).toBe(true);
		cancelAll.click();
		expect(state.sent).toEqual([
			[
				{ a: 0, o: 1 },
				{ a: 10_107, o: 2 },
				{ a: 110_002, o: 3 },
				{ a: 100_014_880, o: 4 },
			],
		]);
	});
});

describe("Open Orders outcome rows", () => {
	it.each([
		{ status: "allowed" },
		{ status: "checking" },
		{ status: "hidden", reason: "region" },
	] satisfies OutcomesGate[])("shows outcome prices at their tick while the gate reads $status", (gate) => {
		state.gate = gate;
		state.orders = [
			{ coin: "#14880", side: "B", limitPx: "0.00001" },
			{ coin: "#14881", side: "A", limitPx: "0.99999" },
		];
		const prices = rows(render("desktop")).map((row) => textOf(row).match(/\$[\d.]+/)?.[0]);

		expect(prices).toEqual(["$0.00001", "$0.99999"]);
		const mobilePrices = Array.from(textOf(render("mobile")).matchAll(/@ ([\d.]+)/g), ([, price]) => price);
		expect(mobilePrices).toEqual(["0.00001", "0.99999"]);
	});

	it("tells a buy from a sell of the same contract without the colored dot", () => {
		state.orders = [
			{ coin: "#14880", side: "B", limitPx: "0.25" },
			{ coin: "#14880", side: "A", limitPx: "0.25" },
		];
		const [buy, sell] = rows(render("desktop")).map((row) =>
			textOf(row.replace(/<span[^>]*aria-hidden="true"[^>]*><\/span>/g, "")),
		);

		expect(buy).toMatch(/ Buy .*Buffalo Bills · Yes/);
		expect(sell).toMatch(/ Sell .*Buffalo Bills · Yes/);
		expect(buy.replace(" Buy ", " Sell ")).toBe(sell);
	});
});
