import { Autocomplete } from "@base-ui/react/autocomplete";
import { Modal, ModalPopup, ModalTitle } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";
import { MagnifyingGlassIcon } from "@phosphor-icons/react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useMemo, useRef, useState } from "react";
import { KIND_LABELS } from "@/config/search";
import { cn } from "@/lib/cn";
import { formatPrice } from "@/lib/format";
import { useMarketSearch } from "@/lib/hyperliquid/hooks/useMarketSearch";
import { useExchangeScope } from "@/providers/exchange-scope";
import { useCommandMenuActions, useCommandMenuOpen } from "@/stores/use-global-modal-store";
import { useMarketActions } from "@/stores/use-market-store";
import { AssetDisplay } from "./asset-display";

const ROW_HEIGHT = 44;

function focusSearch(input: HTMLInputElement | null) {
	input?.focus({ preventScroll: true });
}

export function CommandMenu() {
	const open = useCommandMenuOpen();
	const { close } = useCommandMenuActions();

	return (
		<Modal open={open} onOpenChange={close}>
			<ModalPopup className="sm:max-w-[30rem] overflow-hidden p-0 bg-surface" showClose={false}>
				<ModalTitle className="sr-only">{t`Select market`}</ModalTitle>
				<MarketCommands />
			</ModalPopup>
		</Modal>
	);
}

function MarketCommands() {
	"use no memo";
	const { close } = useCommandMenuActions();
	const { scope } = useExchangeScope();
	const { setSelectedMarket } = useMarketActions();
	const [query, setQuery] = useState("");
	const markets = useMarketSearch(query);
	const names = useMemo(() => markets.map((market) => market.name), [markets]);
	const listRef = useRef<HTMLDivElement>(null);
	const virtualizer = useVirtualizer({
		count: markets.length,
		getScrollElement: () => listRef.current,
		estimateSize: () => ROW_HEIGHT,
		overscan: 5,
	});

	function handleSelect(name: string) {
		setSelectedMarket(scope, name);
		close();
	}

	return (
		<Autocomplete.Root
			inline
			open
			virtualized
			autoHighlight="always"
			items={names}
			filter={null}
			value={query}
			onValueChange={(value) => {
				setQuery(value);
				listRef.current?.scrollTo(0, 0);
			}}
			onItemHighlighted={(_, details) => {
				if (details.reason === "keyboard" && details.index >= 0) {
					virtualizer.scrollToIndex(details.index, { align: "auto" });
				}
			}}
		>
			<div className="flex h-12 shrink-0 items-center gap-2 border-b border-stroke-weak px-3">
				<MagnifyingGlassIcon className="size-4 shrink-0 text-icon" />
				<Autocomplete.Input
					ref={focusSearch}
					aria-label={t`Select market`}
					placeholder={t`Search markets...`}
					className="h-full w-full bg-transparent text-sm placeholder:text-fg-muted outline-none"
				/>
			</div>
			<Autocomplete.List ref={listRef} aria-label={t`Markets`} className="h-[22.5rem] overflow-y-auto text-sm">
				<Autocomplete.Empty className="py-6 text-center text-fg-muted empty:py-0">{t`No markets found.`}</Autocomplete.Empty>
				<div className="relative" style={{ height: virtualizer.getTotalSize() }}>
					{virtualizer.getVirtualItems().map(({ index, start, size }) => {
						const market = markets[index];
						return (
							<Autocomplete.Item
								key={market.name}
								index={index}
								value={market.name}
								aria-setsize={markets.length}
								aria-posinset={index + 1}
								onClick={() => handleSelect(market.name)}
								className="absolute top-0 flex w-full cursor-pointer items-center justify-between gap-2 rounded-xs px-3 data-highlighted:bg-fill-hover"
								style={{ height: size, transform: `translateY(${start}px)` }}
							>
								<AssetDisplay coin={market.name} iconClassName="size-5" />
								<div className="ml-auto flex items-center gap-2">
									<span className="text-fg-muted text-xs tabular-nums">
										{formatPrice(market.markPx, { decimals: market.priceDecimals })}
									</span>
									<span
										className={cn(
											"rounded-8 px-1.5 py-0.5 text-xs",
											market.kind === "perp" && "bg-brand-soft text-brand",
											market.kind === "spot" && "bg-success-soft text-success",
											market.kind === "builderPerp" && "bg-warning-soft text-warning",
										)}
									>
										{KIND_LABELS[market.kind]}
									</span>
								</div>
							</Autocomplete.Item>
						);
					})}
				</div>
			</Autocomplete.List>
		</Autocomplete.Root>
	);
}
