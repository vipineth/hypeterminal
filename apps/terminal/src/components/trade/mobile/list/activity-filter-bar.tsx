import { Tag } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import type { ReactNode } from "react";
import { ACTIVITY_FILTERS, type ActivityFilter } from "@/domain/trade/activity-filter";
import { cn } from "@/lib/cn";

export function getFilterLabel(filter: ActivityFilter): string {
	switch (filter) {
		case "all":
			return t`All`;
		case "perp":
			return t`Perps`;
		case "spot":
			return t`Spot`;
		case "builders":
			return t`Builders`;
	}
}

interface Props {
	value: ActivityFilter;
	onChange: (next: ActivityFilter) => void;
	trailing?: ReactNode;
	className?: string;
}

export function ActivityFilterBar({ value, onChange, trailing, className }: Props) {
	return (
		<div className={cn("flex items-center justify-between gap-2 px-4 py-2", className)}>
			<div className="flex min-w-0 items-center gap-1.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
				{ACTIVITY_FILTERS.map((filter) => {
					const isActive = filter === value;
					return (
						<button
							key={filter}
							type="button"
							aria-pressed={isActive}
							onClick={() => onChange(filter)}
							className="shrink-0 rounded-16 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-stroke-focus"
						>
							<Tag
								variant="outline"
								size="xs"
								className={cn(
									"cursor-pointer whitespace-nowrap",
									isActive ? "border-transparent bg-fill font-medium text-fg-inverse" : "bg-background text-fg-muted",
								)}
							>
								{getFilterLabel(filter)}
							</Tag>
						</button>
					);
				})}
			</div>
			{trailing != null && <div className="flex shrink-0 items-center">{trailing}</div>}
		</div>
	);
}
