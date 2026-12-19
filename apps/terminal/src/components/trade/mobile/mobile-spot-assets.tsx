import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { useState } from "react";
import { DEFAULT_QUOTE_TOKEN } from "@/config/app";
import { useBalances } from "@/hooks/trade/use-balances";
import { formatToken, formatUSD } from "@/lib/format";
import { useMarkets } from "@/lib/hyperliquid";
import { toSafeBig } from "@/lib/trade/numbers";
import { useSwapModalActions } from "@/stores/use-global-modal-store";
import { SendModal } from "../positions/send-modal";
import { CoinAvatar } from "./list/coin-avatar";
import { ListGroup } from "./list/list-group";
import { ListRow } from "./list/list-row";

const QUOTE_DISPLAY_DECIMALS = 2;

export function MobileSpotAssets() {
	const balances = useBalances();
	const { getToken } = useMarkets();
	const { open: openSwapModal } = useSwapModalActions();
	const [sendOpen, setSendOpen] = useState(false);

	const rows = balances.status === "ready" ? balances.spot : [];
	if (rows.length === 0) return null;

	const sendableAsset = rows.find((row) => row.canSend && toSafeBig(row.available).gt(0))?.asset;

	return (
		<>
			<ListGroup
				label={t`Assets · ${rows.length}`}
				labelTrailing={
					sendableAsset && (
						<Button variant="link" intent="brand" size="xs" className="px-0" onClick={() => setSendOpen(true)}>
							{t`Send`}
						</Button>
					)
				}
			>
				{rows.map((row) => {
					const token = getToken(row.asset);
					const name = token?.displayName ?? row.asset;
					const decimals = row.asset === DEFAULT_QUOTE_TOKEN ? QUOTE_DISPLAY_DECIMALS : (token?.szDecimals ?? 2);
					const total = formatToken(row.total, decimals);
					const available = formatToken(row.available, decimals);
					const canSwap = toSafeBig(row.available).gt(0);

					return (
						<ListRow
							key={row.key}
							leading={<CoinAvatar coin={row.asset} />}
							title={name}
							subtitle={available === total ? total : t`${total} · ${available} available`}
							value={formatUSD(row.usdValue, { compact: false })}
							onClick={canSwap ? () => openSwapModal(row.asset) : undefined}
							aria-label={canSwap ? t`Swap ${name}` : undefined}
						/>
					);
				})}
			</ListGroup>
			<SendModal
				open={sendOpen}
				onOpenChange={setSendOpen}
				initialAsset={sendableAsset ?? DEFAULT_QUOTE_TOKEN}
				initialAccountType="spot"
			/>
		</>
	);
}
