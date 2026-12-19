import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { InfoRow, InfoRowGroup } from "@/components/ui/info-row";
import { FALLBACK_VALUE_PLACEHOLDER } from "@/config/app";
import { getAbsSize, getFundingPaid, getValueTone } from "@/domain/trade/position-view";
import { cn } from "@/lib/cn";
import { formatNumber, formatPercent, formatUSD } from "@/lib/format";
import type { Position } from "@/lib/hyperliquid";
import type { TpSlOrderInfo } from "@/lib/trade/open-orders";
import { ListGroup } from "./list/list-group";
import { PriceTrack } from "./list/price-track";

const TONE_CLASSES = { up: "text-market-up", down: "text-market-down" } as const;

interface Props {
	position: Position;
	priceDecimals: number | undefined;
	baseSymbol: string;
	markPx: string | undefined;
	tpSl: TpSlOrderInfo | undefined;
	canTrade: boolean;
	onTpSl: () => void;
	onReduce: () => void;
	onClose: () => void;
}

export function PositionDetail({
	position,
	priceDecimals,
	baseSymbol,
	markPx,
	tpSl,
	canTrade,
	onTpSl,
	onReduce,
	onClose,
}: Props) {
	const pnlTone = getValueTone(position.unrealizedPnl);
	const fundingPaid = getFundingPaid(position.cumFunding.sinceOpen);
	const fundingTone = getValueTone(fundingPaid);
	const tpText = tpSl?.tpPrice ? formatNumber(tpSl.tpPrice, priceDecimals) : FALLBACK_VALUE_PLACEHOLDER;
	const slText = tpSl?.slPrice ? formatNumber(tpSl.slPrice, priceDecimals) : FALLBACK_VALUE_PLACEHOLDER;

	function formatPx(value: string | number) {
		return formatNumber(value, priceDecimals);
	}

	return (
		<>
			<div className="flex flex-col overflow-y-auto px-4 pb-4">
				<div className="flex flex-col gap-0.5 pt-2">
					<span className="text-2xs text-fg-muted">{t`Unrealized PnL`}</span>
					<span className={cn("text-lg font-semibold tabular-nums", pnlTone ? TONE_CLASSES[pnlTone] : "text-fg")}>
						{formatUSD(position.unrealizedPnl, { signDisplay: "exceptZero", compact: false })}
					</span>
					<span className={cn("text-2xs font-medium tabular-nums", pnlTone ? TONE_CLASSES[pnlTone] : "text-fg-muted")}>
						{t`${formatPercent(position.returnOnEquity, 1)} ROE`}
					</span>
				</div>
				{position.liquidationPx && markPx && (
					<PriceTrack
						className="mt-4"
						liq={{ price: position.liquidationPx, label: t`Liq ${formatPx(position.liquidationPx)}` }}
						entry={{ price: position.entryPx, label: t`Entry ${formatPx(position.entryPx)}` }}
						mark={{ price: markPx, label: t`Mark ${formatPx(markPx)}` }}
						tp={tpSl?.tpPrice ? { price: String(tpSl.tpPrice), label: t`TP ${formatPx(tpSl.tpPrice)}` } : undefined}
						sl={tpSl?.slPrice ? { price: String(tpSl.slPrice), label: t`SL ${formatPx(tpSl.slPrice)}` } : undefined}
					/>
				)}
				<ListGroup surface="sheet" className="mt-3">
					<InfoRowGroup className="tracking-normal">
						<InfoRow
							className="px-3 py-2"
							label={t`Size`}
							value={`${formatNumber(getAbsSize(position.szi))} ${baseSymbol}`}
						/>
						<InfoRow
							className="px-3 py-2"
							label={t`Value`}
							value={formatUSD(position.positionValue, { compact: false })}
						/>
						<InfoRow
							className="px-3 py-2"
							label={t`Margin`}
							value={formatUSD(position.marginUsed, { compact: false })}
						/>
						<InfoRow
							className="px-3 py-2"
							label={t`Funding`}
							value={formatUSD(fundingPaid, { signDisplay: "exceptZero" })}
							valueClassName={cn(fundingTone && TONE_CLASSES[fundingTone])}
						/>
						<InfoRow className="px-3 py-2" label={t`TP / SL`} value={`${tpText} / ${slText}`} />
					</InfoRowGroup>
				</ListGroup>
			</div>
			<div className="flex gap-2 border-t border-stroke-weak px-4 py-3">
				<Button
					variant="outline"
					intent="neutral"
					size="md"
					className="flex-1 justify-center"
					disabled={!canTrade}
					onClick={onTpSl}
				>
					{t`TP/SL`}
				</Button>
				<Button
					variant="outline"
					intent="neutral"
					size="md"
					className="flex-1 justify-center"
					disabled={!canTrade}
					onClick={onReduce}
				>
					{t`Reduce`}
				</Button>
				<Button
					variant="filled"
					intent="neutral"
					size="md"
					className="flex-[1.6] justify-center"
					disabled={!canTrade}
					onClick={onClose}
				>
					{t`Close position`}
				</Button>
			</div>
		</>
	);
}
