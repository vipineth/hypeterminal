import { t } from "@lingui/core/macro";
import type { Venue } from "@/domain/trade/dex-transfer";
import { cn } from "@/lib/cn";

interface Props {
	venue: Venue;
	className?: string;
}

export function getVenueName(venue: Venue): string {
	if (venue.kind === "spot") return t`Spot`;
	if (venue.dex === "") return t`Perps`;
	return t`${venue.dex} dex`;
}

function getVenueMark(venue: Venue): { label: string; className: string } {
	if (venue.kind === "spot") return { label: "S", className: "bg-scope-spot" };
	if (venue.dex === "") return { label: "P", className: "bg-scope-perp" };
	return { label: venue.dex.slice(0, 3), className: "bg-scope-builders" };
}

export function MobileVenueAvatar({ venue, className }: Props) {
	const mark = getVenueMark(venue);

	return (
		<span
			aria-hidden
			className={cn(
				"flex size-7 shrink-0 items-center justify-center rounded-full text-3xs font-semibold text-fg-inverse",
				mark.className,
				className,
			)}
		>
			{mark.label}
		</span>
	);
}
