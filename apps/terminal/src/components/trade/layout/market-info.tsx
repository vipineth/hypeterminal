import { useDefaultLayout } from "react-resizable-panels";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { PANEL_LAYOUT } from "@/config/layout";
import { ChartPanel } from "../chart/chart-panel";
import { OrderbookPanel } from "../orderbook/orderbook-panel";

const { id, chart, orderbook } = PANEL_LAYOUT.MARKET;

export function MarketInfo() {
	const { defaultLayout, onLayoutChanged } = useDefaultLayout({ id });

	return (
		<div className="h-full min-h-0">
			<ResizablePanelGroup
				orientation="horizontal"
				className="h-full min-h-0"
				defaultLayout={defaultLayout}
				onLayoutChanged={onLayoutChanged}
			>
				<ResizablePanel defaultSize={chart.defaultSize} minSize={chart.minSize}>
					<ChartPanel />
				</ResizablePanel>
				<ResizableHandle />
				<ResizablePanel defaultSize={orderbook.defaultSize} minSize={orderbook.minSize}>
					<OrderbookPanel />
				</ResizablePanel>
			</ResizablePanelGroup>
		</div>
	);
}
