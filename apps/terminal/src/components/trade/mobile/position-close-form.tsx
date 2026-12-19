import { Button, SegmentedControlItem, SegmentedControls } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { useState } from "react";
import { toast } from "sonner";
import { InfoRow, InfoRowGroup } from "@/components/ui/info-row";
import { NumberInput } from "@/components/ui/number-input";
import { PriceInput } from "@/components/ui/price-input";
import { Spinner } from "@/components/ui/spinner";
import { getMarketFeeRates } from "@/domain/market/fees";
import type { PerpLikeMarket } from "@/domain/market/model";
import { buildOrderPlan } from "@/domain/trade/order-intent";
import {
	CLOSE_PERCENTS,
	type ClosePercent,
	getAbsSize,
	getCloseEstimate,
	getCloseSize,
	getPositionSide,
	getValueTone,
	isFullClose,
	isSizeOverPosition,
	isValidCloseSize,
} from "@/domain/trade/position-view";
import { useFeeRates } from "@/hooks/trade/use-fee-rates";
import { useSubmitPlan } from "@/hooks/trade/use-submit-plan";
import { cn } from "@/lib/cn";
import { formatNumber, formatPercent, formatUSD } from "@/lib/format";
import type { Position } from "@/lib/hyperliquid";
import { buildClosePositionDescription } from "@/lib/trade/close-toast";
import { isPositive, toFixed, toNumber } from "@/lib/trade/numbers";
import { useMarketOrderSlippageBps } from "@/stores/use-global-settings-store";
import { ListGroup } from "./list/list-group";

type CloseMode = "market" | "limit";

const TONE_CLASSES = { up: "text-market-up", down: "text-market-down" } as const;

interface Props {
	position: Position;
	market: PerpLikeMarket;
	markPx: string | undefined;
	preset: ClosePercent;
	onDone: (fullyClosed: boolean) => void;
}

export function PositionCloseForm({ position, market, markPx, preset, onDone }: Props) {
	const slippageBps = useMarketOrderSlippageBps();
	const { takerRate, makerRate } = getMarketFeeRates(useFeeRates(market.kind), market);
	const { submitPlan, isSubmitting } = useSubmitPlan();
	const [mode, setMode] = useState<CloseMode>("market");
	const [size, setSize] = useState(() => getCloseSize(position.szi, preset, market.szDecimals));
	const [limitPrice, setLimitPrice] = useState(() => toFixed(markPx ?? position.entryPx, market.priceDecimals));
	const [error, setError] = useState<string | null>(null);

	const isLong = getPositionSide(position.szi) === "long";
	const absSize = getAbsSize(position.szi);
	const base = market.shortName;
	const exitPx = mode === "market" ? markPx : limitPrice;
	const estimate = getCloseEstimate({
		szi: position.szi,
		entryPx: position.entryPx,
		marginUsed: position.marginUsed,
		exitPx,
		size,
		feeRate: mode === "market" ? takerRate : makerRate,
	});
	const pnlTone = getValueTone(estimate?.pnl);
	const activePercent = CLOSE_PERCENTS.find((p) => getCloseSize(position.szi, p, market.szDecimals) === size);
	const sizeValid = isValidCloseSize(position.szi, size);
	const isSizeOverMax = isSizeOverPosition(position.szi, size);
	const canSubmit = sizeValid && isPositive(toNumber(exitPx)) && !isSubmitting;

	function handleModeChange(value: string) {
		setMode(value === "limit" ? "limit" : "market");
		setError(null);
	}

	async function handleSubmit() {
		if (!canSubmit || !exitPx) return;
		setError(null);

		const plan =
			mode === "market"
				? buildOrderPlan({ kind: "marketClose", market, size, isLong, markPx: exitPx, slippageBps })
				: buildOrderPlan({ kind: "limitClose", market, size, isLong, price: exitPx });

		const result = await submitPlan(plan);
		if (!result.ok) {
			const fallback = mode === "market" ? t`Failed to close position` : t`Failed to place limit close order`;
			const message = result.error || fallback;
			setError(message);
			toast.error(message);
			return;
		}

		if (mode === "market") {
			const title = isFullClose(position.szi, size)
				? t`Position closed — ${position.coin}`
				: t`Position reduced — ${position.coin}`;
			toast.success(title, {
				description: buildClosePositionDescription({
					size,
					szDecimals: market.szDecimals,
					coin: position.coin,
					unrealizedPnl: toNumber(estimate?.pnl) ?? 0,
					roe: toNumber(estimate?.roe) ?? 0,
				}),
			});
		} else {
			toast.success(t`Limit close order placed — ${position.coin}`);
		}
		onDone(mode === "market" && isFullClose(position.szi, size));
	}

	return (
		<>
			<div className="flex flex-col overflow-y-auto px-4 pt-2 pb-4">
				<SegmentedControls value={mode} onValueChange={handleModeChange} size="xs" fullWidth>
					<SegmentedControlItem value="market">{t`Market`}</SegmentedControlItem>
					<SegmentedControlItem value="limit">{t`Limit`}</SegmentedControlItem>
				</SegmentedControls>
				{mode === "limit" && (
					<div className="mt-4">
						<PriceInput
							className="w-full"
							label={t`Limit price`}
							value={limitPrice}
							onChange={(e) => setLimitPrice(e.target.value)}
							onMidClick={setLimitPrice}
							midPrice={toNumber(markPx)}
							priceDecimals={market.priceDecimals}
							maxAllowedDecimals={market.priceDecimals}
							placeholder="0.00"
						/>
					</div>
				)}
				<div className="mt-4">
					<NumberInput
						className="w-full"
						label={t`Amount`}
						labelValue={t`Max ${formatNumber(absSize)} ${base}`}
						onLabelValueClick={() => setSize(getCloseSize(position.szi, 100, market.szDecimals))}
						value={size}
						onChange={(e) => setSize(e.target.value)}
						maxAllowedDecimals={market.szDecimals}
						suffix={<span className="text-xs text-fg-muted">{base}</span>}
						placeholder="0.00"
					/>
				</div>
				{isSizeOverMax && <p className="mt-1 text-2xs text-error">{t`Size exceeds position`}</p>}
				<div className="mt-2 flex gap-2">
					{CLOSE_PERCENTS.map((percent) => (
						<Button
							key={percent}
							variant="outline"
							intent="neutral"
							size="xs"
							aria-pressed={activePercent === percent}
							className={cn("flex-1 justify-center", activePercent === percent && "border-stroke-strong font-semibold")}
							onClick={() => setSize(getCloseSize(position.szi, percent, market.szDecimals))}
						>
							{percent}%
						</Button>
					))}
				</div>
				<ListGroup surface="sheet" className="mt-4">
					<InfoRowGroup className="tracking-normal">
						<InfoRow
							className="px-3 py-2"
							label={t`Est. price`}
							value={mode === "market" ? `~${formatNumber(exitPx, market.priceDecimals)}` : formatNumber(exitPx)}
						/>
						{mode === "market" && (
							<InfoRow className="px-3 py-2" label={t`Slippage`} value={t`Max ${slippageBps / 100}%`} />
						)}
						<InfoRow className="px-3 py-2" label={t`Est. fee`} value={formatUSD(estimate?.fee)} />
					</InfoRowGroup>
				</ListGroup>
			</div>
			<div className="border-t border-stroke-weak px-4 py-3">
				<div className="mb-2.5 flex items-center justify-between text-xs tabular-nums">
					<span className="text-fg-muted">{t`Est. PnL`}</span>
					<span className={cn("font-semibold", pnlTone && TONE_CLASSES[pnlTone])}>
						{formatUSD(estimate?.pnl, { signDisplay: "exceptZero", compact: false })}
						{estimate?.roe != null && ` (${formatPercent(estimate.roe, 1)})`}
					</span>
				</div>
				{error && <p className="mb-2 text-2xs text-error">{error}</p>}
				<Button
					variant="filled"
					intent="neutral"
					size="md"
					className="w-full justify-center"
					disabled={!canSubmit}
					onClick={handleSubmit}
					iconLeft={isSubmitting ? <Spinner className="size-3.5" /> : undefined}
				>
					{t`Close ${formatNumber(size || "0")} ${base}`}
				</Button>
			</div>
		</>
	);
}
