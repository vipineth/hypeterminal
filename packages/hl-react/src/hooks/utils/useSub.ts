import type { ISubscription } from "@nktkas/hyperliquid";
import { useEffect, useRef } from "react";
import { useStore } from "zustand";
import { isPayloadOversized } from "../../internal/websocket/payload-guard";
import { getPayloadLimitBytesForSubscriptionKey } from "../../internal/websocket/reliability";
import { useHyperliquidStoreApi } from "../../provider";
import type { SubscriptionOptions, SubscriptionResult } from "../../types";

export function useSub<TData>(
	key: string,
	subscribe: (listener: (data: TData) => void, onError: (error: unknown) => void) => Promise<ISubscription>,
	options: SubscriptionOptions = {},
): SubscriptionResult<TData> {
	const {
		enabled = true,
		throttleMs,
		maxStaleMs,
		maxPayloadBytes,
		dropOversizedPayload = true,
		pauseWhenHidden,
	} = options;
	const store = useHyperliquidStoreApi();
	const entry = useStore(store, (state) => state.subscriptions[key]);

	const subscribeRef = useRef(subscribe);
	subscribeRef.current = subscribe;
	const owner = useRef<{ key: string; store: typeof store; release: () => void } | null>(null);

	useEffect(() => {
		if (!enabled) return;
		const state = store.getState();
		const payloadLimitBytes = maxPayloadBytes ?? getPayloadLimitBytesForSubscriptionKey(key);
		// Other owners can keep this key alive after this hook switches keys.
		const subscribeForKey = subscribeRef.current;
		let droppedPayloads = 0;
		let lastWarningAt = 0;

		const shouldDropPayload = (data: TData): boolean => {
			if (!dropOversizedPayload) return false;

			const { estimatedBytes, oversized } = isPayloadOversized(data, payloadLimitBytes);
			if (!oversized) return false;

			droppedPayloads += 1;
			const now = Date.now();
			const shouldWarn = droppedPayloads === 1 || now - lastWarningAt >= 30_000;
			if (import.meta.env.DEV && shouldWarn) {
				lastWarningAt = now;
				console.warn(
					`[WebSocket] Dropped oversized payload for ${key}. Estimated: ${estimatedBytes}B, limit: ${payloadLimitBytes}B, dropped: ${droppedPayloads}`,
				);
			}
			return true;
		};

		state.acquireSubscription(
			key,
			(onError, onData) =>
				subscribeForKey((data) => {
					if (shouldDropPayload(data)) return;
					onData(data);
				}, onError),
			maxStaleMs,
			pauseWhenHidden,
			throttleMs,
		);
		function release() {
			if (owner.current?.release !== release) return;
			owner.current = null;
			store.getState().releaseSubscription(key);
		}
		owner.current = { key, store, release };
		return release;
	}, [dropOversizedPayload, enabled, key, pauseWhenHidden, maxPayloadBytes, maxStaleMs, store, throttleMs]);

	return {
		data: entry?.data as TData | undefined,
		status: entry?.status ?? "idle",
		error: entry?.error,
		isStale: entry?.isStale ?? false,
		unsubscribe: async () => {
			const current = owner.current;
			if (enabled && current?.key === key && current.store === store) current.release();
		},
	};
}
