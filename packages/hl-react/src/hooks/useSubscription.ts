import type { ISubscription, SubscriptionClient } from "@nktkas/hyperliquid";
import { RingBuffer } from "../internal/circular-buffer/ring-buffer";
import { useHyperliquid } from "../provider";
import { serializeKey, subscriptionKeys } from "../query/keys";
import { getAccumulateConfig, getDefaultThrottle } from "../registries/subscription";
import type { SubscriptionOptions, SubscriptionResult } from "../types";
import type { SubEvent, SubMethod, SubParams } from "../types/clients";
import { useSub } from "./utils/useSub";

export function useSubscription<M extends SubMethod>(
	method: M,
	params: SubParams<M>,
	options: SubscriptionOptions = {},
): SubscriptionResult<SubEvent<M>> {
	const { subscription } = useHyperliquid();
	const key = serializeKey(subscriptionKeys.method(method, params));

	const defaultThrottle = getDefaultThrottle(method);
	const mergedOptions = defaultThrottle ? { throttleMs: defaultThrottle, ...options } : options;

	const accConfig = getAccumulateConfig(method);

	return useSub(
		key,
		(listener: (data: SubEvent<M>) => void, onError: (error: unknown) => void) => {
			const fn = (subscription as SubscriptionClient)[method] as (...args: unknown[]) => Promise<ISubscription>;

			if (accConfig) {
				const buffer = new RingBuffer(accConfig.buffer);
				const wrappedListener = (event: SubEvent<M>) => {
					if (accConfig.isSnapshot(event)) {
						buffer.clear();
					}
					buffer.add(accConfig.getItems(event));
					listener(accConfig.withItems(event, buffer.getItems()) as SubEvent<M>);
				};
				return params !== undefined
					? fn.call(subscription, params, wrappedListener, { onError })
					: fn.call(subscription, wrappedListener, { onError });
			}

			return params !== undefined
				? fn.call(subscription, params, listener, { onError })
				: fn.call(subscription, listener, { onError });
		},
		mergedOptions,
	);
}
