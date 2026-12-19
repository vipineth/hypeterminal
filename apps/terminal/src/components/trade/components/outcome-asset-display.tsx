import { Avatar } from "@hypeterminal/ui";
import type { OutcomeTime } from "@/domain/market/outcome-coin";
import { cn } from "@/lib/cn";
import { formatOutcomeName, formatOutcomeSubtitle } from "@/lib/trade/outcome-label";

interface Props {
	label: string;
	side: string | null;
	context: string | null;
	time: OutcomeTime | null;
	settled: boolean;
	className?: string;
	nameClassName?: string;
	subtitleClassName?: string;
}

export function OutcomeAssetDisplay({
	label,
	side,
	context,
	time,
	settled,
	className,
	nameClassName,
	subtitleClassName,
}: Props) {
	const fullName = formatOutcomeName(label, side);
	const subtitle = formatOutcomeSubtitle({ context, time, settled });
	return (
		<span className={cn("flex min-w-0 items-center gap-1", className)} title={`${fullName}\n${subtitle}`}>
			<Avatar className="size-4 shrink-0" size="sm" alt={label} initials={label.slice(0, 2).toUpperCase()} />
			<span className="flex min-w-0 flex-col items-start">
				<span className={cn("flex max-w-full", nameClassName)}>
					<span className="truncate">{label}</span>
					{side && <span className="shrink-0 whitespace-pre"> · {side}</span>}
				</span>
				<span className={cn("max-w-full truncate", subtitleClassName)}>{subtitle}</span>
			</span>
		</span>
	);
}
