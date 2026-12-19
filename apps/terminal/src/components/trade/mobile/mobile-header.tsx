import { ButtonIcon } from "@hypeterminal/ui";
import { GearIcon } from "@phosphor-icons/react";
import { AppLogo } from "@/components/ui/app-logo";
import { APP_NAME } from "@/config/app";
import { APP_HEADER_HEIGHT_CLASS } from "@/config/layout";
import { UI_TEXT } from "@/config/ui-text";
import { cn } from "@/lib/cn";
import { useSettingsDialogActions } from "@/stores/use-global-modal-store";
import { MobileAccountMenu } from "./mobile-account-menu";
import { MobileNavDrawer } from "./mobile-nav-drawer";

const TOP_NAV_TEXT = UI_TEXT.TOP_NAV;

interface Props {
	className?: string;
}

export function MobileHeader({ className }: Props) {
	const { open: openSettingsDialog } = useSettingsDialogActions();

	return (
		<header
			className={cn(
				"pt-[env(safe-area-inset-top)]",
				"sticky top-0 z-40 bg-surface/95 backdrop-blur-sm",
				"border-b border-stroke-weak/60",
				className,
			)}
		>
			<div className={cn(APP_HEADER_HEIGHT_CLASS, "px-2 flex items-center justify-between")}>
				<div className="flex min-w-0 flex-1 items-center gap-1">
					<MobileNavDrawer />
					<div className="@container flex min-w-0 flex-1 items-center gap-1.5">
						<AppLogo size={20} />
						<span className="hidden whitespace-nowrap text-sm font-semibold tracking-tight text-fg @[7.25rem]:inline">
							{APP_NAME}
						</span>
					</div>
				</div>

				<div className="flex shrink-0 items-center gap-0.5">
					<MobileAccountMenu />
					<ButtonIcon
						variant="ghost"
						intent="neutral"
						size="md"
						className="touch-target"
						aria-label={TOP_NAV_TEXT.SETTINGS_ARIA}
						onClick={openSettingsDialog}
					>
						<GearIcon className="size-4" />
					</ButtonIcon>
				</div>
			</div>
		</header>
	);
}
