import { ButtonIcon } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { XIcon } from "@phosphor-icons/react";
import { Spinner } from "@/components/ui/spinner";
import { getCoinAssetId, getCoinDecimals } from "@/domain/market/model";
import { parseOutcomeCoin } from "@/domain/market/outcome-coin";
import { useMarkets } from "@/lib/hyperliquid";
import {
	getActivityRowName,
	getOpenOrderSubtitle,
	getOrderPositionSide,
	getOrderTitleMeta,
} from "@/lib/trade/activity-rows";
import type { OpenOrder } from "@/lib/trade/open-orders";
import { useExchangeScope } from "@/providers/exchange-scope";
import { useGlobalSettingsActions } from "@/stores/use-global-settings-store";
import { useMarketActions } from "@/stores/use-market-store";
import { useOrderEntryActions } from "@/stores/use-order-entry-store";
import { CoinAvatar } from "./list/coin-avatar";
import { ListRow } from "./list/list-row";

interface Props {
	order: OpenOrder;
	isCancelling: boolean;
	onCancel: () => void;
}

export function OpenOrderRow({ order, isCancelling, onCancel }: Props) {
	const { scope } = useExchangeScope();
	const { setSelectedMarket } = useMarketActions();
	const { setMobileMarketOpen } = useGlobalSettingsActions();
	const { setSide } = useOrderEntryActions();
	const markets = useMarkets();
	const market = markets.getMarket(order.coin);
	const name = getActivityRowName(order.coin, market);

	function handleSelectMarket() {
		setSelectedMarket(scope, order.coin);
		setSide(order.side === "B" ? "buy" : "sell");
		setMobileMarketOpen(true);
	}

	return (
		<ListRow
			leading={<CoinAvatar coin={order.coin} side={getOrderPositionSide(order.side)} />}
			title={name}
			titleMeta={getOrderTitleMeta(order.orderType, order.side)}
			subtitle={getOpenOrderSubtitle(order, market, getCoinDecimals(markets, order.coin))}
			onClick={parseOutcomeCoin(order.coin) ? undefined : handleSelectMarket}
			aria-label={t`Open ${name} market`}
			trailing={
				<ButtonIcon
					variant="ghost"
					intent="error"
					size="sm"
					className="-mr-2"
					aria-label={t`Cancel ${name} order`}
					disabled={isCancelling || getCoinAssetId(markets, order.coin) === undefined}
					onClick={onCancel}
				>
					{isCancelling ? <Spinner className="size-3.5" /> : <XIcon className="size-4" />}
				</ButtonIcon>
			}
		/>
	);
}
