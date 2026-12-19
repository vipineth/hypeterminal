import type { OrderStatusResponse } from "@nktkas/hyperliquid";
import { toBig } from "./numbers";

export type PlacedOutcome = "filled" | "resting" | "triggerSet";

export type LegState =
	| { status: "placed"; outcome: PlacedOutcome; filledSz?: string; avgPx?: string }
	| { status: "rejected"; reason?: string }
	| { status: "canceled"; cause?: "marketSettled" }
	| { status: "missing"; source: "reply" | "lookup" };

export type LegFate = "placed" | "rejected" | "unknown";

export function toLegState(status: unknown): LegState {
	if (status === "waitingForTrigger") return { status: "placed", outcome: "triggerSet" };
	if (status === "waitingForFill") return { status: "placed", outcome: "resting" };
	if (isRecord(status)) {
		if (typeof status.error === "string") return { status: "rejected", reason: status.error };
		if (isRecord(status.resting) && Number.isSafeInteger(status.resting.oid)) {
			return { status: "placed", outcome: "resting" };
		}
		if (
			isRecord(status.filled) &&
			Number.isSafeInteger(status.filled.oid) &&
			typeof status.filled.totalSz === "string" &&
			toBig(status.filled.totalSz)?.gt(0)
		) {
			const avgPx = typeof status.filled.avgPx === "string" ? status.filled.avgPx : undefined;
			return { status: "placed", outcome: "filled", filledSz: status.filled.totalSz, avgPx };
		}
	}
	return { status: "missing", source: "reply" };
}

export function lookupToLegState(lookup: OrderStatusResponse): LegState {
	if (lookup.status === "unknownOid") return { status: "missing", source: "lookup" };
	const { status, order } = lookup.order;
	if (status === "filled") return { status: "placed", outcome: "filled" };
	if (status === "open" || status === "triggered") {
		return { status: "placed", outcome: order.isTrigger ? "triggerSet" : "resting" };
	}
	if (status === "rejected" || status.endsWith("Rejected")) return { status: "rejected" };
	if (status === "outcomeSettledCanceled") return { status: "canceled", cause: "marketSettled" };
	return { status: "canceled" };
}

export function toLegFate(state: LegState): LegFate {
	switch (state.status) {
		case "placed":
		case "canceled":
			return "placed";
		case "rejected":
			return "rejected";
		case "missing":
			return "unknown";
	}
}

export function readStatuses(response: unknown): unknown[] {
	const data = isRecord(response) && isRecord(response.data) ? response.data : null;
	return data && Array.isArray(data.statuses) ? data.statuses : [];
}

export function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null;
}
