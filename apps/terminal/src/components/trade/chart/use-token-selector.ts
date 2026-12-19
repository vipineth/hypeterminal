import { type SortingState, useTable } from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useMemo, useRef, useState, useTransition } from "react";
import { TOKEN_SELECTOR_OVERSCAN, TOKEN_SELECTOR_ROW_HEIGHT_PX } from "@/config/layout";
import { PERP_CATEGORIES } from "@/config/markets";
import { type ExchangeScope, isTokenInCategory, type MarketCategory } from "@/domain/market";
import { useMarketsInfo } from "@/lib/hyperliquid";
import { useMarketSearch } from "@/lib/hyperliquid/hooks/useMarketSearch";
import { useExchangeScope } from "@/providers/exchange-scope";
import { useFavoriteMarkets, useMarketActions } from "@/stores/use-market-store";
import {
	type MarketRow,
	type MarketScope,
	TOKEN_SELECTOR_COLUMNS,
	tokenSelectorFeatures,
} from "./token-selector-columns";

export interface Subcategory {
	value: string;
	label: string;
}

interface UseTokenSelectorOptions {
	value: string;
	onValueChange: (value: string) => void;
	open: boolean;
	onOpenChange: (open: boolean) => void;
}

const EMPTY_MARKETS: MarketRow[] = [];

function mapExchangeToMarketScope(es: ExchangeScope): MarketScope {
	if (es === "builders-perp") return "hip3";
	if (es === "perp" || es === "spot") return es;
	return "all";
}

type MarketsInfo = ReturnType<typeof useMarketsInfo>;

function computeSubcategories(
	scope: MarketScope,
	spotMarkets: MarketsInfo["spotMarkets"],
	builderPerpMarkets: MarketsInfo["builderPerpMarkets"],
): Subcategory[] {
	if (scope === "all") return [];
	if (scope === "perp") return PERP_CATEGORIES;

	if (scope === "spot") {
		const quoteTokens = new Map<string, string>();
		for (const market of spotMarkets) {
			if (!quoteTokens.has(market.quote.name)) {
				quoteTokens.set(market.quote.name, market.quote.displayName);
			}
		}
		return [
			{ value: "all", label: "All" },
			...Array.from(quoteTokens.entries()).map(([name, displayName]) => ({
				value: name,
				label: displayName,
			})),
		];
	}

	if (scope === "hip3") {
		const dexNames = Object.keys(builderPerpMarkets).filter((k) => k !== "all");
		return [{ value: "all", label: "All" }, ...dexNames.map((d) => ({ value: d, label: d }))];
	}

	return [];
}

export function useTokenSelector({ value, onValueChange, open, onOpenChange: setOpen }: UseTokenSelectorOptions) {
	// The compiler would cache virtualizer.getVirtualItems()/table.getRowModel()
	// reads keyed on the stable instances, so the list never re-renders after the
	// virtualizer's internal notify. Memoization here is manual instead.
	"use no memo";
	const [localScope, setLocalScope] = useState<MarketScope>("all");
	const [localSubcategory, setLocalSubcategory] = useState<string>("all");
	const [search, setSearch] = useState("");
	const [deferredSearch, setDeferredSearch] = useState("");
	const [isPending, startTransition] = useTransition();
	const [sorting, setSorting] = useState<SortingState>([{ id: "volume", desc: true }]);
	const [highlightedIndex, setHighlightedIndex] = useState(-1);
	// State (not a ref) so the virtualizer re-attaches when the popup's portal
	// mounts the scroll container in a later commit than this component's render.
	const [container, setContainer] = useState<HTMLDivElement | null>(null);
	const hasInitializedRef = useRef(false);

	const { scope: exchangeScope, dex: exchangeDex } = useExchangeScope();
	const scope = exchangeScope !== "all" ? mapExchangeToMarketScope(exchangeScope) : localScope;
	const subcategory = exchangeDex ?? localSubcategory;

	function handleSearchChange(value: string) {
		setSearch(value);
		startTransition(() => setDeferredSearch(value));
		if (open && hasInitializedRef.current) {
			setHighlightedIndex(0);
		}
	}

	const { markets, spotMarkets, builderPerpMarkets, isLoading } = useMarketsInfo();
	const matches = useMarketSearch(open ? deferredSearch : "");

	const favorites = useFavoriteMarkets();
	const { toggleFavoriteMarket } = useMarketActions();

	const favoriteSet = useMemo(() => new Set(favorites), [favorites]);
	const isFavorite = useCallback((name: string) => favoriteSet.has(name), [favoriteSet]);

	const subcategories = useMemo(
		() => (open ? computeSubcategories(scope, spotMarkets, builderPerpMarkets) : []),
		[open, scope, spotMarkets, builderPerpMarkets],
	);

	function handleScopeSelect(newScope: MarketScope) {
		setLocalScope(newScope);
		setLocalSubcategory("all");
		if (open && hasInitializedRef.current) {
			setHighlightedIndex(0);
		}
	}

	const filteredMarkets = useMemo(() => {
		if (!open) return EMPTY_MARKETS;
		if (scope === "all") return matches;
		return matches.filter((market) => {
			if (scope === "perp" && market.kind !== "perp") return false;
			if (scope === "spot" && market.kind !== "spot") return false;
			if (scope === "hip3" && market.kind !== "builderPerp") return false;

			if (subcategory === "all") return true;

			if (scope === "perp") {
				return isTokenInCategory(market.shortName, subcategory as MarketCategory);
			}

			if (scope === "spot" && market.kind === "spot") {
				return market.quote.name === subcategory;
			}

			if (scope === "hip3" && market.kind === "builderPerp") {
				return market.dex.name === subcategory;
			}

			return true;
		});
	}, [open, matches, scope, subcategory]);

	function handleSort(columnId: string) {
		setSorting((prev) => {
			const current = prev[0];
			if (current?.id === columnId) return [{ id: columnId, desc: !current.desc }];
			return [{ id: columnId, desc: true }];
		});
	}

	const table = useTable({
		features: tokenSelectorFeatures,
		data: filteredMarkets,
		columns: TOKEN_SELECTOR_COLUMNS,
		state: { sorting },
		onSortingChange: setSorting,
		enableSortingRemoval: false,
	});

	const sortedRows = table.getRowModel().rows;
	// Semantic: `rows` is used as an effect dep below — keep referential stability so the
	// initialization effect doesn't re-run on every render.
	const rows = useMemo(() => {
		if (favoriteSet.size === 0) return sortedRows;
		const favoriteRows: typeof sortedRows = [];
		const otherRows: typeof sortedRows = [];
		for (const row of sortedRows) {
			if (favoriteSet.has(row.original.name)) favoriteRows.push(row);
			else otherRows.push(row);
		}
		return favoriteRows.concat(otherRows);
	}, [sortedRows, favoriteSet]);

	const virtualizer = useVirtualizer({
		count: rows.length,
		getScrollElement: () => container,
		estimateSize: () => TOKEN_SELECTOR_ROW_HEIGHT_PX,
		overscan: TOKEN_SELECTOR_OVERSCAN,
	});
	const virtualItems = virtualizer.getVirtualItems();
	const totalSize = virtualizer.getTotalSize();

	useEffect(() => {
		if (open) {
			virtualizer.measure();
		}
	}, [open, virtualizer]);

	useEffect(() => {
		if (!open) return;

		function handleWindowBlur() {
			setOpen(false);
		}

		window.addEventListener("blur", handleWindowBlur);
		return () => window.removeEventListener("blur", handleWindowBlur);
	}, [open, setOpen]);

	useEffect(() => {
		if (!open) {
			hasInitializedRef.current = false;
			setSearch("");
			setDeferredSearch("");
			return;
		}

		if (rows.length === 0) return;

		if (!hasInitializedRef.current) {
			hasInitializedRef.current = true;
			const index = value ? rows.findIndex((row) => row.original.name === value) : -1;
			setHighlightedIndex(Math.max(index, 0));
			if (index > 0) {
				requestAnimationFrame(() => {
					virtualizer.scrollToIndex(index, { align: "center" });
				});
			}
		}
	}, [open, rows, value, virtualizer]);

	function handleKeyDown(e: React.KeyboardEvent) {
		if (e.nativeEvent.isComposing || isPending || rows.length === 0) return;

		switch (e.key) {
			case "ArrowDown":
				e.preventDefault();
				setHighlightedIndex((prev) => {
					const next = Math.min(prev + 1, rows.length - 1);
					virtualizer.scrollToIndex(next, { align: "auto" });
					return next;
				});
				break;
			case "ArrowUp":
				e.preventDefault();
				setHighlightedIndex((prev) => {
					const next = Math.max(prev - 1, 0);
					virtualizer.scrollToIndex(next, { align: "auto" });
					return next;
				});
				break;
			case "Enter":
				e.preventDefault();
				if (rows[highlightedIndex]) {
					handleSelect(rows[highlightedIndex].original.name);
				}
				break;
			case "Escape":
				setOpen(false);
				break;
		}
	}

	function handleSelect(name: string) {
		onValueChange(name);
		setOpen(false);
		setSearch("");
		setDeferredSearch("");
	}

	function handleSubcategorySelect(next: string) {
		setLocalSubcategory(next);
		if (open && hasInitializedRef.current) {
			setHighlightedIndex(0);
		}
	}

	return {
		scope,
		exchangeScope,
		exchangeDex,
		subcategory,
		subcategories,
		search,
		setSearch: handleSearchChange,
		isLoading: open && ((isLoading && markets.length === 0) || isPending),
		isFavorite,
		sorting,
		handleSort,
		handleSelect,
		handleSubcategorySelect,
		handleScopeSelect,
		toggleFavorite: toggleFavoriteMarket,
		table,
		rows,
		virtualItems,
		totalSize,
		containerRef: setContainer,
		filteredMarkets,
		highlightedIndex,
		handleKeyDown,
	};
}
