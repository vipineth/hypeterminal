import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { type LegalCheckState, type OutcomesGate, resolveOutcomesGate } from "@/domain/outcomes/gate";
import type { Network } from "@/lib/network";

const PENDING: LegalCheckState = { status: "pending", fetchStatus: "fetching", restrictions: undefined };
const DISABLED: LegalCheckState = { status: "pending", fetchStatus: "idle", restrictions: undefined };
const FAILED: LegalCheckState = { status: "error", fetchStatus: "idle", restrictions: undefined };
const REFETCHING_ALLOWED: LegalCheckState = { status: "success", fetchStatus: "fetching", restrictions: "n" };
const PAUSED_ALLOWED: LegalCheckState = { status: "success", fetchStatus: "paused", restrictions: "n" };
const REFETCH_FAILED: LegalCheckState = { status: "error", fetchStatus: "idle", restrictions: "n" };

function restricted(restrictions: string): LegalCheckState {
	return { status: "success", fetchStatus: "idle", restrictions };
}

const ROWS: [string, boolean, Network, LegalCheckState, OutcomesGate][] = [
	["flag off on mainnet", false, "mainnet", restricted("n"), { status: "off" }],
	["flag off on testnet", false, "testnet", restricted("n"), { status: "off" }],
	["flag off while pending", false, "mainnet", PENDING, { status: "off" }],
	["testnet with the query disabled", true, "testnet", DISABLED, { status: "allowed" }],
	["testnet while pending", true, "testnet", PENDING, { status: "allowed" }],
	["testnet after a failed call", true, "testnet", FAILED, { status: "allowed" }],
	["testnet with an outcome restriction", true, "testnet", restricted("o"), { status: "allowed" }],
	["mainnet pending", true, "mainnet", PENDING, { status: "checking" }],
	["mainnet refetch in flight over a cached n", true, "mainnet", REFETCHING_ALLOWED, { status: "checking" }],
	["mainnet paused over a cached n", true, "mainnet", PAUSED_ALLOWED, { status: "checking" }],
	["mainnet failed call", true, "mainnet", FAILED, { status: "hidden", reason: "error" }],
	["mainnet refetch failed after an n", true, "mainnet", REFETCH_FAILED, { status: "hidden", reason: "error" }],
	["mainnet no restriction", true, "mainnet", restricted("n"), { status: "allowed" }],
	["mainnet outcomes hidden", true, "mainnet", restricted("o"), { status: "hidden", reason: "region" }],
	["mainnet actions blocked", true, "mainnet", restricted("a"), { status: "hidden", reason: "platform" }],
	["mainnet UK user", true, "mainnet", restricted("u"), { status: "hidden", reason: "uk" }],
	["mainnet unknown code", true, "mainnet", restricted("x"), { status: "hidden", reason: "error" }],
	["mainnet empty code", true, "mainnet", restricted(""), { status: "hidden", reason: "error" }],
	["mainnet inherited key as code", true, "mainnet", restricted("toString"), { status: "hidden", reason: "error" }],
];

describe("resolveOutcomesGate", () => {
	it.each(ROWS)("%s", (_, flag, network, legal, expected) => {
		expect(resolveOutcomesGate(flag, network, legal)).toEqual(expected);
	});

	it("never reads allowed while a query that answered n refetches and throws", async () => {
		const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
		let calls = 0;
		const observer = new QueryObserver(client, {
			queryKey: ["legalCheck"],
			queryFn: async () => {
				calls += 1;
				if (calls > 1) throw new Error("legalCheck failed");
				return { restrictions: "n" };
			},
		});
		const gates: OutcomesGate["status"][] = [];
		const unsubscribe = observer.subscribe((result) => {
			gates.push(
				resolveOutcomesGate(true, "mainnet", {
					status: result.status,
					fetchStatus: result.fetchStatus,
					restrictions: result.data?.restrictions,
				}).status,
			);
		});
		await observer.refetch();
		const afterFirst = gates.length;
		await observer.refetch();
		unsubscribe();

		expect(gates[afterFirst - 1]).toBe("allowed");
		expect(gates.slice(afterFirst)).toContain("checking");
		expect(gates.slice(afterFirst)).not.toContain("allowed");
		expect(gates.at(-1)).toBe("hidden");
	});
});
