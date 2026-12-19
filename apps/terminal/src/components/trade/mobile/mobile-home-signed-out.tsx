import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { useState } from "react";
import { AppLogo } from "@/components/ui/app-logo";
import { getTopMovers } from "@/domain/market/top-movers";
import { getValueTone } from "@/domain/trade/position-view";
import { cn } from "@/lib/cn";
import { formatPercent, formatPrice, formatUSD } from "@/lib/format";
import { useMarketsInfo } from "@/lib/hyperliquid";
import type { UnifiedMarketInfo } from "@/lib/hyperliquid/hooks/useMarketsInfo";
import { useExchangeScope } from "@/providers/exchange-scope";
import { useGlobalSettingsActions } from "@/stores/use-global-settings-store";
import { useMarketActions } from "@/stores/use-market-store";
import { WalletModal } from "../components/wallet-modal";
import { CoinAvatar } from "./list/coin-avatar";
import { ListGroup } from "./list/list-group";
import { ListRow } from "./list/list-row";
import { MobileBottomNavSpacer } from "./mobile-bottom-nav";

const TOP_MOVERS_COUNT = 5;

const SCOPE_DOT_CLASSES: Record<UnifiedMarketInfo["kind"], string> = {
	perp: "bg-scope-perp",
	spot: "bg-scope-spot",
	builderPerp: "bg-scope-builders",
};

function getScopeLabel(market: UnifiedMarketInfo): string {
	if (market.kind === "spot") return t`Spot`;
	if (market.kind === "builderPerp") return market.dex.name;
	return t`Perp`;
}

export function MobileHomeSignedOut() {
	const [walletOpen, setWalletOpen] = useState(false);
	const { markets } = useMarketsInfo();
	const { scope } = useExchangeScope();
	const { setSelectedMarket } = useMarketActions();
	const { setMobileActiveTab, setMobileMarketOpen } = useGlobalSettingsActions();
	const movers = getTopMovers(markets, TOP_MOVERS_COUNT);

	function openMarket(name: string) {
		setSelectedMarket(scope, name);
		setMobileMarketOpen(true);
	}

	function showMarkets() {
		setMobileActiveTab("markets");
	}

	return (
		<div className="flex h-full min-h-0 flex-col bg-sunken">
			<div className="min-h-0 flex-1 overflow-y-auto pb-4">
				<div className="flex flex-col items-center px-4 pt-7 pb-2 text-center">
					<AppLogo size={40} />
					<h2 className="mt-4 text-sm font-semibold text-fg">{t`Trade perps, spot and HIP-3 markets`}</h2>
					<p className="mt-1 max-w-70 text-2xs text-fg-muted">
						{t`Connect a wallet to see equity, positions and balances on every venue in one place.`}
					</p>
					<Button variant="filled" intent="brand" size="md" className="mt-4 w-full" onClick={() => setWalletOpen(true)}>
						{t`Connect wallet`}
					</Button>
					<Button variant="outline" intent="neutral" size="md" className="mt-2 w-full" onClick={showMarkets}>
						{t`Explore markets`}
					</Button>
				</div>

				{movers.length > 0 && (
					<>
						<ListGroup label={t`Top movers`} labelTrailing={t`24h`} labelClassName="pt-6">
							{movers.map(({ market, changePercent }) => (
								<ListRow
									key={market.name}
									leading={<CoinAvatar coin={market.name} />}
									title={market.kind === "spot" ? market.pairName : market.name}
									subtitle={
										<span className="inline-flex items-center gap-1">
											<span aria-hidden className={cn("size-1.5 rounded-full", SCOPE_DOT_CLASSES[market.kind])} />
											{getScopeLabel(market)} · {t`Vol ${formatUSD(market.dayNtlVlm, { compact: true })}`}
										</span>
									}
									value={formatPrice(market.markPx, { decimals: market.priceDecimals })}
									valueSub={formatPercent(changePercent / 100)}
									valueSubTone={getValueTone(changePercent / 100, 4)}
									onClick={() => openMarket(market.name)}
								/>
							))}
						</ListGroup>
						<div className="mt-3 pl-8">
							<button type="button" onClick={showMarkets} className="cursor-pointer text-2xs font-medium text-brand">
								{t`See all markets`}
							</button>
						</div>
					</>
				)}
			</div>
			<MobileBottomNavSpacer />
			<WalletModal open={walletOpen} onOpenChange={setWalletOpen} />
		</div>
	);
}
