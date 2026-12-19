import { createHyperliquidConfig } from "@hypeterminal/hl-react/create-config";
import { useInfo } from "@hypeterminal/hl-react/hooks/useInfo";
import { useSubscription } from "@hypeterminal/hl-react/hooks/useSubscription";
import {
	HyperliquidContext,
	type HyperliquidContextValue,
	HyperliquidStoreContext,
} from "@hypeterminal/hl-react/provider";
import { createHyperliquidStore } from "@hypeterminal/hl-react/store";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createRoot } from "react-dom/client";

function Reader({ coin }: { coin: string }) {
	const { data, unsubscribe } = useSubscription("trades", { coin });
	useInfo("l2Book", { coin }, { enabled: () => coin === "BTC", staleTime: Infinity });
	return (
		<button type="button" onClick={unsubscribe}>
			{data?.map((trade) => trade.coin + trade.tid).join(",")}
		</button>
	);
}

async function waitFor(condition: () => boolean, message: string) {
	const deadline = performance.now() + 5000;
	while (!condition()) {
		if (performance.now() > deadline) throw new Error(message);
		await new Promise(requestAnimationFrame);
	}
}

export async function verifySdkHooks() {
	const calls: { coin: string; emit: (tid: number) => void; fail: () => void }[] = [];
	const reads: string[] = [];
	const context = {
		info: {
			l2Book: async ({ coin }: { coin: string }) => {
				reads.push(coin);
				return { coin };
			},
		},
		subscription: {
			trades: async (
				{ coin }: { coin: string },
				notify: (trades: unknown[]) => void,
				{ onError }: { onError: (error: Error) => void },
			) => {
				calls.push({
					coin,
					emit: (tid) => notify([{ coin, hash: coin, tid, time: tid }]),
					fail: () => onError(new Error("simulated disconnect")),
				});
				return { unsubscribe: async () => {} };
			},
		},
	} as unknown as HyperliquidContextValue;
	const client = new QueryClient();
	const store = createHyperliquidStore(createHyperliquidConfig({ ssr: true }));
	const container = document.createElement("div");
	const root = createRoot(container);
	const render = (coin: string) =>
		root.render(
			<QueryClientProvider client={client}>
				<HyperliquidContext.Provider value={context}>
					<HyperliquidStoreContext.Provider value={store}>
						<Reader coin={coin} />
						<Reader coin="BTC" />
					</HyperliquidStoreContext.Provider>
				</HyperliquidContext.Provider>
			</QueryClientProvider>,
		);

	try {
		render("BTC");
		await waitFor(() => calls.length > 0, "BTC subscription missing");
		calls[0].emit(1);
		await waitFor(() => container.textContent === "BTC1BTC1", "BTC readers did not share the first trade");
		const reader = container.querySelector("button");
		if (!reader) throw new Error("Missing first reader");
		reader.click();
		reader.click();
		if (!Object.keys(store.getState().subscriptions).length) throw new Error("First reader released the second");
		render("ETH");
		await waitFor(() => calls.length > 1, "ETH subscription missing");
		calls[1].emit(2);
		await waitFor(() => container.textContent === "ETH2BTC1", "Trade readers mixed markets");
		calls[0].fail();
		await waitFor(() => calls.length > 2, "BTC retry missing");
		const keys = calls.map(({ coin }) => coin).join(",");
		if (keys !== "BTC,ETH,BTC") throw new Error(`Unexpected subscriptions ${keys}`);
		calls[0].emit(3);
		calls[2].emit(4);
		await waitFor(() => container.textContent === "ETH2BTC4", "Retry retained trades from a failed attempt");
		reader.click();
		if (Object.keys(store.getState().subscriptions).length !== 1) throw new Error("ETH reader did not release");
		if (reads.join(",") !== "BTC") throw new Error(`Unexpected book reads ${reads}`);
	} finally {
		root.unmount();
		client.clear();
	}
	if (Object.keys(store.getState().subscriptions).length) throw new Error("Subscriptions remain after unmount");
	return "Shared reads, isolated trades, retry and release passed";
}
