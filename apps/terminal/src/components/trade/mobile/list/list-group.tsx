import type { ReactNode } from "react";
import { cn } from "@/lib/cn";

type ListGroupSurface = "page" | "sheet";

const SURFACE_CLASSES: Record<ListGroupSurface, { list: string; label: string }> = {
	page: { list: "mx-4 bg-surface", label: "px-8" },
	sheet: { list: "bg-fill-weak", label: "px-1" },
};

interface Props {
	label?: ReactNode;
	labelTrailing?: ReactNode;
	surface?: ListGroupSurface;
	className?: string;
	labelClassName?: string;
	children: ReactNode;
}

export function ListGroup({ label, labelTrailing, surface = "page", className, labelClassName, children }: Props) {
	const classes = SURFACE_CLASSES[surface];
	const hasLabel = label != null || labelTrailing != null;

	return (
		<section className={className}>
			{hasLabel && (
				<div
					className={cn(
						"flex items-center justify-between gap-2 pt-4 pb-1.5 text-2xs text-fg-muted",
						classes.label,
						labelClassName,
					)}
				>
					<span className="min-w-0 truncate">{label}</span>
					{labelTrailing != null && <span className="shrink-0">{labelTrailing}</span>}
				</div>
			)}
			<div className={cn("overflow-hidden rounded-16", classes.list)}>{children}</div>
		</section>
	);
}
