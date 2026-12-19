import { Badge, ButtonIcon, Drawer, DrawerContent, DrawerTitle } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { XIcon } from "@phosphor-icons/react";
import { type ReactNode, useState } from "react";
import { useConnection } from "wagmi";
import { HL_ALL_DEXS } from "@/config/app";
import { isPerpLike, type PerpLikeMarket } from "@/domain/market/model";
import { type ClosePercent, getAbsSize, getPositionSide, type PositionSide } from "@/domain/trade/position-view";
import { cn } from "@/lib/cn";
import { formatNumber } from "@/lib/format";
import { type Position, useMarkets, useSubscription } from "@/lib/hyperliquid";
import { toNumber } from "@/lib/trade/numbers";
import { buildTpSlOrdersByCoin, type TpSlOrderInfo } from "@/lib/trade/open-orders";
import type { TpSlPositionData } from "../positions/position-dialog-types";
import { PositionTpSlModal } from "../positions/position-tpsl-modal";
import { CoinAvatar } from "./list/coin-avatar";
import { PositionCloseForm } from "./position-close-form";
import { PositionDetail } from "./position-detail";

export type PositionSheetState =
	| { kind: "closed" }
	| { kind: "detail"; coin: string }
	| { kind: "close"; coin: string; preset: ClosePercent }
	| { kind: "tpsl"; coin: string };

type SheetViewState = Extract<PositionSheetState, { kind: "detail" | "close" }>;

interface SheetView {
	state: SheetViewState;
	position: Position;
	markPx: string | undefined;
}

interface Props {
	state: PositionSheetState;
	position: Position | undefined;
	markPx: string | undefined;
	onStateChange: (next: PositionSheetState) => void;
}

export function PositionSheet({ state, position, markPx, onStateChange }: Props) {
	const { address, isConnected } = useConnection();
	const markets = useMarkets();

	const liveView = position && isSheetView(state) ? { state, position, markPx } : null;
	const [shownView, setShownView] = useState<SheetView | null>(null);
	const [prevKind, setPrevKind] = useState(state.kind);
	const [viewSwapped, setViewSwapped] = useState(false);
	if (liveView && !isSameView(shownView, liveView)) {
		setShownView(liveView);
	}
	if (prevKind !== state.kind) {
		setPrevKind(state.kind);
		setViewSwapped(isSheetKind(prevKind) && isSheetKind(state.kind));
	}
	const view = liveView ?? shownView;
	const viewPosition = view?.position ?? position;
	const market = viewPosition ? markets.getMarket(viewPosition.coin) : undefined;
	const perpMarket = market && isPerpLike(market) ? market : undefined;

	const { data: openOrdersEvent } = useSubscription(
		"openOrders",
		{ user: address ?? "0x0", dex: HL_ALL_DEXS },
		{ enabled: isConnected && !!address && view !== null },
	);
	const tpSl = viewPosition ? buildTpSlOrdersByCoin(openOrdersEvent?.orders ?? []).get(viewPosition.coin) : undefined;

	const viewClassName = cn("flex min-h-0 flex-col", viewSwapped && "animate-sheet-view-in");
	const tpSlData =
		state.kind === "tpsl" && position && perpMarket ? toTpSlData(position, perpMarket, markPx, tpSl) : null;

	function handleDrawerOpenChange(open: boolean) {
		if (!open) onStateChange({ kind: "closed" });
	}

	function handleTpSlOpenChange(open: boolean) {
		if (!open && position) onStateChange({ kind: "detail", coin: position.coin });
	}

	return (
		<>
			<Drawer side="bottom" open={!!liveView} onOpenChange={handleDrawerOpenChange}>
				<DrawerContent className="rounded-t-16 border-x-0 border-b-0 pb-[env(safe-area-inset-bottom)]">
					<div aria-hidden className="mx-auto mt-2 h-1 w-9 shrink-0 rounded-full bg-fill-press" />
					{view?.state.kind === "detail" && (
						<div key="detail" className={viewClassName}>
							<SheetHeader position={view.position} onClose={() => handleDrawerOpenChange(false)} />
							<PositionDetail
								position={view.position}
								priceDecimals={market?.priceDecimals}
								baseSymbol={perpMarket?.shortName ?? view.position.coin}
								markPx={view.markPx}
								tpSl={tpSl}
								canTrade={!!perpMarket}
								onTpSl={() => onStateChange({ kind: "tpsl", coin: view.position.coin })}
								onReduce={() => onStateChange({ kind: "close", coin: view.position.coin, preset: 50 })}
								onClose={() => onStateChange({ kind: "close", coin: view.position.coin, preset: 100 })}
							/>
						</div>
					)}
					{view?.state.kind === "close" && perpMarket && (
						<div key="close" className={viewClassName}>
							<SheetHeader
								position={view.position}
								subtitle={t`Close position · ${formatNumber(getAbsSize(view.position.szi))} ${perpMarket.shortName} open`}
								onClose={() => handleDrawerOpenChange(false)}
							/>
							<PositionCloseForm
								key={`${view.position.coin}:${view.state.preset}`}
								position={view.position}
								market={perpMarket}
								markPx={view.markPx}
								preset={view.state.preset}
								onDone={(fullyClosed) =>
									onStateChange(fullyClosed ? { kind: "closed" } : { kind: "detail", coin: view.position.coin })
								}
							/>
						</div>
					)}
				</DrawerContent>
			</Drawer>
			<PositionTpSlModal open={!!tpSlData} onOpenChange={handleTpSlOpenChange} position={tpSlData} />
		</>
	);
}

function isSameView(a: SheetView | null, b: SheetView) {
	return a?.state === b.state && a.position === b.position && a.markPx === b.markPx;
}

function isSheetKind(kind: PositionSheetState["kind"]): kind is SheetViewState["kind"] {
	return kind === "detail" || kind === "close";
}

function isSheetView(state: PositionSheetState): state is SheetViewState {
	return isSheetKind(state.kind);
}

function toTpSlData(
	position: Position,
	market: PerpLikeMarket,
	markPx: string | undefined,
	tpSl: TpSlOrderInfo | undefined,
): TpSlPositionData {
	const entryPx = toNumber(position.entryPx) ?? 0;
	return {
		coin: position.coin,
		market,
		isLong: getPositionSide(position.szi) === "long",
		size: toNumber(getAbsSize(position.szi)) ?? 0,
		entryPx,
		markPx: toNumber(markPx) ?? entryPx,
		unrealizedPnl: toNumber(position.unrealizedPnl) ?? 0,
		roe: toNumber(position.returnOnEquity) ?? 0,
		existingTpPrice: tpSl?.tpPrice,
		existingSlPrice: tpSl?.slPrice,
		existingTpOrderId: tpSl?.tpOrderId,
		existingSlOrderId: tpSl?.slOrderId,
	};
}

const SIDE_BADGE: Record<PositionSide, { tone: "success" | "error"; label: () => string }> = {
	long: { tone: "success", label: () => t`Long` },
	short: { tone: "error", label: () => t`Short` },
};

interface SheetHeaderProps {
	position: Position;
	subtitle?: ReactNode;
	onClose: () => void;
}

function SheetHeader({ position, subtitle, onClose }: SheetHeaderProps) {
	const side = getPositionSide(position.szi);
	const badge = SIDE_BADGE[side];
	const marginMode = position.leverage.type === "isolated" ? t`Isolated` : t`Cross`;

	return (
		<div className="flex items-center gap-3 px-4 pt-3 pb-2">
			<CoinAvatar coin={position.coin} side={side} ring="overlay" />
			<div className="flex min-w-0 flex-1 flex-col gap-0.5">
				<div className="flex items-center gap-2">
					<DrawerTitle className="flex-none text-sm font-semibold">{position.coin}</DrawerTitle>
					<Badge tone={badge.tone} size="xs">
						{badge.label()} {position.leverage.value}x
					</Badge>
					<span className="text-2xs text-fg-muted">{marginMode}</span>
				</div>
				{subtitle != null && <span className="text-2xs text-fg-muted tabular-nums">{subtitle}</span>}
			</div>
			<ButtonIcon variant="ghost" intent="neutral" size="sm" aria-label={t`Close`} onClick={onClose}>
				<XIcon className="size-4" />
			</ButtonIcon>
		</div>
	);
}
