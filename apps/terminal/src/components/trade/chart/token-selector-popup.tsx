import { DrawerContent } from "@hypeterminal/ui";
import { PopoverContent } from "@/components/ui/popover";
import { cn } from "@/lib/cn";
import type { UnifiedMarketInfo } from "@/lib/hyperliquid";
import { TokenSelectorContent } from "./token-selector-content";
import { useTokenSelector } from "./use-token-selector";

const MARKET_SELECTOR_POPOVER_WIDTH = "w-[min(44rem,calc(100vw-1rem))]";

export type TokenSelectorPopupProps = {
	selectedMarket: UnifiedMarketInfo | undefined;
	onValueChange: (value: string) => void;
	open: boolean;
	onOpenChange: (open: boolean) => void;
	mobile?: boolean;
	headingId: string;
	contentId: string;
};

export function TokenSelectorPopup({
	selectedMarket,
	onValueChange,
	open,
	onOpenChange,
	mobile = false,
	headingId,
	contentId,
}: TokenSelectorPopupProps) {
	const selector = useTokenSelector({
		value: selectedMarket?.name ?? "",
		onValueChange,
		open,
		onOpenChange,
	});

	const content = (
		<TokenSelectorContent selectedMarket={selectedMarket} {...selector} headingId={headingId} mobile={mobile} />
	);

	if (mobile) {
		return (
			<DrawerContent id={contentId} aria-labelledby={headingId} keepMounted>
				{content}
			</DrawerContent>
		);
	}

	return (
		<PopoverContent
			id={contentId}
			className={cn(MARKET_SELECTOR_POPOVER_WIDTH, "p-0 border-stroke-weak bg-surface")}
			align="start"
			sideOffset={4}
			alignOffset={-2}
			collisionPadding={8}
			collisionAvoidance={{ fallbackAxisSide: "none" }}
			aria-labelledby={headingId}
			keepMounted
		>
			{content}
		</PopoverContent>
	);
}
