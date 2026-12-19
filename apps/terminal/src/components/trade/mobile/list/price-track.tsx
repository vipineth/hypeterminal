import type { ReactNode } from "react";
import { getPriceTrackLayout } from "@/domain/trade/position-risk";
import { cn } from "@/lib/cn";

type PinAnchor = "start" | "middle" | "end";
type PinKind = "liq" | "sl" | "entry" | "tp";

const ANCHOR_CLASSES: Record<PinAnchor, string> = {
	start: "items-start",
	middle: "-translate-x-1/2 items-center",
	end: "-translate-x-full items-end",
};

const TICK_CLASSES: Record<PinKind, string> = {
	liq: "bg-market-down",
	sl: "bg-fg-muted",
	entry: "bg-fg-muted",
	tp: "bg-market-up",
};

const BAND_CLASSES = { gain: "bg-market-up", loss: "bg-market-down" };

export interface PriceTrackPin {
	price: string;
	label: ReactNode;
}

interface Props {
	liq: PriceTrackPin;
	entry: PriceTrackPin;
	mark: PriceTrackPin;
	tp?: PriceTrackPin;
	sl?: PriceTrackPin;
	className?: string;
}

interface PinProps {
	at: number;
	kind: PinKind;
	anchor?: PinAnchor;
	label: ReactNode;
}

function Pin({ at, kind, anchor = "middle", label }: PinProps) {
	return (
		<div className={cn("absolute top-5 flex flex-col gap-1", ANCHOR_CLASSES[anchor])} style={{ left: `${at}%` }}>
			<i className={cn("block h-4 w-0.5 rounded-full", TICK_CLASSES[kind])} />
			<span className="whitespace-nowrap text-3xs tabular-nums text-fg-muted">{label}</span>
		</div>
	);
}

export function PriceTrack({ liq, entry, mark, tp, sl, className }: Props) {
	const layout = getPriceTrackLayout({
		liqPx: liq.price,
		entryPx: entry.price,
		markPx: mark.price,
		endPx: tp?.price,
		slPx: sl?.price,
	});
	if (!layout) return null;

	return (
		<div className={cn("relative mx-1.5 h-14.5", className)}>
			<div className="absolute inset-x-0 top-6.5 h-1 rounded-full bg-fill-press" />
			<div
				className={cn("absolute top-6.5 h-1 rounded-full", BAND_CLASSES[layout.band.tone])}
				style={{ left: `${layout.band.left}%`, width: `${layout.band.width}%` }}
			/>
			<Pin at={0} kind="liq" anchor="start" label={liq.label} />
			{sl && layout.sl !== null && <Pin at={layout.sl} kind="sl" label={sl.label} />}
			<Pin at={layout.entry} kind="entry" label={entry.label} />
			{tp && <Pin at={100} kind="tp" anchor="end" label={tp.label} />}
			<div
				className="absolute top-0 flex -translate-x-1/2 flex-col-reverse items-center gap-px"
				style={{ left: `${layout.mark}%` }}
			>
				<i className="mt-0.75 block size-2.5 rounded-full border-2 border-overlay bg-fg" />
				<span className="whitespace-nowrap text-3xs font-semibold tabular-nums text-fg">{mark.label}</span>
			</div>
		</div>
	);
}
