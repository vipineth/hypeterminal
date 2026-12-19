import { useEffect } from "react";
import { createLazyComponent } from "@/lib/lazy";
import { useCommandMenuActions, useGlobalModalType } from "@/stores/use-global-modal-store";
import { CommandMenu } from "./command-menu";
import { LoadOnOpen } from "./lazy-modals";

const DepositModal = createLazyComponent(() => import("../tradebox/deposit-modal"), "DepositModal");
const GlobalSettingsModal = createLazyComponent(() => import("./global-settings-modal"), "GlobalSettingsModal");
const SpotSwapModal = createLazyComponent(() => import("./spot-swap-modal"), "SpotSwapModal");

export function GlobalModals() {
	const active = useGlobalModalType();
	const { open, close } = useCommandMenuActions();

	useEffect(() => {
		function handleKeyDown(event: KeyboardEvent) {
			if (event.key !== "k" || !(event.metaKey || event.ctrlKey)) return;
			event.preventDefault();
			if (event.repeat) return;
			if (active === "commandMenu") close();
			else if (!active) open();
		}

		window.addEventListener("keydown", handleKeyDown);
		return () => window.removeEventListener("keydown", handleKeyDown);
	}, [active, open, close]);

	return (
		<>
			<LoadOnOpen open={active === "deposit"}>
				<DepositModal />
			</LoadOnOpen>
			<LoadOnOpen open={active === "settings"}>
				<GlobalSettingsModal />
			</LoadOnOpen>
			<LoadOnOpen open={active === "swap"}>
				<SpotSwapModal />
			</LoadOnOpen>
			<CommandMenu />
		</>
	);
}
