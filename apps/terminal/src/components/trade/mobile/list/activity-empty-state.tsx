import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import type { ReactNode } from "react";
import type { ActivityFilter } from "@/domain/trade/activity-filter";
import { getFilterLabel } from "./activity-filter-bar";

interface Props {
	message: string;
	filteredMessage: (venue: string) => string;
	filter: ActivityFilter;
	onFilterChange?: (next: ActivityFilter) => void;
	children?: ReactNode;
}

export function ActivityEmptyState({ message, filteredMessage, filter, onFilterChange, children }: Props) {
	const isFiltered = filter !== "all" && !!onFilterChange;

	return (
		<div className="flex flex-col items-center gap-2 px-4 py-10 text-center">
			<p className="text-xs text-fg-muted text-pretty">
				{isFiltered ? filteredMessage(getFilterLabel(filter)) : message}
			</p>
			{isFiltered ? (
				<Button variant="link" intent="brand" size="xs" className="px-0" onClick={() => onFilterChange?.("all")}>
					{t`Show all`}
				</Button>
			) : (
				children
			)}
		</div>
	);
}
