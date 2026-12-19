import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createHyperliquidConfig } from "./create-config";
import { WS_RELIABILITY_LIMITS } from "./internal/websocket/reliability";
import { createHyperliquidStore } from "./store";
import {
	connectAndPush,
	installFakeBrowser,
	mountMarkFeed,
	removeFakeBrowser,
	server,
	setHidden,
} from "./testing/fake-socket-feed";

beforeEach(installFakeBrowser);
afterEach(removeFakeBrowser);

describe("subscription capacity", () => {
	it("drops rejected keys on final release and counts existing readers when a slot opens", async () => {
		const store = createHyperliquidStore(createHyperliquidConfig({ ssr: true }));
		const { acquireSubscription, releaseSubscription } = store.getState();
		const subscribe = async () => ({ unsubscribe: async () => {} });
		const limit = WS_RELIABILITY_LIMITS.subscriptions.maxTrackedKeys;
		for (let i = 0; i < limit; i++) acquireSubscription(String(i), subscribe);
		for (const key of ["closed", "retry"]) {
			acquireSubscription(key, subscribe);
			acquireSubscription(key, subscribe);
			releaseSubscription(key);
			expect(store.getState().subscriptions[key]?.status).toBe("error");
		}
		releaseSubscription("closed");
		expect(store.getState().subscriptions.closed).toBeUndefined();
		releaseSubscription("0");
		acquireSubscription("retry", subscribe);
		await Promise.resolve();
		releaseSubscription("retry");
		expect(store.getState().subscriptions.retry?.status).toBe("active");
		releaseSubscription("retry");
		for (let i = 1; i < limit; i++) releaseSubscription(String(i));
		expect(store.getState().subscriptions).toEqual({});
		expect(store.getState().wsStatus).toBe("idle");
	});
});

describe("subscription freshness", () => {
	it("shows the first mark on resume when the feed mounts in a hidden tab", async () => {
		setHidden(true);
		const { feed, release } = await mountMarkFeed();
		await connectAndPush("80");
		expect(feed().markPx).toBeUndefined();
		setHidden(false);
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "80" });
		release();
	});

	it.each(["resume", "reader"])("publishes a fresh hidden mark after a reconnect on %s", async (action) => {
		const { feed, mount, release, store } = await mountMarkFeed();
		const btc = await mountMarkFeed(16, "BTC", store);
		btc.mount();
		await connectAndPush("80");
		server().pushMark("60000", "BTC");
		setHidden(true);
		server().pushMark("60001", "BTC");
		await vi.advanceTimersByTimeAsync(16);
		server().pushMark("60002", "BTC");
		server().drop();
		btc.release();
		await vi.advanceTimersByTimeAsync(1_000);
		await connectAndPush("95");
		expect(feed()).toEqual({ status: "active", isStale: true, markPx: "80" });
		if (action === "resume") setHidden(false);
		else mount(false);
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "95" });
		if (action === "reader") setHidden(false);
		expect(btc.feed()).toEqual({ status: "active", isStale: true, markPx: "60001" });
		btc.release();
		if (action === "reader") release();
		release();
		expect(store.getState().subscriptions).toEqual({});
	});

	it.each(["timer", "unmount"])("keeps a throttled feed stale after a drop and %s", async (action) => {
		const { feed, mount, release } = await mountMarkFeed(16);
		mount();
		await connectAndPush("80");
		server().pushMark("81");
		expect(feed().markPx).toBe("80");

		server().drop();
		await vi.advanceTimersByTimeAsync(0);
		expect(feed().isStale).toBe(true);
		if (action === "unmount") release();
		await vi.advanceTimersByTimeAsync(16);
		expect(feed()).toEqual({ status: "active", isStale: true, markPx: "80" });

		await vi.advanceTimersByTimeAsync(1_000);
		await connectAndPush("95");
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "95" });
		server().pushMark("96");
		await vi.advanceTimersByTimeAsync(16);
		expect(feed().markPx).toBe("96");
		if (action === "timer") release();
		release();
	});

	it("discards queued prices when the last subscriber leaves and remounts the same key", async () => {
		const { feed, mount, release } = await mountMarkFeed(16);
		await connectAndPush("80");
		server().pushMark("81");
		release();
		mount();
		await vi.advanceTimersByTimeAsync(0);
		server().ack();
		await vi.advanceTimersByTimeAsync(0);
		server().pushMark("95");
		await vi.advanceTimersByTimeAsync(16);
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "95" });
		release();
	});

	it.each(["rejection", "onError"])("keeps a buffered price from clearing a subscription %s", async (failure) => {
		const store = createHyperliquidStore(createHyperliquidConfig({ ssr: true }));
		const error = new Error("subscription failed");
		let push: ((price: string) => void) | undefined;
		store.getState().acquireSubscription(
			"mark",
			async (onError, onData) => {
				if (push) {
					push = onData;
					return { unsubscribe: async () => {} };
				}
				push = onData;
				onData("80");
				onData("81");
				if (failure === "rejection") throw error;
				setTimeout(() => onError(error), 1);
				return { unsubscribe: async () => {} };
			},
			10_000,
			false,
			16,
		);
		await vi.advanceTimersByTimeAsync(16);
		expect(store.getState().subscriptions.mark).toMatchObject({ status: "error", error, data: "80" });
		await vi.advanceTimersByTimeAsync(5_000);
		expect(store.getState().subscriptions.mark).toMatchObject({ status: "active", isStale: true, data: "80" });
		push?.("95");
		expect(store.getState().subscriptions.mark).toMatchObject({ status: "active", isStale: false, data: "95" });
		store.getState().releaseSubscription("mark");
	});

	it("keeps the new feed's queued price when the previous subscription rejects after remount", async () => {
		const store = createHyperliquidStore(createHyperliquidConfig({ ssr: true }));
		const { acquireSubscription, releaseSubscription } = store.getState();
		acquireSubscription("mark", () => new Promise((_, reject) => setTimeout(() => reject(new Error("old")), 1)));
		releaseSubscription("mark");
		acquireSubscription(
			"mark",
			async (_, onData) => {
				onData("95");
				onData("96");
				return { unsubscribe: async () => {} };
			},
			10_000,
			false,
			16,
		);
		await vi.advanceTimersByTimeAsync(16);
		expect(store.getState().subscriptions.mark).toMatchObject({ status: "active", data: "96", isStale: false });
		releaseSubscription("mark");
	});

	it("reports a feed not live from a socket drop until a frame arrives on the new socket", async () => {
		const { feed, release } = await mountMarkFeed();
		await connectAndPush("80.276");
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "80.276" });

		server().drop();
		await vi.advanceTimersByTimeAsync(0);
		expect(feed()).toEqual({ status: "active", isStale: true, markPx: "80.276" });

		await vi.advanceTimersByTimeAsync(1_000);
		server().open();
		await vi.advanceTimersByTimeAsync(0);
		server().ack();
		await vi.advanceTimersByTimeAsync(0);
		expect(feed()).toEqual({ status: "active", isStale: true, markPx: "80.276" });

		server().pushMark("95");
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "95" });
		release();
	});

	it("keeps an expired buffered frame stale when the tab comes back", async () => {
		const { feed, release } = await mountMarkFeed();
		await connectAndPush("80");
		setHidden(true);
		server().pushMark("80.276");

		await vi.advanceTimersByTimeAsync(25_001);
		expect(feed()).toEqual({ status: "active", isStale: true, markPx: "80" });

		setHidden(false);
		expect(feed()).toEqual({ status: "active", isStale: true, markPx: "80.276" });

		server().drop();
		await vi.advanceTimersByTimeAsync(1_000);
		await connectAndPush("95");
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "95" });
		release();
	});

	it("keeps an expired buffered frame stale when a hook that never pauses joins the key", async () => {
		const { feed, mount, release } = await mountMarkFeed();
		await connectAndPush("80");
		setHidden(true);
		server().pushMark("80.276");
		await vi.advanceTimersByTimeAsync(25_001);

		mount(false);
		expect(feed()).toEqual({ status: "active", isStale: true, markPx: "80.276" });
		release();
		release();
	});

	it("keeps a frame buffered while hidden live when it is still fresh", async () => {
		const { feed, release } = await mountMarkFeed();
		await connectAndPush("80");
		setHidden(true);
		await vi.advanceTimersByTimeAsync(5_000);
		server().pushMark("80.276");
		await vi.advanceTimersByTimeAsync(5_000);

		setHidden(false);
		expect(feed()).toEqual({ status: "active", isStale: false, markPx: "80.276" });
		release();
	});
});
