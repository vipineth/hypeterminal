import { type ComponentProps, type ReactNode, Suspense, useState } from "react";
import { createLazyComponent } from "@/lib/lazy";

const WalletDialog = createLazyComponent(() => import("./wallet-modal"), "WalletModal");

export function LoadOnOpen({ open, children }: { open: boolean; children: ReactNode }) {
	const [hasOpened, setHasOpened] = useState(open);
	if (open && !hasOpened) setHasOpened(true);
	if (!open && !hasOpened) return null;
	return <Suspense fallback={null}>{children}</Suspense>;
}

export function WalletModal(props: ComponentProps<typeof WalletDialog>) {
	return (
		<LoadOnOpen open={props.open}>
			<WalletDialog {...props} />
		</LoadOnOpen>
	);
}
