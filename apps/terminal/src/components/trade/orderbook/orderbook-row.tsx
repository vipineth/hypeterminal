import { memo } from "react";
import { cn } from "@/lib/cn";
import type { BookLevel } from "@/lib/trade/orderbook";
import { useOrderbookActions } from "@/stores/use-orderbook-actions-store";
import type { MarketFormatters } from "./use-market-formatters";

interface Props {
	level: BookLevel;
	side: "ask" | "bid";
	maxTotal: number;
	format: MarketFormatters;
}

function OrderbookRowComponent({ level, side, maxTotal, format }: Props) {
	const { setSelectedPrice } = useOrderbookActions();
	const depthPct = maxTotal > 0 ? (level.total / maxTotal) * 100 : 0;
	const isAsk = side === "ask";

	return (
		<button
			type="button"
			onClick={() => setSelectedPrice(level.price)}
			className="relative block w-full text-left hover:bg-fill-hover cursor-pointer group"
		>
			<span
				className={cn("absolute inset-y-0 pointer-events-none", isAsk ? "depth-bar-ask" : "depth-bar-bid")}
				style={{ width: `${depthPct}%`, [isAsk ? "right" : "left"]: 0, [isAsk ? "left" : "right"]: "auto" }}
			/>
			<span className="grid grid-cols-3 gap-1 text-2xs tabular-nums py-0.5 px-2 relative z-10">
				<span className={cn("text-left font-medium", isAsk ? "text-error" : "text-success")}>
					{format.price(level.price)}
				</span>
				<span className="text-right text-fg group-hover:text-fg">{format.size(level.size)}</span>
				<span className="text-right text-fg group-hover:text-fg">{format.size(level.total)}</span>
			</span>
		</button>
	);
}

function areEqual(prev: Props, next: Props): boolean {
	return (
		prev.side === next.side &&
		prev.maxTotal === next.maxTotal &&
		prev.format === next.format &&
		prev.level.price === next.level.price &&
		prev.level.size === next.level.size &&
		prev.level.total === next.level.total
	);
}

export const OrderbookRow = memo(OrderbookRowComponent, areEqual);
