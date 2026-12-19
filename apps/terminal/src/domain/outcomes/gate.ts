import type { Network } from "@/lib/network";

export type OutcomesHiddenReason = "region" | "platform" | "uk" | "error";

export type OutcomesGate =
	| { status: "off" }
	| { status: "checking" }
	| { status: "allowed" }
	| { status: "hidden"; reason: OutcomesHiddenReason };

export interface LegalCheckState {
	status: "pending" | "error" | "success";
	fetchStatus: "idle" | "fetching" | "paused";
	restrictions: string | undefined;
}

const GATE_BY_RESTRICTION = new Map<string, OutcomesGate>([
	["n", { status: "allowed" }],
	["o", { status: "hidden", reason: "region" }],
	["a", { status: "hidden", reason: "platform" }],
	["u", { status: "hidden", reason: "uk" }],
]);

const HIDDEN_ERROR: OutcomesGate = { status: "hidden", reason: "error" };

export function resolveOutcomesGate(flag: boolean, network: Network, legal: LegalCheckState): OutcomesGate {
	if (!flag) return { status: "off" };
	if (network === "testnet") return { status: "allowed" };
	if (legal.fetchStatus !== "idle" || legal.status === "pending") return { status: "checking" };
	if (legal.status === "error" || legal.restrictions === undefined) return HIDDEN_ERROR;
	return GATE_BY_RESTRICTION.get(legal.restrictions) ?? HIDDEN_ERROR;
}
