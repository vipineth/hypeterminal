import { readFileSync } from "node:fs";
import type { OutcomeMetaResponse } from "@nktkas/hyperliquid";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { AssetBadge } from "@/components/trade/components/asset-badge";
import { AssetDisplay } from "@/components/trade/components/asset-display";
import type { OutcomesGate } from "@/domain/outcomes/gate";
import { MarketsProvider, useMarkets } from "@/lib/hyperliquid/markets/use-markets";
import { getOrderCancels, type OpenOrder } from "@/lib/trade/open-orders";

const state = vi.hoisted(() => ({
	gate: { status: "off" } as OutcomesGate,
	outcomeMetaEnabled: [] as boolean[],
	payloads: {} as Record<string, unknown>,
}));

vi.mock("@hypeterminal/hl-react", () => ({
	useInfo: (method: string, _params: unknown, options?: { enabled?: boolean }) => {
		if (method === "outcomeMeta") state.outcomeMetaEnabled.push(options?.enabled ?? true);
		return { data: state.payloads[method], isLoading: false, error: null };
	},
}));

vi.mock("@/providers/outcomes-gate", () => ({ useOutcomesGate: () => state.gate }));

function readFixture<T>(path: string): T {
	return JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
}

const outcomeMetas: Record<"mainnet" | "testnet", OutcomeMetaResponse> = {
	mainnet: readFixture("../../../domain/market/__fixtures__/outcome-meta-mainnet.json"),
	testnet: readFixture("../../../domain/market/__fixtures__/outcome-meta-testnet.json"),
};

const PINNED_SAME_IDENTITY: Record<"mainnet" | "testnet", Record<string, string>> = {
	mainnet: {},
	testnet: {
		"12334/12335": "Kalshi and Polymarket mirrors of one question, differing only in officialSource and stage",
		"15630/15633": "the same tug-of-war entrant under two resolution sources with identical descriptions",
		"19705/19704": "two BTC ≥ 1 test probes differing only in priceDescription",
	},
};

state.payloads = { ...readFixture("../../../../fixtures/hl-mainnet-meta.json"), outcomeMeta: outcomeMetas.mainnet };

const ENTITIES: Record<string, string> = { "&amp;": "&", "&quot;": '"', "&#x27;": "'", "&lt;": "<", "&gt;": ">" };

const TRADE_HISTORY_VISIBLE_CHARS = 15;

function decode(html: string): string {
	return html.replace(/&(amp|quot|#x27|lt|gt);/g, (entity) => ENTITIES[entity]);
}

function textOf(html: string): string {
	return decode(html.replace(/<[^>]+>/g, ""));
}

function renderBadges(gate: OutcomesGate) {
	state.gate = gate;
	state.outcomeMetaEnabled = [];
	const badges = ["#14880", "#14881"].map((coin) =>
		textOf(
			renderToStaticMarkup(
				<MarketsProvider>
					<AssetDisplay coin={coin} hideIcon />
				</MarketsProvider>,
			),
		),
	);
	return { badges, fetched: state.outcomeMetaEnabled.every(Boolean) };
}

function openOrder(coin: string, oid: number): OpenOrder {
	return { coin, oid, side: "B", limitPx: "0.25", sz: "10", origSz: "10", timestamp: 0 } as OpenOrder;
}

function CancelPayload({ orders }: { orders: OpenOrder[] }) {
	return <output>{JSON.stringify(getOrderCancels(orders, useMarkets()))}</output>;
}

function renderOpenOrderBadges(network: "mainnet" | "testnet") {
	state.gate = { status: "allowed" };
	state.payloads = { ...state.payloads, outcomeMeta: outcomeMetas[network] };
	const fallbacks = new Set(outcomeMetas[network].questions.map((question) => question.fallbackOutcome));
	const coins = outcomeMetas[network].outcomes
		.filter((spec) => !fallbacks.has(spec.outcome))
		.flatMap((spec) => spec.sideSpecs.map((_, side) => `#${10 * spec.outcome + side}`));
	const html = renderToStaticMarkup(
		<MarketsProvider>
			{coins.map((coin) => (
				<li key={coin}>
					<AssetBadge coin={coin} side="buy" onClick={() => {}} />
				</li>
			))}
		</MarketsProvider>,
	);
	const rows = Array.from(html.matchAll(/<li>([\s\S]*?)<\/li>/g), ([, row]) => row);
	return coins.map((coin, index) => {
		const [name, subtitle] = decode(rows[index].match(/title="([^"]*)"/)?.[1] ?? "").split("\n");
		return { coin, row: rows[index], text: textOf(rows[index]), name, subtitle };
	});
}

describe("MarketsProvider outcome markets", () => {
	it.each([
		{ status: "checking" },
		{ status: "hidden", reason: "region" },
		{ status: "hidden", reason: "error" },
	] satisfies OutcomesGate[])(
		"keeps raw coins on screen while the gate reads $status, even with metadata cached",
		(gate) => {
			expect(renderBadges(gate)).toEqual({ badges: ["#14880", "#14881"], fetched: true });
		},
	);

	it("names each side of an outcome once the gate allows it", () => {
		expect(renderBadges({ status: "allowed" }).badges).toEqual(["Buffalo Bills · Yes", "Buffalo Bills · No"]);
	});

	it("does not ask for outcome metadata with the flag off", () => {
		expect(renderBadges({ status: "off" })).toEqual({ badges: ["#14880", "#14881"], fetched: false });
	});

	it.each([
		{ status: "allowed" },
		{ status: "checking" },
		{ status: "hidden", reason: "region" },
		{ status: "off" },
	] satisfies OutcomesGate[])("cancels a resting outcome order while the gate reads $status", (gate) => {
		state.gate = gate;
		const html = renderToStaticMarkup(
			<MarketsProvider>
				<CancelPayload orders={[openOrder("BTC", 1), openOrder("#14880", 2)]} />
			</MarketsProvider>,
		);

		expect(JSON.parse(textOf(html))).toEqual([
			{ a: 0, o: 1 },
			{ a: 100_014_880, o: 2 },
		]);
	});
});

describe("Open Orders outcome badges", () => {
	it("leaves an outcome badge display-only so it cannot select a market the scope cannot show", () => {
		state.gate = { status: "allowed" };
		const [outcome, perp] = ["#14880", "BTC"].map((coin) =>
			renderToStaticMarkup(
				<MarketsProvider>
					<AssetBadge coin={coin} onClick={() => {}} aria-label={`Switch to ${coin} market`} />
				</MarketsProvider>,
			),
		);

		expect(outcome).not.toContain("<button");
		expect(perp).toContain("<button");
	});

	it("identifies the matchup of each draw, not only the draw", () => {
		const badges = new Map(renderOpenOrderBadges("mainnet").map(({ coin, text }) => [coin, text]));

		expect(badges.get("#372850")).toContain("Draw · Yes");
		expect(badges.get("#372850")).toContain("Coventry City vs Crystal Palace, English Premier League");
		expect(badges.get("#372890")).toContain("Draw · Yes");
		expect(badges.get("#372890")).toContain("Bournemouth vs Nottingham Forest, English Premier League");
	});

	it.each(["mainnet", "testnet"] as const)(
		"tells every tradable %s side apart as Open Orders renders it, except pinned pairs",
		(network) => {
			const badges = renderOpenOrderBadges(network);
			const coinsByText = new Map<string, string[]>();
			for (const { coin, text } of badges) coinsByText.set(text, [...(coinsByText.get(text) ?? []), coin]);
			const clashes = Array.from(coinsByText.values())
				.filter((coins) => coins.length > 1)
				.map((coins) => [...new Set(coins.map((coin) => Math.floor(Number(coin.slice(1)) / 10)))].join("/"));

			expect(badges.filter(({ row }) => row.includes("<button"))).toEqual([]);
			expect(badges.filter(({ coin, text }) => text.includes(coin) || /template:|[{}]/.test(text))).toEqual([]);
			expect(new Set(clashes)).toEqual(new Set(Object.keys(PINNED_SAME_IDENTITY[network])));
		},
	);

	it("keeps every mainnet side apart in what a narrow Trade History column still shows", () => {
		const seen = new Map<string, string>();
		const clashes = renderOpenOrderBadges("mainnet").flatMap(({ coin, name, subtitle }) => {
			const visible = `${name} | ${subtitle.slice(0, TRADE_HISTORY_VISIBLE_CHARS)}`;
			const other = seen.get(visible);
			seen.set(visible, coin);
			return other ? [`${other}/${coin} ${visible}`] : [];
		});

		expect(clashes).toEqual([]);
	});

	it("leads with the date, so two draws of one matchup differ before the ellipsis", () => {
		const badges = new Map(renderOpenOrderBadges("testnet").map((badge) => [badge.coin, badge]));
		const [aug29, aug16] = ["#125700", "#125880"].map((coin) => badges.get(coin));

		expect([aug29?.name, aug16?.name]).toEqual(["Draw · Yes", "Draw · Yes"]);
		expect(aug29?.subtitle.slice(0, TRADE_HISTORY_VISIBLE_CHARS)).toBe("Aug 29 · Arsena");
		expect(aug16?.subtitle.slice(0, TRADE_HISTORY_VISIBLE_CHARS)).toBe("Aug 16 · Arsena");
	});
});
