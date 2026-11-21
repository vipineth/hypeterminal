import { readFileSync } from "node:fs";
import { infoQueryOptions } from "@hypeterminal/hl-react";
import type { InfoClient, OutcomeMetaResponse, SettledOutcomeResponse } from "@nktkas/hyperliquid";
import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { indexOutcomeMeta, toSettledOutcomeInfo } from "@/domain/market/outcome-coin";
import { getBalances, getHeldOutcomes, getSettledLookups, getUnlistedOutcomes } from "@/domain/trade/balances";
import { outcomeCatalogCheckQuery, outcomeCatalogQuery } from "@/hooks/trade/use-balances";
import { standardAccount } from "@/test/account-fixture";

const catalog: OutcomeMetaResponse = JSON.parse(
	readFileSync(new URL("../../domain/market/__fixtures__/outcome-meta-mainnet.json", import.meta.url), "utf8"),
);

function without(meta: OutcomeMetaResponse, dropped: readonly number[]): OutcomeMetaResponse {
	return { ...meta, outcomes: meta.outcomes.filter(({ outcome }) => !dropped.includes(outcome)) };
}

function fakeInfo(outcomeMeta: () => Promise<OutcomeMetaResponse>, settled?: SettledOutcomeResponse) {
	const calls = { outcomeMeta: vi.fn(outcomeMeta), settledOutcome: vi.fn(async () => settled ?? null) };
	return { info: calls as unknown as InfoClient, calls };
}

async function renderLabels(queryClient: QueryClient, info: InfoClient, coins: string[]) {
	const account = standardAccount(coins.map((coin) => ({ coin, token: 0, total: "10.0" })));
	const held = getHeldOutcomes(account);
	const { queryKey } = outcomeCatalogQuery(info);
	await queryClient.fetchQuery(outcomeCatalogQuery(info)).catch(() => undefined);
	function checkUnlisted() {
		const meta = queryClient.getQueryData<OutcomeMetaResponse>(queryKey);
		if (!meta) throw new Error("expected a cached catalog");
		const listed = indexOutcomeMeta(meta);
		const unlisted = getUnlistedOutcomes(held, listed);
		const checks = unlisted.map((outcome) =>
			queryClient.fetchQuery(outcomeCatalogCheckQuery(queryClient, info, outcome)).catch(() => false),
		);
		return Promise.all(checks).then((checked) => ({ listed, unlisted, checked }));
	}
	await checkUnlisted();
	const { listed, unlisted, checked } = await checkUnlisted();
	const infos = new Map(listed);
	for (const { outcome, enabled } of getSettledLookups(held, unlisted, checked)) {
		if (!enabled) continue;
		const settled = await queryClient.fetchQuery({
			...infoQueryOptions(info, "settledOutcome", { outcome }),
			staleTime: Infinity,
		});
		if (settled) infos.set(outcome, toSettledOutcomeInfo(settled));
	}
	const balances = getBalances(account, [], false, false, infos);
	if (balances.status !== "ready") throw new Error("expected ready balances");
	return new Map(balances.spot.map((row) => [row.asset, row.type === "outcome" ? row.label : null]));
}

describe("outcome balance labels across catalog refreshes", () => {
	it("keeps a held outcome's label when another holding sells out and the next catalog fetch fails", async () => {
		const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
		let failing = false;
		const { info, calls } = fakeInfo(async () => {
			if (failing) throw new Error("HTTP 429");
			return catalog;
		});
		queryClient.setQueryData(outcomeCatalogQuery(info).queryKey, without(catalog, [41418, 40336]));

		const both = await renderLabels(queryClient, info, ["+414180", "+403360"]);
		const kept = both.get("+403360");
		expect(kept).not.toBe("+403360");
		expect(both.get("+414180")).not.toBe("+414180");

		failing = true;
		await queryClient.invalidateQueries({ queryKey: outcomeCatalogQuery(info).queryKey });
		const afterSale = await renderLabels(queryClient, info, ["+403360"]);
		expect(afterSale.get("+403360")).toBe(kept);
		expect(calls.outcomeMeta.mock.calls.length).toBeGreaterThan(1);
	});

	it("refreshes the catalog once and asks settledOutcome once for an outcome the catalog never lists", async () => {
		const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
		const spec = catalog.outcomes.find(({ outcome }) => outcome === 41418);
		if (!spec) throw new Error("fixture lost outcome 41418");
		const { info, calls } = fakeInfo(async () => without(catalog, [41418]), {
			spec,
			settleFraction: "1.0",
			details: "",
		});

		for (let render = 0; render < 5; render++) {
			const labels = await renderLabels(queryClient, info, ["+414180"]);
			expect(labels.get("+414180")).not.toBe("+414180");
		}
		expect(calls.outcomeMeta).toHaveBeenCalledTimes(2);
		expect(calls.settledOutcome).toHaveBeenCalledTimes(1);
	});
});
