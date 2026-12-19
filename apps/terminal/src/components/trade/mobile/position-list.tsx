import { t } from "@lingui/core/macro";
import { type ReactNode, useState } from "react";
import { useConnection } from "wagmi";
import { HL_ALL_DEXS } from "@/config/app";
import { getPositionSide, getValueTone } from "@/domain/trade/position-view";
import { formatPercent, formatUSD } from "@/lib/format";
import { type Position, useMarkets, useSubscription, useUserPositions } from "@/lib/hyperliquid";
import { getPositionSubtitle } from "@/lib/trade/activity-rows";
import { CoinAvatar } from "./list/coin-avatar";
import { ListGroup } from "./list/list-group";
import { ListRow } from "./list/list-row";
import { RiskChip } from "./list/risk-chip";
import { PositionSheet, type PositionSheetState } from "./position-sheet";

interface Props {
	positions: readonly Position[];
	label?: ReactNode;
	labelTrailing?: ReactNode;
	className?: string;
}

export function PositionList({ positions, label, labelTrailing, className }: Props) {
	const { isConnected } = useConnection();
	const markets = useMarkets();
	const { positions: allPositions, isLoading, hasError } = useUserPositions();
	const [sheet, setSheet] = useState<PositionSheetState>({ kind: "closed" });

	const sheetCoin = sheet.kind === "closed" ? null : sheet.coin;
	const sheetPosition = sheetCoin ? allPositions.find((p) => p.coin === sheetCoin) : undefined;
	if (sheetCoin && !sheetPosition && isConnected && !isLoading && !hasError) {
		setSheet({ kind: "closed" });
	}

	const { data: allMidsEvent } = useSubscription(
		"allMids",
		{ dex: HL_ALL_DEXS },
		{ enabled: isConnected && positions.length > 0 },
	);
	const mids = allMidsEvent?.mids;

	return (
		<>
			<ListGroup label={label} labelTrailing={labelTrailing} className={className}>
				{positions.map((p) => (
					<ListRow
						key={p.coin}
						leading={<CoinAvatar coin={p.coin} side={getPositionSide(p.szi)} />}
						title={p.coin}
						titleMeta={`${p.leverage.value}x`}
						badge={<RiskChip markPx={mids?.[p.coin]} liquidationPx={p.liquidationPx} />}
						subtitle={getPositionSubtitle(p, markets.getMarket(p.coin))}
						value={formatUSD(p.unrealizedPnl, { signDisplay: "exceptZero" })}
						valueTone={getValueTone(p.unrealizedPnl)}
						valueSub={formatPercent(p.returnOnEquity, 1)}
						valueSubTone={getValueTone(p.returnOnEquity, 3)}
						onClick={() => setSheet({ kind: "detail", coin: p.coin })}
						aria-label={t`Open ${p.coin} position`}
					/>
				))}
			</ListGroup>
			<PositionSheet
				state={sheet}
				position={sheetPosition}
				markPx={sheetCoin ? mids?.[sheetCoin] : undefined}
				onStateChange={setSheet}
			/>
		</>
	);
}
