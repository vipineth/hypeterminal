import { Button } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { useState } from "react";
import { DEFAULT_QUOTE_TOKEN } from "@/config/app";
import { type BalanceRow, getBalanceDecimals } from "@/domain/trade/balances";
import { useBalances } from "@/hooks/trade/use-balances";
import { formatToken, formatUSD } from "@/lib/format";
import { useMarkets } from "@/lib/hyperliquid";
import { joinRowParts } from "@/lib/trade/activity-rows";
import { toSafeBig } from "@/lib/trade/numbers";
import { formatOutcomeName, formatOutcomeSubtitle } from "@/lib/trade/outcome-label";
import { useSwapModalActions } from "@/stores/use-global-modal-store";
import { SendModal } from "../positions/send-modal";
import { CoinAvatar } from "./list/coin-avatar";
import { ListGroup } from "./list/list-group";
import { ListRow } from "./list/list-row";

const QUOTE_DISPLAY_DECIMALS = 2;

function getRowDecimals(row: BalanceRow, tokenDecimals: number | undefined): number {
	if (row.asset === DEFAULT_QUOTE_TOKEN) return QUOTE_DISPLAY_DECIMALS;
	return getBalanceDecimals(row, tokenDecimals);
}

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
					const isOutcome = row.type === "outcome";
					const name = isOutcome ? formatOutcomeName(row.label, row.side) : (token?.displayName ?? row.asset);
					const decimals = getRowDecimals(row, token?.szDecimals);
					const total = formatToken(row.total, decimals);
					const available = formatToken(row.available, decimals);
					const amount = available === total ? total : t`${total} · ${available} available`;
					const canSwap = row.type === "spot" && toSafeBig(row.available).gt(0);

					return (
						<ListRow
							key={row.key}
							leading={<CoinAvatar coin={row.asset} label={isOutcome ? row.label : undefined} />}
							title={name}
							subtitle={isOutcome ? joinRowParts([amount, formatOutcomeSubtitle(row)]) : amount}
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
