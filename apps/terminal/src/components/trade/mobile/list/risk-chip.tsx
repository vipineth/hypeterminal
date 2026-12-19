import { t } from "@lingui/core/macro";
import Big from "big.js";
import { getPositionRisk, type PositionRiskLevel } from "@/domain/trade/position-risk";
import { cn } from "@/lib/cn";
import type { Numeric } from "@/lib/trade/numbers";

const LEVEL_CLASSES: Record<Exclude<PositionRiskLevel, "none">, string> = {
	warn: "text-warning bg-warning-soft",
	hot: "text-error bg-error-soft",
};

interface Props {
	markPx: Numeric;
	liquidationPx: Numeric;
	className?: string;
}

export function RiskChip({ markPx, liquidationPx, className }: Props) {
	const risk = getPositionRisk(markPx, liquidationPx);
	if (!risk || risk.level === "none") return null;
	const percent = Big(risk.liqDistancePercent).toFixed(0, Big.roundDown);

	return (
		<span
			className={cn(
				"inline-flex items-center rounded-full px-1.5 text-3xs font-semibold tabular-nums",
				LEVEL_CLASSES[risk.level],
				className,
			)}
		>
			{t`Liq ${percent}% away`}
		</span>
	);
}
