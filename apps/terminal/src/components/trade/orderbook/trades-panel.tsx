import { t } from "@lingui/core/macro";
import { ArrowSquareOutIcon, ArrowsLeftRightIcon } from "@phosphor-icons/react";
import { memo, useMemo } from "react";
import { getBaseQuoteFromPairName } from "@/domain/market";
import { cn } from "@/lib/cn";
import { getExplorerTxUrl, useSelectedMarketInfo, useSubscription } from "@/lib/hyperliquid";
import { formatTradeTime, getTradeKey, type RawTrade } from "@/lib/trade/trades";
import { useGlobalSettings, useGlobalSettingsActions } from "@/stores/use-global-settings-store";
import { type MarketFormatters, useMarketFormatters } from "./use-market-formatters";

interface Props {
	trade: RawTrade;
	format: MarketFormatters;
	showInQuote: boolean;
}

const TradeRow = memo(function TradeRow({ trade, format, showInQuote }: Props) {
	const price = Number(trade.px);
	const size = Number(trade.sz);
	const isBuy = trade.side === "B";
	const sizeDisplay = format.size(showInQuote ? price * size : size);

	return (
		<a
			href={getExplorerTxUrl(trade.hash)}
			target="_blank"
			rel="noopener noreferrer"
			className={cn(
				"grid grid-cols-3 gap-2 text-xs tabular-nums py-0.5 hover:bg-fill-hover group",
				isBuy ? "trade-row-buy" : "trade-row-sell",
			)}
		>
			<div className="text-fg flex items-center gap-1">
				{formatTradeTime(trade.time)}
				<ArrowSquareOutIcon className="size-2.5 opacity-100 hover:opacity-80" aria-hidden="true" />
			</div>
			<div className={cn("text-right font-medium", isBuy ? "text-success" : "text-error")}>{format.price(price)}</div>
			<div className="text-right text-fg">{sizeDisplay}</div>
		</a>
	);
});

export function TradesPanel() {
	const { data: selectedMarket } = useSelectedMarketInfo();
	const subscriptionCoin = selectedMarket?.name ?? "";
	const params = useMemo(() => ({ coin: subscriptionCoin }), [subscriptionCoin]);
	const {
		data: trades,
		status,
		error,
	} = useSubscription("trades", params, {
		enabled: !!selectedMarket && !!subscriptionCoin,
	});
	const { showOrderbookInQuote, numberFormatLocale } = useGlobalSettings();
	const { setShowOrderbookInQuote } = useGlobalSettingsActions();

	const { baseToken, quoteToken } = useMemo(() => {
		if (!selectedMarket) return { baseToken: "", quoteToken: "" };
		return getBaseQuoteFromPairName(selectedMarket.pairName, selectedMarket.kind);
	}, [selectedMarket]);

	const szDecimals = selectedMarket?.szDecimals ?? 4;
	const priceDecimals = selectedMarket?.priceDecimals ?? 2;
	const format = useMarketFormatters(numberFormatLocale, priceDecimals, showOrderbookInQuote ? 2 : szDecimals);
	const displayAsset = showOrderbookInQuote ? quoteToken : baseToken;
	const toggleAssetDisplay = () => setShowOrderbookInQuote(!showOrderbookInQuote);

	return (
		<div className="flex-1 min-h-0 flex flex-col">
			<div className="grid grid-cols-3 gap-2 px-2 py-1 h-9 items-center text-xs text-fg uppercase tracking-wider border-b border-stroke-weak/40">
				<div>{t`Time`}</div>
				<div className="text-right">{t`Price`}</div>
				<button
					type="button"
					onClick={toggleAssetDisplay}
					className="text-right hover:text-fg transition-colors inline-flex h-full items-center justify-end gap-0.5"
				>
					{t`Size`}
					<span className="text-fg">({displayAsset})</span>
					<ArrowsLeftRightIcon className="size-2 opacity-40" />
				</button>
			</div>

			{status === "error" ? (
				<div className="flex-1 flex items-center justify-center px-2 py-6 text-xs text-fg">
					{error instanceof Error ? error.message : t`Failed to load trades.`}
				</div>
			) : !trades?.length ? (
				<div className="flex-1 flex items-center justify-center px-2 py-6 text-xs text-fg">
					{t`Waiting for trades...`}
				</div>
			) : (
				<div className="flex-1 min-h-0 overflow-y-auto">
					<div className="px-2 py-1 space-y-px">
						{trades.map((trade) => (
							<TradeRow
								key={getTradeKey(trade.hash, trade.tid)}
								trade={trade}
								format={format}
								showInQuote={showOrderbookInQuote}
							/>
						))}
					</div>
				</div>
			)}
		</div>
	);
}
