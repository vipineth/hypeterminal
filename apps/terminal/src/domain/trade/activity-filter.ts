import type { Market } from "@/domain/market/model";

export type ActivityFilter = "all" | "perp" | "spot" | "builders";

export const ACTIVITY_FILTERS: readonly ActivityFilter[] = ["all", "perp", "spot", "builders"];

const kindToFilter: Record<Market["kind"], ActivityFilter> = {
	perp: "perp",
	spot: "spot",
	builderPerp: "builders",
	outcome: "all",
};

export function matchesActivityFilter(market: Market | undefined, filter: ActivityFilter): boolean {
	if (filter === "all") return true;
	if (!market) return false;
	return kindToFilter[market.kind] === filter;
}
