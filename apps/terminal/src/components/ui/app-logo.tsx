import { APP_NAME } from "@/config/app";
import { cn } from "@/lib/cn";

interface Props {
	size?: number;
	className?: string;
}

export function AppLogo({ size = 20, className }: Props) {
	return (
		<svg
			width={size}
			height={size}
			viewBox="0 0 24 24"
			fill="none"
			role="img"
			aria-label={APP_NAME}
			className={cn("block shrink-0", className)}
		>
			<rect width="24" height="24" rx="6" className="fill-brand" />
			<path
				d="M6.5 8 10.5 12l-4 4"
				className="stroke-fg-inverse"
				strokeWidth="2.25"
				strokeLinecap="round"
				strokeLinejoin="round"
			/>
			<path d="M15.5 5.75v12.5" className="stroke-fg-inverse" strokeWidth="1.5" strokeLinecap="round" />
			<rect x="13.25" y="8.5" width="4.5" height="7" rx="1" className="fill-fg-inverse" />
		</svg>
	);
}
