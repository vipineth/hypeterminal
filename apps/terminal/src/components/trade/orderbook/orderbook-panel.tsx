import { Dropdown, Tabs, TabsContent, TabsList, TabsTrigger } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { BookBookmarkIcon, ListDashesIcon } from "@phosphor-icons/react";
import { useMemo, useState } from "react";
import { getBaseQuoteFromPairName, getPercent } from "@/domain/market";
import { formatNumber } from "@/lib/format";
import { useSelectedMarketInfo, useSubscription } from "@/lib/hyperliquid";
import { toNumber } from "@/lib/trade/numbers";
import { getMaxTotal, getPriceGroupingKey, getPriceGroupingOptions, processLevels } from "@/lib/trade/orderbook";
import { useGlobalSettings, useGlobalSettingsActions } from "@/stores/use-global-settings-store";
import { useSelectedMarket } from "@/stores/use-market-store";
import { OrderbookRow } from "./orderbook-row";
import { TradesPanel } from "./trades-panel";
import { useMarketFormatters } from "./use-market-formatters";
import { useOrderbookRows } from "./use-orderbook-rows";

export function OrderbookPanel() {
	const [tab, setTab] = useState("book");
	const market = useSelectedMarket();
	return <MarketOrderbook key={market} tab={tab} setTab={setTab} />;
}

function MarketOrderbook({ tab, setTab }: { tab: string; setTab: (tab: string) => void }) {
	const [selectedOptionKey, setSelectedOptionKey] = useState<string | null>(null);
	const { showOrderbookInQuote, numberFormatLocale } = useGlobalSettings();
	const { setShowOrderbookInQuote } = useGlobalSettingsActions();
	const [visibleRows, orderbookContainerRef] = useOrderbookRows();

	const { data: selectedMarket } = useSelectedMarketInfo();
	const markPx = toNumber(selectedMarket?.markPx);
	const priceGroupingOptions = useMemo(() => getPriceGroupingOptions(markPx ?? undefined), [markPx]);
	const selectedOption = useMemo(
		() => priceGroupingOptions.find((option) => option.key === selectedOptionKey) ?? priceGroupingOptions[0] ?? null,
		[priceGroupingOptions, selectedOptionKey],
	);
	const subscriptionParams = useMemo(
		() => ({
			coin: selectedMarket?.name ?? "",
			nSigFigs: selectedOption?.nSigFigs ?? 5,
			mantissa: selectedOption?.mantissa,
		}),
		[selectedMarket?.name, selectedOption?.mantissa, selectedOption?.nSigFigs],
	);

	const {
		data: orderbook,
		status: orderbookStatus,
		isStale,
	} = useSubscription("l2Book", subscriptionParams, {
		enabled: tab === "book" && !!selectedMarket?.name,
	});

	const liveBook = isStale || orderbookStatus === "error" ? undefined : orderbook;
	const levels = liveBook?.levels;

	const { baseToken, quoteToken } = useMemo(() => {
		if (!selectedMarket) return { baseToken: "", quoteToken: "" };
		return getBaseQuoteFromPairName(selectedMarket.pairName, selectedMarket.kind);
	}, [selectedMarket]);

	const bids = useMemo(
		() => processLevels(levels?.[0], visibleRows, showOrderbookInQuote),
		[levels, visibleRows, showOrderbookInQuote],
	);
	const asks = useMemo(
		() => processLevels(levels?.[1], visibleRows, showOrderbookInQuote),
		[levels, visibleRows, showOrderbookInQuote],
	);
	const asksReversed = useMemo(() => {
		const reversed = new Array(asks.length);
		for (let i = 0; i < asks.length; i += 1) {
			reversed[i] = asks[asks.length - 1 - i];
		}
		return reversed;
	}, [asks]);
	const maxTotal = useMemo(() => getMaxTotal(bids, asks), [asks, bids]);
	const spread = liveBook?.spread;
	const spreadPct = getPercent(spread, selectedMarket?.markPx);

	const szDecimals = selectedMarket?.szDecimals ?? 4;
	const priceDecimals = selectedOption?.decimals ?? selectedMarket?.priceDecimals ?? 2;
	const format = useMarketFormatters(numberFormatLocale, priceDecimals, showOrderbookInQuote ? 2 : szDecimals, true);

	const displayAsset = showOrderbookInQuote ? quoteToken : baseToken;
	const toggleAssetDisplay = () => setShowOrderbookInQuote(!showOrderbookInQuote);

	const hasData = !!liveBook;

	const dropdownItems = priceGroupingOptions.map((option) => ({
		label: option.label,
		active: option.key === selectedOption?.key,
		onSelect: () => setSelectedOptionKey(getPriceGroupingKey(option)),
	}));

	return (
		<Tabs
			value={tab}
			onValueChange={setTab}
			className="h-full min-h-0 flex flex-col overflow-hidden bg-surface"
			size="sm"
			variant="underline"
		>
			<div className="flex items-center justify-between">
				<TabsList className="w-full min-w-0">
					<TabsTrigger value="book" aria-label={t`Order Book`} icon={<BookBookmarkIcon className="size-3.5" />}>
						{t`Order Book`}
					</TabsTrigger>
					<TabsTrigger value="trades" aria-label={t`Recent Trades`} icon={<ListDashesIcon className="size-3.5" />}>
						{t`Trades`}
					</TabsTrigger>
				</TabsList>
			</div>

			<TabsContent value="book" className="flex-1 min-h-0 mt-0 pt-0 flex flex-col">
				<div className="grid grid-cols-3 gap-1 px-2 py-1.5 items-center text-2xs text-fg-muted uppercase tracking-wider border-b border-stroke-weak shrink-0">
					<div className="min-w-0 flex items-center gap-1">
						{t`Price`}
						<Dropdown
							trigger={
								<span className="text-2xs tabular-nums uppercase tracking-wider">
									{selectedOption?.label ?? priceGroupingOptions[0]?.label ?? "—"}
								</span>
							}
							items={dropdownItems}
							size="xxs"
							align="start"
							triggerVariant="minimal"
							triggerAriaLabel={t`Price grouping`}
							popupClassName="min-w-0 w-max"
						/>
					</div>
					<button
						className="min-w-0 inline-flex items-center justify-end gap-0.5 hover:text-fg truncate"
						type="button"
						onClick={toggleAssetDisplay}
					>
						{t`Size`}
						<span className="text-fg truncate">({displayAsset})</span>
					</button>
					<button
						className="min-w-0 inline-flex items-center justify-end gap-0.5 hover:text-fg truncate"
						type="button"
						onClick={toggleAssetDisplay}
					>
						{t`Total`}
						<span className="text-fg truncate">({displayAsset})</span>
					</button>
				</div>

				<div ref={orderbookContainerRef} className="flex-1 min-h-0 flex flex-col overflow-hidden">
					<div className="flex-1 min-h-0 flex flex-col justify-end">
						{hasData && asks.length > 0 ? (
							asksReversed.map((level) => (
								<OrderbookRow key={`ask-${level.price}`} level={level} side="ask" maxTotal={maxTotal} format={format} />
							))
						) : (
							<div className="flex items-center justify-center px-2 py-6 text-xs text-fg">
								{orderbookStatus === "error" ? t`Failed to load order book.` : t`Waiting for order book...`}
							</div>
						)}
					</div>

					<div
						data-slot="orderbook-spread"
						className="shrink-0 px-2 py-1.5 border-y border-stroke-weak flex items-center justify-between text-xs text-fg"
					>
						<span>{t`Spread`}</span>
						<span className="tabular-nums font-medium text-fg-muted">
							{`${formatNumber(spread, 2)} (${formatNumber(spreadPct, 3)}%)`}
						</span>
					</div>

					<div className="flex-1 min-h-0 flex flex-col">
						{hasData &&
							bids.map((level) => (
								<OrderbookRow key={`bid-${level.price}`} level={level} side="bid" maxTotal={maxTotal} format={format} />
							))}
					</div>
				</div>
			</TabsContent>

			<TabsContent value="trades" className="flex-1 min-h-0 mt-0 pt-0 flex flex-col">
				<TradesPanel />
			</TabsContent>
		</Tabs>
	);
}
