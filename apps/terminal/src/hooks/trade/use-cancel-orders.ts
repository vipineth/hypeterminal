import { useState } from "react";
import { useExchange, useMarkets } from "@/lib/hyperliquid";
import { getOrderCancels, type OpenOrder } from "@/lib/trade/open-orders";

export function useCancelOrders() {
	const markets = useMarkets();
	const { mutate, error, reset } = useExchange("cancel");
	const [cancellingOids, setCancellingOids] = useState<ReadonlySet<number>>(() => new Set());
	const [isCancellingAll, setIsCancellingAll] = useState(false);

	function run(orders: readonly OpenOrder[], isAll: boolean) {
		const fresh = orders.filter((order) => !cancellingOids.has(order.oid));
		if (fresh.length === 0) return;

		const cancels = getOrderCancels(fresh, markets);
		if (!cancels) return;

		const oids = fresh.map((order) => order.oid);
		setCancellingOids((prev) => new Set([...prev, ...oids]));
		if (isAll) setIsCancellingAll(true);
		reset();
		mutate(
			{ cancels },
			{
				onSettled: () => {
					setCancellingOids((prev) => {
						const next = new Set(prev);
						for (const oid of oids) next.delete(oid);
						return next;
					});
					if (isAll) setIsCancellingAll(false);
				},
			},
		);
	}

	return {
		cancel: (order: OpenOrder) => run([order], false),
		cancelAll: (orders: readonly OpenOrder[]) => run(orders, true),
		cancellingOids,
		isCancellingAll,
		error,
	};
}
