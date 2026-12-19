import { Avatar } from "@hypeterminal/ui";
import { cn } from "@/lib/cn";
import { useMarkets } from "@/lib/hyperliquid";
import { labelOutcome } from "@/lib/trade/outcome-label";

type CoinAvatarSide = "long" | "short";
type CoinAvatarRing = "surface" | "overlay" | "background";

const SIDE_CLASSES: Record<CoinAvatarSide, { dot: string; arrow: string }> = {
	long: { dot: "bg-market-up", arrow: "" },
	short: { dot: "bg-market-down", arrow: "rotate-180" },
};

const RING_CLASSES: Record<CoinAvatarRing, string> = {
	surface: "border-surface",
	overlay: "border-overlay",
	background: "border-background",
};

interface Props {
	coin: string;
	label?: string;
	iconUrl?: string;
	side?: CoinAvatarSide;
	ring?: CoinAvatarRing;
	className?: string;
}

export function CoinAvatar({ coin, label, iconUrl, side, ring = "surface", className }: Props) {
	const markets = useMarkets();
	const market = markets.getMarket(coin);
	const outcomeTitle = market?.kind === "outcome" ? labelOutcome(market).title : undefined;
	const listing = market?.kind === "outcome" ? undefined : market;
	const token = market ? undefined : markets.getToken(coin);
	const name = label ?? outcomeTitle ?? listing?.shortName ?? token?.displayName ?? coin;
	const src = iconUrl ?? listing?.iconUrl ?? token?.iconUrl;

	return (
		<span className={cn("relative inline-flex shrink-0", className)}>
			<Avatar
				size="sm"
				className="size-7 [&_img]:bg-white"
				src={src}
				alt={name}
				initials={name.slice(0, 1).toUpperCase()}
			/>
			{side && (
				<span
					aria-hidden
					className={cn(
						"absolute -right-0.75 -bottom-0.75 flex size-3.25 items-center justify-center rounded-full border-2",
						SIDE_CLASSES[side].dot,
						RING_CLASSES[ring],
					)}
				>
					<svg
						aria-hidden="true"
						viewBox="0 0 8 8"
						className={cn("size-1.75 text-fg-inverse", SIDE_CLASSES[side].arrow)}
					>
						<path
							d="M4 6.5V1.5M1.75 3.75 4 1.5l2.25 2.25"
							stroke="currentColor"
							strokeWidth="1.5"
							fill="none"
							strokeLinecap="round"
							strokeLinejoin="round"
						/>
					</svg>
				</span>
			)}
		</span>
	);
}
