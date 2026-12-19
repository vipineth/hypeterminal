import type { ReactNode } from "react";
import { cn } from "@/lib/cn";

type ListRowTone = "up" | "down";

const TONE_CLASSES: Record<ListRowTone, string> = {
	up: "text-market-up",
	down: "text-market-down",
};

interface Props {
	leading?: ReactNode;
	title: ReactNode;
	titleMeta?: ReactNode;
	badge?: ReactNode;
	subtitle?: ReactNode;
	value?: ReactNode;
	valueSub?: ReactNode;
	valueTone?: ListRowTone;
	valueSubTone?: ListRowTone;
	onClick?: () => void;
	accessory?: ReactNode;
	trailing?: ReactNode;
	"aria-label"?: string;
	className?: string;
}

export function ListRow({
	leading,
	title,
	titleMeta,
	badge,
	subtitle,
	value,
	valueSub,
	valueTone,
	valueSubTone,
	onClick,
	accessory,
	trailing,
	"aria-label": ariaLabel,
	className,
}: Props) {
	const hasTrail = value != null || valueSub != null;
	const bodyClassName = cn(
		"flex min-h-15 min-w-0 flex-1 items-center gap-3 py-2.5 pl-4 text-left",
		trailing != null ? "pr-2" : "pr-4",
	);

	const body = (
		<>
			{leading != null && <span className="shrink-0">{leading}</span>}
			<span className="flex min-w-0 flex-1 flex-col gap-0.5">
				<span className="flex items-center gap-1.5 whitespace-nowrap text-xs font-semibold text-fg">
					<span className="min-w-0 truncate">{title}</span>
					{titleMeta != null && <span className="text-2xs font-medium text-fg-muted">{titleMeta}</span>}
					{badge}
				</span>
				{subtitle != null && <span className="truncate text-2xs tabular-nums text-fg-muted">{subtitle}</span>}
			</span>
			{hasTrail && (
				<span className="flex shrink-0 flex-col items-end gap-0.5 text-right tabular-nums">
					{value != null && (
						<span className={cn("text-xs font-semibold", valueTone ? TONE_CLASSES[valueTone] : "text-fg")}>
							{value}
						</span>
					)}
					{valueSub != null && (
						<span className={cn("text-2xs", valueSubTone ? TONE_CLASSES[valueSubTone] : "text-fg-muted")}>
							{valueSub}
						</span>
					)}
				</span>
			)}
			{accessory != null && <span className="-mr-1 flex shrink-0 items-center">{accessory}</span>}
		</>
	);

	return (
		<div
			className={cn(
				"relative flex items-center",
				"not-first:before:absolute not-first:before:top-0 not-first:before:right-0 not-first:before:h-px not-first:before:bg-stroke-weak",
				leading != null ? "not-first:before:left-14" : "not-first:before:left-4",
				className,
			)}
		>
			{onClick ? (
				<button
					type="button"
					onClick={onClick}
					aria-label={ariaLabel}
					className={cn(
						bodyClassName,
						"cursor-pointer active:bg-fill-press focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-stroke-focus",
					)}
				>
					{body}
				</button>
			) : (
				<div className={bodyClassName}>{body}</div>
			)}
			{trailing != null && <div className="flex shrink-0 items-center pr-4">{trailing}</div>}
		</div>
	);
}
