import { useHyperliquid, useInfo } from "@hypeterminal/hl-react";
import { createContext, type ReactNode, useContext } from "react";
import { zeroAddress } from "viem";
import { useConnection } from "wagmi";
import { OUTCOMES_ENABLED } from "@/config/outcomes";
import { type OutcomesGate, resolveOutcomesGate } from "@/domain/outcomes/gate";

interface Props {
	children: ReactNode;
}

const OutcomesGateContext = createContext<OutcomesGate>({ status: "off" });

function LegalCheckGate({ children }: Props) {
	const { address } = useConnection();
	const { isTestnet } = useHyperliquid();
	const query = useInfo("legalCheck", { user: address ?? zeroAddress }, { enabled: !isTestnet });
	const gate = resolveOutcomesGate(OUTCOMES_ENABLED, isTestnet ? "testnet" : "mainnet", {
		status: query.status,
		fetchStatus: query.fetchStatus,
		restrictions: query.data?.restrictions,
	});

	return <OutcomesGateContext value={gate}>{children}</OutcomesGateContext>;
}

export function OutcomesGateProvider({ children }: Props) {
	if (!OUTCOMES_ENABLED) return children;
	return <LegalCheckGate>{children}</LegalCheckGate>;
}

export function useOutcomesGate(): OutcomesGate {
	return useContext(OutcomesGateContext);
}
