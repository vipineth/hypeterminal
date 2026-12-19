import { cva, type VariantProps } from "class-variance-authority";
import * as React from "react";
import { DEFAULT_SIZE } from "./config";
import { cn } from "./utils";

const textLinkVariants = cva(
	[
		"inline-flex items-center cursor-pointer",
		"transition-opacity duration-150 motion-reduce:transition-none",
		"rounded-4",
		"focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-stroke-focus",
		"hover:opacity-80",
		"data-disabled:cursor-not-allowed data-disabled:text-fg-disabled data-disabled:pointer-events-none",
	],
	{
		variants: {
			size: {
				xxs: "text-2xs gap-0.5",
				xs: "text-xs gap-0.5",
				sm: "text-xs gap-1",
				md: "text-sm gap-1.5",
				lg: "text-base gap-2",
			},
			weight: {
				regular: "font-normal",
				strong: "font-semibold",
			},
			intent: {
				brand: "text-brand",
				neutral: "text-fg",
				error: "text-error",
			},
			underline: {
				true: "underline underline-offset-4",
				false: "",
			},
		},
		defaultVariants: {
			size: "sm",
			weight: "regular",
			intent: "brand",
			underline: false,
		},
	},
);

interface TextLinkProps extends React.ComponentPropsWithoutRef<"a">, VariantProps<typeof textLinkVariants> {
	disabled?: boolean;
	iconLeft?: React.ReactNode;
	iconRight?: React.ReactNode;
}

const TextLink = React.forwardRef<HTMLAnchorElement, TextLinkProps>(
	(
		{ className, size: sizeProp, weight, intent, underline, disabled, iconLeft, iconRight, children, ...props },
		ref,
	) => {
		const size = sizeProp ?? DEFAULT_SIZE;

		return (
			<a
				className={cn(textLinkVariants({ size, weight, intent, underline, className }))}
				ref={ref}
				{...props}
				data-disabled={disabled ? "" : undefined}
				aria-disabled={disabled || props["aria-disabled"]}
				tabIndex={disabled ? -1 : props.tabIndex}
				href={disabled ? undefined : props.href}
				role={disabled ? "link" : props.role}
				onClick={disabled ? undefined : props.onClick}
			>
				{iconLeft}
				{children}
				{iconRight}
			</a>
		);
	},
);
TextLink.displayName = "TextLink";

export type { TextLinkProps };
export { TextLink, textLinkVariants };
