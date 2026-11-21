import { Avatar } from "@hypeterminal/ui";
import type { ReactNode } from "react";
import { cn } from "@/lib/cn";
import type { Market, SpotToken } from "@/lib/hyperliquid/markets";
import { useMarkets } from "@/lib/hyperliquid/markets/use-markets";
import { formatOutcomeName, labelOutcome } from "@/lib/trade/outcome-label";
import { OutcomeAssetDisplay } from "./outcome-asset-display";

interface Props {
	coin: string;
	iconUrl?: string;
	variant?: "short" | "full";
	subtitle?: ReactNode;
	hideIcon?: boolean;
	hideName?: boolean;
	className?: string;
	iconClassName?: string;
	nameClassName?: string;
	subtitleClassName?: string;
}

function resolveName(
	market: Market | undefined,
	token: SpotToken | undefined,
	coin: string,
	variant: "short" | "full" | undefined,
): string {
	if (market?.kind === "outcome") {
		const { title, side } = labelOutcome(market);
		return formatOutcomeName(title, side);
	}
	if (market) {
		if (variant === "full") return market.pairName;
		if (variant === "short") return market.shortName;
		return market.kind === "spot" ? market.pairName : market.shortName;
	}
	if (token) return token.displayName;
	return coin;
}

function resolveIconUrl(market: Market | undefined, token: SpotToken | undefined): string | undefined {
	if (market?.kind === "outcome") return undefined;
	return market?.iconUrl ?? token?.iconUrl;
}

function getFallbackText(name: string): string {
	return name.slice(0, 2).toUpperCase();
}

export function AssetDisplay({
	coin,
	iconUrl: iconUrlOverride,
	variant,
	subtitle,
	hideIcon = false,
	hideName = false,
	className,
	iconClassName,
	nameClassName,
	subtitleClassName,
}: Props) {
	const markets = useMarkets();
	const market = markets.getMarket(coin);
	const token = !market ? markets.getToken(coin) : undefined;

	const showIcon = !hideIcon;
	const showName = !hideName;

	if (market?.kind === "outcome" && showIcon && showName) {
		const { title, side, context, time } = labelOutcome(market);
		return (
			<OutcomeAssetDisplay
				label={title}
				side={side}
				context={context}
				time={time}
				settled={false}
				className={className}
				nameClassName={nameClassName}
				subtitleClassName={subtitleClassName}
			/>
		);
	}

	const name = resolveName(market, token, coin, variant);
	const iconUrl = iconUrlOverride ?? resolveIconUrl(market, token);
	const fallbackText = getFallbackText(name);

	const icon = (
		<Avatar className={cn("size-4", iconClassName)} size="sm" src={iconUrl} alt={name} initials={fallbackText} />
	);

	if (showIcon && !showName) {
		return (
			<span className={cn("inline-flex shrink-0 items-center justify-center leading-none", className)}>{icon}</span>
		);
	}

	if (!showIcon && showName) {
		return <span className={cn(nameClassName, className)}>{name}</span>;
	}

	if (!showIcon && !showName) {
		return null;
	}

	return (
		<span className={cn("inline-flex items-center gap-1", className)}>
			{icon}
			{subtitle ? (
				<span className="flex flex-col items-start">
					<span className={nameClassName}>{name}</span>
					<span className={subtitleClassName}>{subtitle}</span>
				</span>
			) : (
				<span className={nameClassName}>{name}</span>
			)}
		</span>
	);
}
