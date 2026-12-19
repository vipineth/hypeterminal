import { infoKey, infoQueryOptions, useHyperliquid } from "@hypeterminal/hl-react";
import type { InfoClient, SettledOutcomeResponse } from "@nktkas/hyperliquid";
import { type QueryClient, type UseQueryResult, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { indexOutcomeMeta, toSettledOutcomeInfo } from "@/domain/market/outcome-coin";
import type { AccountState } from "@/domain/trade/account-mode";
import {
	type Balances,
	getBalances,
	getHeldOutcomes,
	getSettledLookups,
	getUnlistedOutcomes,
	type OutcomeInfos,
} from "@/domain/trade/balances";
import { useMarkets } from "@/lib/hyperliquid/markets/use-markets";
import { useHideSmallBalances } from "@/stores/use-global-settings-store";
import { useAccountState } from "./use-account-balances";

const OUTCOME_META_STALE_TIME_MS = 5 * 60 * 1_000;
const NO_OUTCOME_INFOS: OutcomeInfos = new Map();

type SettledOutcome = NonNullable<SettledOutcomeResponse>;

export function outcomeCatalogQuery(info: InfoClient) {
	return { ...infoQueryOptions(info, "outcomeMeta", undefined), staleTime: OUTCOME_META_STALE_TIME_MS };
}

export function outcomeCatalogCheckQuery(queryClient: QueryClient, info: InfoClient, outcome: number) {
	return {
		queryKey: [...infoKey("outcomeMeta"), { checked: outcome }],
		queryFn: async () => {
			await queryClient.fetchQuery({ ...outcomeCatalogQuery(info), staleTime: 0 });
			return true;
		},
		staleTime: Infinity,
	};
}

function selectSettledOutcomes(results: UseQueryResult<SettledOutcomeResponse>[]): SettledOutcome[] {
	return results.flatMap(({ data }) => (data ? [data] : []));
}

function selectChecked(results: UseQueryResult<boolean>[]): boolean[] {
	return results.map(({ isSuccess }) => isSuccess);
}

function withSettledOutcomes(index: OutcomeInfos, settled: readonly SettledOutcome[]): OutcomeInfos {
	if (settled.length === 0) return index;
	const infos = new Map(index);
	for (const outcome of settled) infos.set(outcome.spec.outcome, toSettledOutcomeInfo(outcome));
	return infos;
}

function useOutcomeInfos(account: AccountState): OutcomeInfos {
	const { info } = useHyperliquid();
	const queryClient = useQueryClient();
	const held = getHeldOutcomes(account);
	const { data: meta } = useQuery({ ...outcomeCatalogQuery(info), enabled: held.active.length > 0 });
	const catalog = meta ? indexOutcomeMeta(meta) : null;
	const unlisted = getUnlistedOutcomes(held, catalog);
	const checked = useQueries({
		queries: unlisted.map((outcome) => outcomeCatalogCheckQuery(queryClient, info, outcome)),
		combine: selectChecked,
	});
	const settledOutcomes = useQueries({
		queries: getSettledLookups(held, unlisted, checked).map(({ outcome, enabled }) => ({
			...infoQueryOptions(info, "settledOutcome", { outcome }),
			enabled,
			staleTime: Infinity,
		})),
		combine: selectSettledOutcomes,
	});
	return withSettledOutcomes(catalog ?? NO_OUTCOME_INFOS, settledOutcomes);
}

export function useBalances(): Balances {
	const account = useAccountState();
	const { dexes, isLoading } = useMarkets();
	const hideSmall = useHideSmallBalances();
	const outcomes = useOutcomeInfos(account);
	return getBalances(account, dexes, isLoading, hideSmall, outcomes);
}
