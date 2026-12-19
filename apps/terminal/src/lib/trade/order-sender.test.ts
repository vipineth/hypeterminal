import { privateKeyToAccount } from "viem/accounts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createExchangeClock, type ExchangeClock } from "@/lib/trade/exchange-clock";
import {
	describeHoldDismissal,
	describeInspection,
	reportRequestOutcome,
	reportSubmit,
} from "@/lib/trade/extract-order-status";
import {
	classifyReply,
	createOrderSender,
	EXPIRY_MARGIN_MS,
	EXPIRY_WINDOW_MS,
	getRequestKey,
	IN_FLIGHT_GRACE_MS,
	type LockManagerLike,
	type Lookup,
	type OrderSubmission,
	PARTIAL_HOLD_MS,
	type Signer,
	type Submission,
	type SubmitOutcome,
} from "@/lib/trade/order-sender";
import {
	type ChangeBus,
	createRequestStore,
	getRequestSlot,
	type KeyValueStore,
	pendingRecord,
	type RequestStore,
	type SlotRecord,
} from "@/lib/trade/pending-requests";
import {
	comesBackUp,
	createFakeExchange,
	createMemoryBus,
	createMemoryKeyValue,
	createMemoryLocks,
	type FakeExchange,
	failingWrites,
	goesDownOnFirstSend,
	type MemoryKeyValue,
	OTHER_AGENT_KEY,
	TEST_AGENT_KEY,
	TEST_USER,
} from "@/test/fake-exchange";

const SOL = 5;
const SLOT = getRequestSlot("testnet", TEST_USER, SOL);
const REVOKED = "User or API Wallet 0x6117f1250ff313fa510bf05b8b2e359411c431d7 does not exist.";
const PAST_EXPIRY_MS = EXPIRY_WINDOW_MS + EXPIRY_MARGIN_MS + 1000;
let cloidSeq = 0;

function nextCloid(): `0x${string}` {
	cloidSeq++;
	return `0xc1${cloidSeq.toString(16).padStart(30, "0")}`;
}

function marketBuy(asset = SOL): Submission {
	return {
		kind: "order",
		params: {
			orders: [
				{ a: asset, b: true, p: "90", s: "1", r: false, t: { limit: { tif: "FrontendMarket" } }, c: nextCloid() },
			],
			grouping: "na",
		},
		legs: [{ role: "order", price: "90" }],
		label: { market: "SOL", side: "buy", size: "1" },
	};
}

function twapBuy(): Submission {
	return {
		kind: "twap",
		params: { twap: { a: SOL, b: true, s: "4", r: false, m: 30, t: false } },
		coin: "SOL",
		label: { market: "SOL", side: "buy", size: "4" },
	};
}

function signerFor(venue: FakeExchange, key = TEST_AGENT_KEY, user: `0x${string}` = TEST_USER): Signer {
	return { user, config: { transport: venue.transport, wallet: privateKeyToAccount(key) } };
}

function openTab(
	venue: FakeExchange,
	storage: KeyValueStore | null,
	locks: LockManagerLike | null,
	options: { clock?: ExchangeClock; sleep?: (ms: number) => Promise<void>; bus?: ChangeBus } = {},
) {
	const store = createRequestStore(() => storage, options.bus);
	const clock = options.clock ?? createExchangeClock(async () => (await venue.info.exchangeStatus()).time, Date.now);
	const sleep = options.sleep ?? (async () => {});
	const sender = createOrderSender({ info: () => venue.info, store, clock, locks: () => locks, sleep });
	return { store, sender, clock };
}

async function pendingNonce(store: RequestStore): Promise<number | null> {
	const current = await store.read(SLOT);
	return current?.state === "pending" ? current.request.nonce : null;
}

function sentRequest(outcome: SubmitOutcome) {
	if (outcome.kind !== "sent") throw new Error(`expected a sent request, got ${outcome.kind}`);
	return outcome.settlement.request;
}

function keyOf(outcome: SubmitOutcome): string {
	return getRequestKey(sentRequest(outcome));
}

function distinctNonces(venue: FakeExchange): number {
	return new Set(venue.orderRequests().map((body) => body.nonce)).size;
}

describe("classifyReply", () => {
	it("settles only on the four replies the probe measured", () => {
		expect(classifyReply({ status: "ok", response: { type: "default" } }).kind).toBe("ok");
		expect(classifyReply({ status: "err", response: "Invalid nonce: duplicate nonce 1794596065043" }).kind).toBe(
			"duplicate",
		);
		expect(
			classifyReply({ status: "err", response: "Invalid nonce: nonce too low 1794596207723 < 1794596207725" }).kind,
		).toBe("tooLow");
		expect(classifyReply({ status: "err", response: "Action already expired" }).kind).toBe("expired");
		expect(classifyReply({ status: "err", response: "Invalid nonce: nonce too high 1794768898840 > 1" }).kind).toBe(
			"rejected",
		);
		expect(
			classifyReply({ status: "err", response: "Order rejected: Invalid nonce: duplicate nonce 1794596065043" }).kind,
		).toBe("rejected");
		expect(
			classifyReply({
				status: "err",
				response: "User or API Wallet 0x6117f1250ff313fa510bf05b8b2e359411c431d7 does not exist.",
			}).kind,
		).toBe("rejected");
	});
});

describe("order sender", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("persists the signed request before its first byte reaches the exchange", async () => {
		const { store, sender } = openTab(venue, storage, locks);
		const storedAtArrival: (number | undefined)[] = [];
		venue.state.onArrive = (body) => {
			const stored = storage.items.get(`hypeterminal:pending-request:v2:${SLOT}`) as SlotRecord | undefined;
			storedAtArrival.push(stored?.state === "pending" && stored.request.nonce === body.nonce ? body.nonce : undefined);
		};
		const outcome = await sender.submit(signerFor(venue), marketBuy());
		expect(outcome.kind).toBe("sent");
		expect(storedAtArrival).toEqual([venue.orderRequests()[0].nonce]);
		expect(await pendingNonce(store)).toBeNull();
	});

	it("expires a request 30 s past the exchange clock when the device clock runs 6 minutes behind", async () => {
		venue.state.clockSkewMs = 6 * 60 * 1000;
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), marketBuy());
		const [body] = venue.orderRequests();
		expect(body.expiresAfter).toBeGreaterThan(venue.exchangeNow() + 29_000);
		expect(body.expiresAfter).toBeLessThanOrEqual(venue.exchangeNow() + 30_000);
		expect(venue.state.placedLegs).toBe(1);
	});

	it("expires a request 30 s past the exchange clock when the device clock runs 6 minutes ahead", async () => {
		venue.state.clockSkewMs = -6 * 60 * 1000;
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), marketBuy());
		expect(venue.orderRequests()[0].expiresAfter).toBeLessThanOrEqual(venue.exchangeNow() + 30_000);
	});

	it("sends nothing when the exchange clock cannot be read", async () => {
		venue.state.infoDown = true;
		const { store, sender } = openTab(venue, storage, locks);
		const outcome = await sender.submit(signerFor(venue), marketBuy());
		expect(outcome).toEqual({ kind: "failed", error: "Failed to fetch" });
		expect(venue.exchangeRequests).toEqual([]);
		expect(await store.read(SLOT)).toBeNull();
	});

	it("resends the stored body byte for byte after a lost reply, and one order executes", async () => {
		venue.nextExchangeRequests("noReply");
		const { store, sender } = openTab(venue, storage, locks);
		const outcome = await sender.submit(signerFor(venue), marketBuy());
		expect(outcome).toMatchObject({
			kind: "sent",
			settlement: { kind: "consumed", lookup: { kind: "order", statuses: [{ order: { status: "filled" } }] } },
		});
		expect(venue.exchangeRequests).toHaveLength(2);
		expect(new Set(venue.exchangeRequests).size).toBe(1);
		expect(venue.state.placedLegs).toBe(1);
		expect(await pendingNonce(store)).toBeNull();
	});

	it("lets an original still in transit land at most once beside its resend", async () => {
		venue.nextExchangeRequests("inTransit");
		const { sender } = openTab(venue, storage, locks);
		const outcome = await sender.submit(signerFor(venue), marketBuy());
		expect(outcome).toMatchObject({ kind: "sent", settlement: { kind: "answered" } });
		expect(venue.deliverInTransit()).toEqual([
			{ status: "err", response: `Invalid nonce: duplicate nonce ${venue.orderRequests()[0].nonce}` },
		]);
		expect(venue.state.placedLegs).toBe(1);
	});

	it("sends nothing over a request left unconfirmed before a reload while it can still execute", async () => {
		goesDownOnFirstSend(venue);
		const before = openTab(venue, storage, locks);
		const first = await before.sender.submit(signerFor(venue), marketBuy());
		expect(first).toMatchObject({ kind: "sent", settlement: { kind: "pending" } });
		comesBackUp(venue);
		const sentBefore = venue.exchangeRequests.length;
		const afterReload = openTab(venue, storage, locks);
		const second = await afterReload.sender.submit(signerFor(venue), marketBuy());
		expect(second).toMatchObject({ kind: "blocked", earlier: { kind: "live", request: sentRequest(first) } });
		expect(venue.exchangeRequests).toHaveLength(sentBefore);
		expect(afterReload.sender.list(TEST_USER).map((request) => request.nonce)).toEqual([sentRequest(first).nonce]);
	});

	it("settles a request left unconfirmed before a reload once it can no longer execute, and signs nothing new", async () => {
		goesDownOnFirstSend(venue);
		const before = openTab(venue, storage, locks);
		await before.sender.submit(signerFor(venue), marketBuy());
		comesBackUp(venue);
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		const afterReload = openTab(venue, storage, locks);
		const second = await afterReload.sender.submit(signerFor(venue), marketBuy());
		expect(second).toMatchObject({ kind: "blocked", earlier: { kind: "consumed" } });
		expect(venue.state.placedLegs).toBe(1);
		expect(distinctNonces(venue)).toBe(1);
	});

	it("lists a user's unconfirmed request in a tab opened later, so its toast can offer Retry and Cancel", async () => {
		goesDownOnFirstSend(venue);
		const first = openTab(venue, storage, locks);
		const outcome = await first.sender.submit(signerFor(venue), marketBuy());
		const later = openTab(venue, storage, locks);
		await later.store.refresh();
		vi.setSystemTime(Date.now() + IN_FLIGHT_GRACE_MS);
		expect(later.sender.list(TEST_USER).map((request) => request.nonce)).toEqual([sentRequest(outcome).nonce]);
		expect(later.sender.list("0x0000000000000000000000000000000000000002")).toEqual([]);
	});

	it("leaves a request out of its tab's list while that tab is still sending it", async () => {
		const { sender } = openTab(venue, storage, locks);
		const listedDuringSend: number[] = [];
		venue.state.onArrive = () => listedDuringSend.push(sender.list(TEST_USER).length);
		venue.nextExchangeRequests("noReply");
		await sender.submit(signerFor(venue), marketBuy());
		expect(listedDuringSend).toEqual([0, 0]);
	});

	it("sends one signed body when two tabs press at the same moment", async () => {
		const tabA = openTab(venue, storage, locks);
		const tabB = openTab(venue, storage, locks);
		const outcomes = await Promise.all([
			tabA.sender.submit(signerFor(venue), marketBuy()),
			tabB.sender.submit(signerFor(venue), marketBuy()),
		]);
		expect(outcomes.map((outcome) => outcome.kind).sort()).toEqual(["refused", "sent"]);
		expect(venue.state.placedLegs).toBe(1);
		expect(distinctNonces(venue)).toBe(1);
	});

	it("refuses a second press on the same market in the same tab while the first is in flight", async () => {
		const { sender } = openTab(venue, storage, locks);
		const outcomes = await Promise.all([
			sender.submit(signerFor(venue), marketBuy()),
			sender.submit(signerFor(venue), marketBuy()),
		]);
		expect(outcomes.map((outcome) => outcome.kind)).toEqual(["sent", "busy"]);
		expect(venue.exchangeRequests).toHaveLength(1);
	});

	it("keeps one user's unconfirmed request out of another user's way on the same market", async () => {
		goesDownOnFirstSend(venue);
		const { store, sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), marketBuy());
		comesBackUp(venue);
		const otherUser = "0x0000000000000000000000000000000000000002";
		const outcome = await sender.submit(signerFor(venue, TEST_AGENT_KEY, otherUser), marketBuy());
		expect(outcome).toMatchObject({ kind: "sent", settlement: { kind: "answered" } });
		expect(await pendingNonce(store)).not.toBeNull();
		expect(distinctNonces(venue)).toBe(2);
	});

	it("settles an expired request with nothing placed and signs the next press in the same call", async () => {
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const { sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		expect(first).toMatchObject({ kind: "sent", settlement: { kind: "pending" } });
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		const second = await sender.submit(signerFor(venue), marketBuy());
		expect(second).toMatchObject({ kind: "sent", settlement: { kind: "answered" } });
		expect(venue.state.placedLegs).toBe(1);
		expect(distinctNonces(venue)).toBe(2);
	});

	it("retries the stored body from any number of presses and places one order", async () => {
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const { sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		if (first.kind !== "sent") throw new Error("expected a sent request");
		const key = `${first.settlement.request.slot}#${first.settlement.request.nonce}`;
		const retried = await sender.retry(key);
		const again = await sender.retry(key);
		venue.deliverInTransit();
		expect(retried.kind).toBe("answered");
		expect(again.kind).toBe("missing");
		expect(venue.state.placedLegs).toBe(1);
		expect(distinctNonces(venue)).toBe(1);
	});

	it("cancels a request still in transit with a noop at its nonce, so the original never executes", async () => {
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const { store, sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		if (first.kind !== "sent") throw new Error("expected a sent request");
		const { request } = first.settlement;
		const canceled = await sender.cancel(signerFor(venue), `${request.slot}#${request.nonce}`);
		expect(canceled.kind).toBe("canceled");
		expect(venue.sentBodies().at(-1)).toMatchObject({ action: { type: "noop" }, nonce: request.nonce });
		expect(venue.deliverInTransit()).toEqual([
			{ status: "err", response: `Invalid nonce: duplicate nonce ${request.nonce}` },
		]);
		expect(venue.state.placedLegs).toBe(0);
		expect(await pendingNonce(store)).toBeNull();
	});

	it("refuses to cancel a request another agent key signed", async () => {
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const { store, sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		if (first.kind !== "sent") throw new Error("expected a sent request");
		const { request } = first.settlement;
		const canceled = await sender.cancel(signerFor(venue, OTHER_AGENT_KEY), `${request.slot}#${request.nonce}`);
		expect(canceled.kind).toBe("foreignSigner");
		expect(await pendingNonce(store)).toBe(request.nonce);
	});

	it("settles a nonce the signer has moved past as too low and looks the order up", async () => {
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const { sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		if (first.kind !== "sent") throw new Error("expected a sent request");
		venue.state.nonceFloor = Number.MAX_SAFE_INTEGER - 1;
		const { request } = first.settlement;
		const retried = await sender.retry(`${request.slot}#${request.nonce}`);
		expect(retried).toMatchObject({
			kind: "consumed",
			lookup: { kind: "order", statuses: [{ status: "unknownOid" }] },
		});
		expect(venue.state.placedLegs).toBe(0);
	});

	it("keeps a request the exchange rejects without consuming its nonce pending, however long it takes", async () => {
		venue.state.rejectWith = REVOKED;
		const { store, sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		expect(first).toMatchObject({ kind: "sent", settlement: { kind: "pending" } });
		for (const later of [31_000, 36_000, 60 * 60 * 1000]) {
			vi.setSystemTime(Date.now() + later);
			expect(await sender.retry(keyOf(first))).toMatchObject({ kind: "pending", error: REVOKED });
		}
		expect(await pendingNonce(store)).toBe(sentRequest(first).nonce);
	});

	it("blocks a new press when an order landed before its agent key was revoked", async () => {
		goesDownOnFirstSend(venue);
		const { sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		expect(first).toMatchObject({ kind: "sent", settlement: { kind: "pending" } });
		comesBackUp(venue);
		venue.state.rejectWith = REVOKED;
		vi.setSystemTime(Date.now() + 36_000);
		const second = await sender.submit(signerFor(venue, OTHER_AGENT_KEY), marketBuy());
		expect(second).toMatchObject({ kind: "blocked", earlier: { kind: "pending", error: REVOKED } });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("attributes only a TWAP that appeared after its snapshot, on its coin, with its params", async () => {
		const sameParams = { side: "B", sz: "4", minutes: 30, reduceOnly: false, randomize: false };
		const earlier = { executedSz: "0.0", executedNtl: "0.0", timestamp: Date.now() - 4 * 60 * 1000 };
		venue.seedTwap({
			time: 0,
			state: { coin: "SOL", ...sameParams, ...earlier },
			status: { status: "activated" },
			twapId: 1,
		});
		venue.state.onArrive = () => {
			venue.seedTwap({
				time: 0,
				state: { coin: "ETH", ...sameParams, ...earlier, timestamp: Date.now() },
				status: { status: "error", description: "Insufficient margin" },
				twapId: 2,
			});
			venue.state.onArrive = null;
		};
		venue.nextExchangeRequests("noReply");
		const { sender } = openTab(venue, storage, locks);
		const outcome = await sender.submit(signerFor(venue), twapBuy());
		const started = venue.twapHistory.find((record) => record.state.coin === "SOL" && record.twapId !== 1);
		expect(outcome).toMatchObject({
			kind: "sent",
			settlement: { kind: "consumed", lookup: { kind: "twap", matches: [{ twapId: started?.twapId }] } },
		});
		expect(venue.state.startedTwaps).toBe(1);
	});

	it("starts no TWAP when its request expires in transit", async () => {
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const { sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), twapBuy());
		if (first.kind !== "sent") throw new Error("expected a sent request");
		vi.setSystemTime(Date.now() + 31_000);
		const { request } = first.settlement;
		const retried = await sender.retry(`${request.slot}#${request.nonce}`);
		venue.deliverInTransit();
		expect(retried.kind).toBe("expired");
		expect(venue.state.startedTwaps).toBe(0);
	});
});

function fullStorage(): KeyValueStore {
	return failingWrites(createMemoryKeyValue());
}

function storageFullFor(prefix: string): KeyValueStore {
	return failingWrites(createMemoryKeyValue(), prefix);
}

function gate(): [Promise<void>, () => void] {
	let release = () => {};
	const opened = new Promise<void>((resolve) => {
		release = resolve;
	});
	return [opened, release];
}

function pausedAtFirstSettle(base: KeyValueStore, until: Promise<void>): KeyValueStore {
	let paused = false;
	return {
		get: (key) => base.get(key),
		keys: () => base.keys(),
		async set(key, value) {
			if (!paused && (value as SlotRecord | null)?.state === "settled") {
				paused = true;
				await until;
			}
			await base.set(key, value);
		},
	};
}

function unreadable(base: KeyValueStore): KeyValueStore {
	return {
		get: async () => {
			throw new DOMException("Connection to Indexed Database server lost.", "UnknownError");
		},
		keys: () => base.keys(),
		set: (key, value) => base.set(key, value),
	};
}

function scale(prices: string[], { buy = true, asset = SOL, sizes = prices.map(() => "1") } = {}): OrderSubmission {
	return {
		kind: "order",
		params: {
			orders: prices.map((p, index) => ({
				a: asset,
				b: buy,
				p,
				s: sizes[index],
				r: false,
				t: { limit: { tif: "FrontendMarket" as const } },
				c: nextCloid(),
			})),
			grouping: "na",
		},
		legs: prices.map((price) => ({ role: prices.length > 1 ? ("scaleLeg" as const) : ("order" as const), price })),
		label: { market: "SOL", side: buy ? "buy" : "sell", size: String(prices.length) },
	};
}

function entryWithTakeProfit(takeProfit: string): OrderSubmission {
	return {
		kind: "order",
		params: {
			orders: [
				{ a: SOL, b: true, p: "90", s: "1", r: false, t: { limit: { tif: "FrontendMarket" } }, c: nextCloid() },
				{
					a: SOL,
					b: false,
					p: takeProfit,
					s: "1",
					r: true,
					t: { trigger: { isMarket: true, triggerPx: takeProfit, tpsl: "tp" } },
					c: nextCloid(),
				},
			],
			grouping: "normalTpsl",
		},
		legs: [
			{ role: "entry", price: "90" },
			{ role: "takeProfit", price: takeProfit },
		],
		label: { market: "SOL", side: "buy", size: "1" },
	};
}

describe("order sender in a browser that cannot keep its records", () => {
	let venue: FakeExchange;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("sends nothing without site storage, so a reload cannot sign a second order", async () => {
		const locks = createMemoryLocks();
		venue.nextExchangeRequests("noReply", "lost", "lost", "lost");
		const first = await openTab(venue, null, locks).sender.submit(signerFor(venue), marketBuy());
		const afterReload = await openTab(venue, null, locks).sender.submit(signerFor(venue), marketBuy());
		expect(first).toEqual({ kind: "refused", reason: "storage" });
		expect(afterReload).toEqual({ kind: "refused", reason: "storage" });
		expect(reportSubmit(first)).toEqual({
			ok: false,
			status: "notSent",
			error: "Can't save order state in this browser. Enable site storage to trade.",
		});
		expect(venue.exchangeRequests).toEqual([]);
	});

	it("sends nothing when storage is full, from this tab, a reload or a second tab", async () => {
		const storage = fullStorage();
		const locks = createMemoryLocks();
		venue.nextExchangeRequests("noReply", "lost", "lost", "lost");
		const tabA = openTab(venue, storage, locks);
		const tabB = openTab(venue, storage, locks);
		expect(await tabA.sender.submit(signerFor(venue), marketBuy())).toEqual({ kind: "refused", reason: "storage" });
		expect(await tabB.sender.submit(signerFor(venue), marketBuy())).toEqual({ kind: "refused", reason: "storage" });
		expect(venue.state.placedLegs).toBe(0);
	});

	it("refuses before it signs, so no wallet is asked to sign an order that cannot be sent", async () => {
		const clock = { now: vi.fn(async () => Date.now()), estimate: () => Date.now(), warm() {} };
		const { sender } = openTab(venue, fullStorage(), createMemoryLocks(), { clock });
		expect(await sender.submit(signerFor(venue), marketBuy())).toEqual({ kind: "refused", reason: "storage" });
		expect(clock.now).not.toHaveBeenCalled();
	});

	it("sends nothing when the signed request itself cannot be saved", async () => {
		const storage = storageFullFor("hypeterminal:pending-request:v2:");
		const { sender } = openTab(venue, storage, createMemoryLocks());
		const outcome = await sender.submit(signerFor(venue), marketBuy());
		expect(outcome).toEqual({ kind: "refused", reason: "storage" });
		expect(venue.exchangeRequests).toEqual([]);
	});

	it("sends nothing and keeps the earlier request when its record cannot be read", async () => {
		const storage = createMemoryKeyValue();
		const locks = createMemoryLocks();
		venue.nextExchangeRequests("noReply", "lost", "lost", "lost");
		const first = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		const sentBefore = venue.exchangeRequests.length;
		const blind = openTab(venue, unreadable(storage), locks);
		expect(await blind.sender.submit(signerFor(venue), marketBuy())).toEqual({ kind: "refused", reason: "storage" });
		expect(await blind.sender.retry(keyOf(first))).toEqual({ kind: "refused", reason: "storage" });
		expect(venue.exchangeRequests).toHaveLength(sentBefore);
		expect(venue.state.placedLegs).toBe(1);
		expect(await pendingNonce(openTab(venue, storage, locks).store)).toBe(sentRequest(first).nonce);
	});

	it("sends nothing without Web Locks, so two tabs cannot both sign", async () => {
		const storage = createMemoryKeyValue();
		const tabA = openTab(venue, storage, null);
		const tabB = openTab(venue, storage, null);
		const outcomes = await Promise.all([
			tabA.sender.submit(signerFor(venue), marketBuy()),
			tabB.sender.submit(signerFor(venue), marketBuy()),
		]);
		expect(outcomes).toEqual([
			{ kind: "refused", reason: "locks" },
			{ kind: "refused", reason: "locks" },
		]);
		expect(reportSubmit(outcomes[0])).toMatchObject({ status: "notSent", error: expect.stringMatching(/HTTPS/) });
		expect(venue.exchangeRequests).toEqual([]);
		expect(await tabA.store.read(SLOT)).toBeNull();
	});
});

describe("order sender with a press that waited on the slot", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("asks for a second press when another tab's order went through while this press waited", async () => {
		const locks = createMemoryLocks();
		let release = () => {};
		const gate = new Promise<void>((resolve) => {
			release = resolve;
		});
		const slowLocks: LockManagerLike = {
			async request(name, callback) {
				await gate;
				return locks.request(name, callback);
			},
		};
		const tabA = openTab(venue, storage, locks);
		const tabB = openTab(venue, storage, slowLocks);
		const pressA = tabA.sender.submit(signerFor(venue), marketBuy());
		const pressB = tabB.sender.submit(signerFor(venue), marketBuy());
		expect(await pressA).toMatchObject({ kind: "sent", settlement: { kind: "answered" } });
		release();
		const outcome = await pressB;
		expect(outcome).toEqual({ kind: "refused", reason: "slotMoved", to: "settled" });
		expect(reportSubmit(outcome)).toEqual({
			ok: false,
			status: "notSent",
			error: "Not sent. Another order on this market was just settled in another tab. Press again to send a new one.",
		});
		expect(venue.state.placedLegs).toBe(1);
	});
});

describe("order sender settling only on the exchange's reply", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("keeps an unconfirmed order pending when the device clock runs ahead, so its late original executes once", async () => {
		let ahead = 0;
		const clock: ExchangeClock = {
			now: async () => Date.now() + ahead,
			estimate: () => Date.now() + ahead,
			warm() {},
		};
		const { sender } = openTab(venue, storage, locks, { clock });
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		ahead = 36_000;
		venue.state.rejectWith = "Temporary pre-nonce rejection";
		expect(await sender.retry(keyOf(first))).toMatchObject({ kind: "pending" });
		venue.state.rejectWith = null;
		const second = await sender.submit(signerFor(venue), marketBuy());
		venue.deliverInTransit();
		expect(second).toMatchObject({ kind: "blocked", earlier: { kind: "answered" } });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("blocks a press after expiry when the original filled but its agent was replaced and lookups lag", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("noReply", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		const original = sentRequest(first);
		vi.setSystemTime(Date.now() + 36_000);
		venue.state.lookupLag = 3;
		venue.state.onArrive = (body) => {
			venue.state.rejectWith = body.nonce === original.nonce ? REVOKED : null;
		};
		const second = await sender.submit(signerFor(venue, OTHER_AGENT_KEY), marketBuy());
		expect(second).toMatchObject({ kind: "blocked", earlier: { kind: "pending" } });
		expect(reportSubmit(second)).toEqual({
			ok: false,
			status: "notSent",
			error: "Not sent. An earlier order on this market is not confirmed yet. Retry, cancel or dismiss it first.",
		});
		expect(venue.state.placedLegs).toBe(1);
	});

	it("reports an order whose nonce a later resend found consumed as unknown, not as an earlier attempt's rejection", async () => {
		venue.nextExchangeRequests("deliver", "noReply");
		venue.state.lookupLag = 10;
		let arrivals = 0;
		venue.state.onArrive = () => {
			arrivals++;
			venue.state.rejectWith = arrivals === 1 ? REVOKED : null;
		};
		const outcome = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		expect(JSON.stringify(reportSubmit(outcome))).not.toContain("does not exist");
		expect(outcome).toMatchObject({ kind: "sent", settlement: { kind: "consumed" } });
		expect(reportSubmit(outcome)).toEqual({
			ok: false,
			status: "unknown",
			error: "Order not found on the exchange. It will not be sent again. Check open orders.",
		});
		expect(venue.state.placedLegs).toBe(1);
	});

	it("never reports a superseded rejection once a later resend lands the order", async () => {
		venue.state.rejectWith = "Too many requests";
		venue.nextExchangeRequests("deliver", "noReply", "deliver");
		let sends = 0;
		venue.state.onSend = () => {
			sends++;
			if (sends === 2) venue.state.rejectWith = null;
		};
		venue.state.lookupLag = 3;
		const outcome = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		expect(venue.state.placedLegs).toBe(1);
		const report = reportSubmit(outcome);
		expect(JSON.stringify(report)).not.toContain("Too many requests");
		expect(report).toMatchObject({ ok: false, status: "unknown" });
	});

	it("unblocks a market only through a confirmed dismissal, which it records", async () => {
		const { store, sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + 60 * 60 * 1000);
		venue.nextExchangeRequests("lost", "lost", "lost");
		expect((await sender.retry(keyOf(first))).kind).toBe("pending");
		expect((await sender.cancel(signerFor(venue, OTHER_AGENT_KEY), keyOf(first))).kind).toBe("foreignSigner");
		expect(await sender.submit(signerFor(venue, OTHER_AGENT_KEY), marketBuy())).toMatchObject({
			kind: "blocked",
			earlier: { kind: "pending" },
		});
		venue.nextExchangeRequests("lost", "lost");
		const inspection = await sender.inspect(keyOf(first));
		expect(inspection).toMatchObject({
			kind: "inspected",
			lookup: { kind: "order", statuses: [{ status: "unknownOid" }] },
		});
		expect(await pendingNonce(store)).toBe(sentRequest(first).nonce);
		if (inspection.kind !== "inspected") throw new Error("expected an inspection");
		expect(inspection.remainingMs).toBeLessThan(0);
		const dismissedAt = Date.now();
		const dismissed = await sender.dismiss(keyOf(first), inspection.lookup);
		expect(dismissed).toMatchObject({ kind: "dismissed" });
		const next = await sender.submit(signerFor(venue, OTHER_AGENT_KEY), marketBuy());
		expect(next).toMatchObject({ kind: "sent", settlement: { kind: "answered" } });
		expect(venue.state.placedLegs).toBe(1);
		expect(await pendingNonce(store)).toBeNull();
		expect(await storage.get(`hypeterminal:dismissed-request:v1:${keyOf(first)}`)).toMatchObject({
			request: { nonce: sentRequest(first).nonce },
			dismissedAt,
			lookup: { kind: "order", statuses: [{ status: "unknownOid" }] },
		});
	});

	it("keeps a request pending when its lookup finds nothing", async () => {
		venue.state.exchangeDown = true;
		const { store, sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + 60_000);
		expect(await sender.inspect(keyOf(first))).toMatchObject({
			lookup: { statuses: [{ status: "unknownOid" }] },
		});
		expect(await pendingNonce(store)).toBe(sentRequest(first).nonce);
		expect(await sender.submit(signerFor(venue), marketBuy())).toMatchObject({ kind: "blocked" });
	});

	it("asks for a second press when an expired request's lookup cannot be read", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		venue.state.infoDown = true;
		const blocked = await sender.submit(signerFor(venue), marketBuy());
		expect(blocked).toMatchObject({ kind: "blocked", earlier: { kind: "expired", lookup: { statuses: null } } });
		expect(distinctNonces(venue)).toBe(1);
		venue.state.infoDown = false;
		expect(await sender.submit(signerFor(venue), marketBuy())).toMatchObject({ kind: "sent" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("keeps a request pending when its Cancel is refused for a reason that proves nothing", async () => {
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const { store, sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), marketBuy());
		venue.state.rejectWith = REVOKED;
		const canceled = await sender.cancel(signerFor(venue), keyOf(first));
		expect(canceled).toMatchObject({ kind: "pending", error: REVOKED });
		expect(await pendingNonce(store)).toBe(sentRequest(first).nonce);
		venue.state.rejectWith = null;
		venue.deliverInTransit();
		expect(venue.state.placedLegs).toBe(1);
	});

	it("never lets one tab's late settlement overwrite another tab's newer request", async () => {
		let release = () => {};
		const gate = new Promise<void>((resolve) => {
			release = resolve;
		});
		const tabA = openTab(venue, storage, locks, { sleep: () => gate });
		const tabB = openTab(venue, storage, locks);
		venue.nextExchangeRequests("lost");
		const pressA = tabA.sender.submit(signerFor(venue), marketBuy());
		await vi.waitFor(() => expect(venue.exchangeRequests).toHaveLength(1));
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		venue.nextExchangeRequests("deliver", "lost", "lost", "lost", "lost");
		const pressB = await tabB.sender.submit(signerFor(venue), marketBuy());
		const requestB = sentRequest(pressB);
		expect(await pendingNonce(tabB.store)).toBe(requestB.nonce);
		release();
		expect(await pressA).toMatchObject({ kind: "sent", settlement: { kind: "consumed" } });
		expect(await pendingNonce(tabA.store)).toBe(requestB.nonce);
	});

	it("never lets a settlement that read the slot before another tab's write land on top of it", async () => {
		const [aWrite, releaseAWrite] = gate();
		const [bWrite, releaseBWrite] = gate();
		const [aSleep, releaseASleep] = gate();
		const tabA = openTab(venue, pausedAtFirstSettle(storage, aWrite), locks, { sleep: () => aSleep });
		const tabB = openTab(venue, pausedAtFirstSettle(storage, bWrite), locks);
		venue.nextExchangeRequests("lost", "deliver", "deliver", "lost", "lost", "lost", "lost");
		const pressA = tabA.sender.submit(signerFor(venue), marketBuy());
		await vi.waitFor(() => expect(venue.exchangeRequests).toHaveLength(1));
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		const pressB = tabB.sender.submit(signerFor(venue), marketBuy());
		await vi.waitFor(() => expect(venue.exchangeRequests).toHaveLength(2));
		releaseASleep();
		await vi.waitFor(() => expect(venue.exchangeRequests).toHaveLength(3));
		await new Promise((resolve) => setTimeout(resolve, 20));
		releaseBWrite();
		const requestB = sentRequest(await pressB);
		releaseAWrite();
		expect(await pressA).toMatchObject({ kind: "sent", settlement: { kind: "consumed" } });
		expect(await pendingNonce(tabB.store)).toBe(requestB.nonce);
	});

	it("never acts on a newer request from a row whose own request has settled", async () => {
		const { store, sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		venue.nextExchangeRequests("deliver", "lost", "lost", "lost", "lost");
		const second = await sender.submit(signerFor(venue), marketBuy());
		const sentBefore = venue.exchangeRequests.length;
		expect(await sender.retry(keyOf(first))).toEqual({ kind: "missing" });
		expect(await sender.cancel(signerFor(venue), keyOf(first))).toEqual({ kind: "missing" });
		expect(venue.exchangeRequests).toHaveLength(sentBefore);
		expect(await pendingNonce(store)).toBe(sentRequest(second).nonce);
	});
});

describe("order sender with twaps", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("signs no twap while its history snapshot cannot be read", async () => {
		const tab = openTab(venue, storage, locks);
		await tab.clock.now();
		venue.state.infoDown = true;
		const outcome = await tab.sender.submit(signerFor(venue), twapBuy());
		expect(outcome).toEqual({ kind: "refused", reason: "twapHistory" });
		expect(venue.exchangeRequests).toEqual([]);
		expect(venue.state.startedTwaps).toBe(0);
	});

	it("blocks a second twap after expiry when the first landed and its agent was replaced", async () => {
		goesDownOnFirstSend(venue);
		const { sender } = openTab(venue, storage, locks);
		expect(await sender.submit(signerFor(venue), twapBuy())).toMatchObject({ settlement: { kind: "pending" } });
		comesBackUp(venue);
		venue.state.rejectWith = REVOKED;
		vi.setSystemTime(Date.now() + 36_000);
		const second = await sender.submit(signerFor(venue, OTHER_AGENT_KEY), twapBuy());
		expect(second).toMatchObject({ kind: "blocked", earlier: { kind: "pending" } });
		expect(venue.state.startedTwaps).toBe(1);
	});

	it("never reports another request's matching twap as this one started", async () => {
		venue.state.twapError = "Insufficient margin";
		venue.nextExchangeRequests("noReply");
		venue.state.onArrive = () => {
			venue.seedTwap({
				time: 0,
				twapId: 123,
				state: {
					coin: "SOL",
					side: "B",
					sz: "4",
					minutes: 30,
					reduceOnly: false,
					randomize: false,
					timestamp: Date.now(),
					executedSz: "0",
					executedNtl: "0",
				},
				status: { status: "activated" },
			});
			venue.state.onArrive = null;
		};
		const outcome = await openTab(venue, storage, locks).sender.submit(signerFor(venue), twapBuy());
		expect(reportSubmit(outcome).ok).toBe(false);
		expect(outcome).toMatchObject({ settlement: { kind: "consumed", lookup: { matches: [{ twapId: 123 }] } } });
		expect(reportSubmit(outcome)).toEqual({
			ok: false,
			status: "unknown",
			error:
				"TWAP status unknown. A matching TWAP appeared in your history, but it can't be confirmed as this one. It will not be sent again. Check the TWAP tab.",
		});
		expect(venue.state.startedTwaps).toBe(0);
	});
});

describe("order sender seen from another tab", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("leaves another tab's send out of its list while it is in flight", async () => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		const bus = createMemoryBus();
		let release = () => {};
		const gate = new Promise<void>((resolve) => {
			release = resolve;
		});
		const tabA = openTab(venue, storage, locks, { bus: bus.join(), sleep: () => gate });
		const tabB = openTab(venue, storage, locks, { bus: bus.join() });
		const unsubscribe = tabB.sender.subscribe(() => {});
		await tabB.clock.now();
		venue.nextExchangeRequests("lost");
		const pressA = tabA.sender.submit(signerFor(venue), marketBuy());
		await vi.waitFor(() => expect(tabB.store.pending()).toHaveLength(1));
		expect(tabB.sender.list(TEST_USER)).toEqual([]);
		release();
		expect(await pressA).toMatchObject({ kind: "sent", settlement: { kind: "answered" } });
		await vi.waitFor(() => expect(tabB.store.pending()).toHaveLength(0));
		unsubscribe();
	});

	it("keeps a request written while its list was being reloaded", async () => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = sentRequest(await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy()));
		const tab = openTab(venue, storage, locks);
		const otherSlot = getRequestSlot("testnet", TEST_USER, 4);
		const refreshing = tab.store.refresh();
		const writing = tab.store.write(otherSlot, pendingRecord({ ...first, slot: otherSlot }, []));
		await Promise.all([refreshing, writing]);
		expect(
			tab.store
				.pending()
				.map((request) => request.slot)
				.sort(),
		).toEqual([otherSlot, SLOT].sort());
	});

	it("shows another tab's unconfirmed request once the grace period ends, and tells its listeners", async () => {
		vi.useFakeTimers({ now: new Date("2026-11-14T12:00:00Z") });
		const bus = createMemoryBus();
		const tabA = openTab(venue, storage, locks, { bus: bus.join() });
		const tabB = openTab(venue, storage, locks, { bus: bus.join() });
		const notified = vi.fn();
		const unsubscribe = tabB.sender.subscribe(notified);
		await tabB.clock.now();
		venue.state.exchangeDown = true;
		const outcome = await tabA.sender.submit(signerFor(venue), marketBuy());
		await vi.waitFor(() => expect(tabB.store.pending()).toHaveLength(1));
		expect(tabB.sender.list(TEST_USER)).toEqual([]);
		notified.mockClear();
		await vi.advanceTimersByTimeAsync(IN_FLIGHT_GRACE_MS);
		expect(notified).toHaveBeenCalled();
		expect(tabB.sender.list(TEST_USER).map(getRequestKey)).toEqual([keyOf(outcome)]);
		unsubscribe();
	});
});

describe("order sender holding a market after a partial result", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
		venue.state.legOutcome = (order) =>
			order.p === "95" ? { status: { error: "bad price" }, lookup: "rejected" } : undefined;
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("holds a corrected plan when another tab settled the partial before its own reply came back", async () => {
		const tabA = openTab(venue, storage, locks);
		const tabB = openTab(venue, storage, locks);
		const [replyHeld, releaseReply] = gate();
		const [arrived, markArrived] = gate();
		holdFirstReply(venue, markArrived, replyHeld);
		const pressA = tabA.sender.submit(signerFor(venue), scale(["90", "95"]));
		await arrived;
		venue.state.lookupLag = 100;
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "blocked" });
		releaseReply();
		expect(reportSubmit(await pressA)).toMatchObject({ error: "1 of 2 legs placed. Leg 2 at 95 rejected: bad price" });
		venue.state.lookupLag = 0;
		const corrected = await tabA.sender.submit(signerFor(venue), scale(["90", "96"]));
		expect(venue.state.placedLegs).toBe(1);
		expect(corrected).toMatchObject({ kind: "held" });
		expect(reportSubmit(corrected)).toMatchObject({
			error: expect.stringContaining("Leg 1 at 90 placed, Leg 2 at 95 rejected."),
		});
		expect(await tabA.sender.submit(signerFor(venue), scale(["96"]))).toMatchObject({ kind: "sent" });
		expect(venue.state.placedLegs).toBe(2);
	});

	it("keeps holding a plan another tab left unconfirmed even once its own reply shows every leg placed", async () => {
		const tabA = openTab(venue, storage, locks);
		const tabB = openTab(venue, storage, locks);
		const [replyHeld, releaseReply] = gate();
		const [arrived, markArrived] = gate();
		holdFirstReply(venue, markArrived, replyHeld);
		const pressA = tabA.sender.submit(signerFor(venue), scale(["90", "91"]));
		await arrived;
		venue.state.lookupLag = 100;
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "92"]))).toMatchObject({ kind: "blocked" });
		releaseReply();
		expect(reportSubmit(await pressA)).toEqual({ ok: true, outcome: "filled" });
		const again = await tabB.sender.submit(signerFor(venue), scale(["90", "92"]));
		expect(venue.state.placedLegs).toBe(2);
		expect(reportSubmit(again)).toMatchObject({
			error: expect.stringContaining("Leg 1 at 90 placed, Leg 2 at 91 placed."),
		});
	});

	it("keeps holding when the exchange clock cannot be read as it checks the hold", async () => {
		let clockDown = false;
		const clock: ExchangeClock = {
			async now() {
				if (!clockDown) return Date.now();
				clockDown = false;
				throw new Error("Exchange clock unavailable");
			},
			estimate: () => Date.now(),
			warm() {},
		};
		const { sender } = openTab(venue, storage, locks, { clock });
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		vi.setSystemTime(Date.now() + PARTIAL_HOLD_MS + 1000);
		clockDown = true;
		expect(await sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("holds a corrected plan while no leg of the last one could be confirmed", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("noReply");
		venue.state.lookupLag = 100;
		const first = await sender.submit(signerFor(venue), scale(["90", "95"]));
		const corrected = await sender.submit(signerFor(venue), scale(["90", "96"]));
		expect(venue.state.placedLegs).toBe(1);
		expect(first).toMatchObject({ settlement: { kind: "consumed" } });
		expect(corrected).toMatchObject({ kind: "held" });
	});

	it("keeps holding a corrected plan while one leg is still unconfirmed after a duplicate nonce", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("noReply");
		venue.state.lookupLag = 5;
		const first = await sender.submit(signerFor(venue), scale(["90", "91"]));
		const corrected = await sender.submit(signerFor(venue), scale(["90", "92"]));
		expect(venue.state.placedLegs).toBe(2);
		expect(reportSubmit(first)).toMatchObject({ status: "unknown" });
		expect(corrected).toMatchObject({ kind: "held" });
	});

	it("keeps the hold through a separate order for the missing leg whose own result is unknown", async () => {
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		venue.nextExchangeRequests("noReply");
		venue.state.lookupLag = 3;
		const missingLeg = await sender.submit(signerFor(venue), scale(["96"]));
		venue.state.lookupLag = 0;
		const corrected = await sender.submit(signerFor(venue), scale(["90", "96"]));
		expect(venue.state.placedLegs).toBe(2);
		expect(reportSubmit(missingLeg)).toMatchObject({ status: "unknown" });
		expect(corrected).toMatchObject({ kind: "held" });
	});

	it("names the legs that placed on a held press and offers no partial resend", async () => {
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		const corrected = await sender.submit(signerFor(venue), scale(["90", "96"], { sizes: ["10", "1"] }));
		expect(reportSubmit(corrected)).toEqual({
			ok: false,
			status: "notSent",
			error:
				"Not sent. Your last order on this market: Leg 1 at 90 placed, Leg 2 at 95 rejected. Sending the same order again could place those legs twice. Check open orders and send only the missing legs as a new order.",
		});
		expect(corrected).not.toHaveProperty("offer");
		expect(venue.orderRequests()).toHaveLength(1);
	});

	it("stops holding once the window has passed and every leg's fate is known", async () => {
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		expect(sender.listHolds(TEST_USER)).toHaveLength(1);
		expect(sender.listHolds("0x0000000000000000000000000000000000000002")).toEqual([]);
		vi.setSystemTime(Date.now() + PARTIAL_HOLD_MS);
		expect(sender.listHolds(TEST_USER)).toEqual([]);
		expect(await sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "sent" });
	});

	it("keeps holding past the window while a lookup still cannot find an unconfirmed leg", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("noReply");
		venue.state.lookupLag = 1000;
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		vi.setSystemTime(Date.now() + PARTIAL_HOLD_MS + 1000);
		expect(await sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("holds a scale order with an unreadable leg instead of reporting a full fill", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.state.legOutcome = (_, index) => (index === 1 ? { status: null, lookup: "filled" } : undefined);
		const first = await sender.submit(signerFor(venue), scale(["90", "91"]));
		expect(reportSubmit(first)).toEqual({
			ok: false,
			status: "unknown",
			error: "1 of 2 legs placed. Leg 2 at 91 not confirmed. It will not be sent again. Check open orders.",
		});
		expect(await sender.submit(signerFor(venue), scale(["90", "92"]))).toMatchObject({ kind: "held" });
		expect(venue.orderRequests()).toHaveLength(1);
	});

	it("keeps holding past the window when the exchange answered fewer legs than it was sent", async () => {
		const { sender } = openTab(venue, storage, locks);
		answerOnlyFirstLeg(venue);
		venue.state.lookupLag = 1000;
		const first = await sender.submit(signerFor(venue), scale(["90", "91"]));
		expect(first).toMatchObject({ settlement: { kind: "answered" } });
		expect(reportSubmit(first)).toEqual({
			ok: false,
			status: "unknown",
			error: "1 of 2 legs placed. Leg 2 at 91 not confirmed. It will not be sent again. Check open orders.",
		});
		vi.setSystemTime(Date.now() + PARTIAL_HOLD_MS + 1000);
		expect(await sender.submit(signerFor(venue), scale(["90", "92"]))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(2);
	});

	it("releases a hold past the window once a lookup confirms every leg", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("noReply");
		venue.state.lookupLag = 6;
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		vi.setSystemTime(Date.now() + PARTIAL_HOLD_MS + 1000);
		expect(await sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "sent" });
	});

	it("holds an entry whose take profit was rejected", async () => {
		venue.state.legOutcome = (order) =>
			"trigger" in order.t ? { status: { error: "Invalid TP/SL price. asset=5" }, lookup: "rejected" } : undefined;
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), entryWithTakeProfit("100"));
		expect(await sender.submit(signerFor(venue), entryWithTakeProfit("101"))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("measures the hold window from the later of two results for one request", async () => {
		const tabA = openTab(venue, storage, locks);
		const tabB = openTab(venue, storage, locks);
		const [replyHeld, releaseReply] = gate();
		const [arrived, markArrived] = gate();
		holdFirstReply(venue, markArrived, replyHeld);
		const pressA = tabA.sender.submit(signerFor(venue), scale(["90", "95"]));
		await arrived;
		venue.state.lookupLag = 100;
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "blocked" });
		vi.setSystemTime(Date.now() + 4 * 60_000);
		releaseReply();
		await pressA;
		venue.state.lookupLag = 0;
		vi.setSystemTime(Date.now() + 2 * 60_000);
		expect(await tabA.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("keeps a leg placed when a later reply for the same request calls it rejected", async () => {
		const tabA = openTab(venue, storage, locks);
		const tabB = openTab(venue, storage, locks);
		const [replyHeld, releaseReply] = gate();
		const [arrived, markArrived] = gate();
		venue.state.onReply = async (reply) => {
			venue.state.onReply = null;
			markArrived();
			await replyHeld;
			const rejected = { error: "Order has invalid price." };
			(reply as { response: { data: { statuses: unknown[] } } }).response.data.statuses = [rejected, rejected];
		};
		const pressA = tabA.sender.submit(signerFor(venue), scale(["90", "95"]));
		await arrived;
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "blocked" });
		releaseReply();
		await pressA;
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("starts no hold when the exchange rejects a whole two-leg order with one error", async () => {
		venue.state.legOutcome = () => ({ status: { error: "Order has invalid price." }, lookup: "rejected" });
		answerOnlyFirstLeg(venue);
		const { sender } = openTab(venue, storage, locks);
		const first = await sender.submit(signerFor(venue), scale(["90", "95"]));
		expect(reportSubmit(first)).toEqual({ ok: false, status: "failed", error: "Order has invalid price." });
		venue.state.legOutcome = null;
		venue.state.onReply = null;
		expect(await sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "sent" });
		expect(venue.state.placedLegs).toBe(2);
	});

	it("starts a hold recorded while the exchange clock was unreadable only once the clock reads again", async () => {
		venue.nextExchangeRequests("noReply", "noReply", "noReply", "noReply");
		await openTab(venue, storage, locks).sender.submit(signerFor(venue), scale(["90", "95"]));
		vi.setSystemTime(Date.now() + 10 * 60_000);
		let clockDown = false;
		const clock: ExchangeClock = {
			async now() {
				if (clockDown) throw new Error("Exchange clock unavailable");
				return Date.now();
			},
			estimate: () => Date.now(),
			warm() {},
		};
		const tabB = openTab(venue, storage, locks, { clock });
		venue.state.onSend = () => {
			clockDown = true;
		};
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "blocked" });
		expect(tabB.sender.listHolds(TEST_USER)).toMatchObject([{ hold: { since: null, fates: ["placed", "rejected"] } }]);
		venue.state.onSend = null;
		clockDown = false;
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		vi.setSystemTime(Date.now() + PARTIAL_HOLD_MS - 1000);
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		vi.setSystemTime(Date.now() + 1000);
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "sent" });
		expect(venue.state.placedLegs).toBe(3);
	});

	it("lists a hold no lookup can settle and releases it only through a recorded Dismiss", async () => {
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const tabA = openTab(venue, storage, locks);
		const first = await tabA.sender.submit(signerFor(venue), scale(["90", "91"]));
		venue.state.nonceFloor = sentRequest(first).nonce;
		expect(await tabA.sender.retry(keyOf(first))).toMatchObject({ kind: "consumed" });
		vi.setSystemTime(Date.now() + 24 * 60 * 60_000);
		const tabB = openTab(venue, storage, locks);
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "92"]))).toMatchObject({ kind: "held" });
		const [held] = tabB.sender.listHolds(TEST_USER);
		expect(held).toMatchObject({
			slot: SLOT,
			hold: { nonce: sentRequest(first).nonce, fates: ["unknown", "unknown"] },
		});
		expect(await tabB.sender.dismissHold(held.slot, { ...held.hold, fates: ["placed", "unknown"] })).toMatchObject({
			kind: "missing",
		});
		expect(describeHoldDismissal(held.hold)).toBe(
			"Known placed: none. Unknown: Leg 1 at 90, Leg 2 at 91. Dismiss the hold? Sending the same order again could place an already placed leg twice.",
		);
		expect(await tabB.sender.dismissHold(held.slot, held.hold)).toMatchObject({ kind: "holdDismissed" });
		expect(storage.items.get(`hypeterminal:dismissed-request:v1:${SLOT}#hold-${held.hold.nonce}`)).toMatchObject({
			kind: "hold",
			hold: { fates: ["unknown", "unknown"] },
		});
		expect(tabB.sender.listHolds(TEST_USER)).toEqual([]);
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "92"]))).toMatchObject({ kind: "sent" });
		expect(venue.state.placedLegs).toBe(2);
	});

	it("restarts the hold window when a later result for the request lands without the exchange clock", async () => {
		let clockDown = false;
		const clock: ExchangeClock = {
			async now() {
				if (clockDown) throw new Error("Exchange clock unavailable");
				return Date.now();
			},
			estimate: () => Date.now(),
			warm() {},
		};
		const tabA = openTab(venue, storage, locks, { clock });
		const tabB = openTab(venue, storage, locks);
		const [replyHeld, releaseReply] = gate();
		const [arrived, markArrived] = gate();
		holdFirstReply(venue, markArrived, replyHeld);
		const pressA = tabA.sender.submit(signerFor(venue), scale(["90", "95"]));
		await arrived;
		venue.state.lookupLag = 100;
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "blocked" });
		vi.setSystemTime(Date.now() + 4 * 60_000);
		clockDown = true;
		releaseReply();
		await pressA;
		clockDown = false;
		venue.state.lookupLag = 0;
		vi.setSystemTime(Date.now() + 2 * 60_000);
		expect(await tabB.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("dismisses only the hold it showed and keeps the others on the market", async () => {
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		await sender.submit(signerFor(venue), scale(["90", "95"], { buy: false }));
		const buyHold = sender.listHolds(TEST_USER).find(({ hold }) => hold.buy);
		if (!buyHold) throw new Error("expected a hold on the buy");
		expect(await sender.dismissHold(buyHold.slot, buyHold.hold)).toMatchObject({ kind: "holdDismissed" });
		expect(await sender.submit(signerFor(venue), scale(["90", "96"], { buy: false }))).toMatchObject({ kind: "held" });
		expect(await sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "sent" });
	});

	it("keeps a hold when its dismissal cannot be recorded", async () => {
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		const [held] = sender.listHolds(TEST_USER);
		const tab = openTab(venue, failingWrites(storage, "hypeterminal:dismissed-request:"), locks);
		expect(await tab.sender.dismissHold(held.slot, held.hold)).toMatchObject({ kind: "refused", reason: "storage" });
		expect(await tab.sender.submit(signerFor(venue), scale(["90", "96"]))).toMatchObject({ kind: "held" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("sends a different order on the same market at once", async () => {
		const { sender } = openTab(venue, storage, locks);
		await sender.submit(signerFor(venue), scale(["90", "95"]));
		expect(await sender.submit(signerFor(venue), scale(["90", "96"], { buy: false }))).toMatchObject({ kind: "sent" });
		expect(await sender.submit(signerFor(venue), scale(["91"]))).toMatchObject({ kind: "sent" });
		expect(await sender.submit(signerFor(venue), entryWithTakeProfit("100"))).toMatchObject({ kind: "sent" });
	});
});

describe("order sender over a record it cannot read", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	async function sendInTransit() {
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		return openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
	}

	it("refuses a press over a stored record missing a field, so an order in flight is not signed over", async () => {
		await sendInTransit();
		rewriteStoredRequest(storage, ({ expiresAfter: _dropped, ...request }) => request);
		const press = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		venue.deliverInTransit();
		expect(venue.state.placedLegs).toBe(1);
		expect(reportSubmit(press)).toMatchObject({
			status: "notSent",
			error: expect.stringContaining("Can't read a pending order for this market."),
		});
	});

	it("refuses a press over a record another app version wrote", async () => {
		await sendInTransit();
		rewriteStoredRequest(storage, (request) => ({ ...request, kind: "orderV2" }));
		const press = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		venue.deliverInTransit();
		expect(venue.state.placedLegs).toBe(1);
		expect(press).toMatchObject({ kind: "refused", reason: "unreadableRecord", slot: SLOT });
	});

	it("reads a record stamped with another schema version as unreadable", async () => {
		await sendInTransit();
		const [key, record] = storedSlotEntry(storage);
		storage.items.set(key, { ...record, version: 2 });
		const press = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		expect(press).toMatchObject({ kind: "refused", reason: "unreadableRecord" });
		expect(venue.state.placedLegs).toBe(0);
	});

	it("clears an unreadable record only through a confirmed dismissal of what it showed, and keeps a copy", async () => {
		await sendInTransit();
		rewriteStoredRequest(storage, (request) => ({ ...request, kind: "orderV2" }));
		const { sender } = openTab(venue, storage, locks);
		const press = await sender.submit(signerFor(venue), marketBuy());
		if (press.kind !== "refused" || press.reason !== "unreadableRecord")
			throw new Error("expected an unreadable refusal");
		expect(await sender.dismissUnreadable(press.slot, "{}")).toEqual({ kind: "missing" });
		expect(await sender.dismissUnreadable(press.slot, press.raw)).toEqual({ kind: "cleared", slot: SLOT });
		expect([...storage.items.values()]).toContainEqual(expect.objectContaining({ slot: SLOT, raw: press.raw }));
		expect(await sender.submit(signerFor(venue), marketBuy())).toMatchObject({ kind: "sent" });
	});
});

describe("order sender offering Dismiss", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("refuses to dismiss a request that can still execute while its own signer is here", async () => {
		const tabA = openTab(venue, storage, locks);
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const first = await tabA.sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + 11_000);
		const tabB = openTab(venue, storage, locks);
		const inspection = await tabB.sender.inspect(keyOf(first), signerFor(venue));
		await tabB.sender.dismiss(keyOf(first), lookupOf(inspection), signerFor(venue));
		const next = await tabB.sender.submit(signerFor(venue), marketBuy());
		venue.deliverInTransit();
		expect(venue.state.placedLegs).toBe(1);
		expect(inspection.kind).not.toBe("inspected");
		expect(next).toMatchObject({ kind: "blocked" });
	});

	it("refuses to dismiss a request that can still execute before the trading wallet is ready", async () => {
		const tabA = openTab(venue, storage, locks);
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const first = await tabA.sender.submit(signerFor(venue), marketBuy());
		const tabB = openTab(venue, storage, locks);
		const inspection = await tabB.sender.inspect(keyOf(first), null);
		const dismissed = await tabB.sender.dismiss(keyOf(first), { kind: "order", statuses: null }, null);
		const next = await tabB.sender.submit(signerFor(venue), marketBuy());
		venue.deliverInTransit();
		expect(inspection.kind).toBe("live");
		expect(dismissed.kind).toBe("live");
		expect(next).toMatchObject({ kind: "blocked" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("keeps a 5 s margin past expiry before a request can be dismissed", async () => {
		const tabA = openTab(venue, storage, locks);
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const first = await tabA.sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(sentRequest(first).expiresAfter - 500);
		const ahead: ExchangeClock = {
			now: async () => venue.exchangeNow() + 1000,
			estimate: () => venue.exchangeNow() + 1000,
			warm() {},
		};
		const tabB = openTab(venue, storage, locks, { clock: ahead });
		venue.nextExchangeRequests("lost", "lost");
		const inspection = await tabB.sender.inspect(keyOf(first), signerFor(venue));
		await tabB.sender.dismiss(keyOf(first), lookupOf(inspection), signerFor(venue));
		await tabB.sender.submit(signerFor(venue), marketBuy());
		venue.deliverInTransit();
		expect(venue.state.placedLegs).toBe(1);
		expect(inspection.kind).not.toBe("inspected");
	});

	it("tells how long a request can still execute in device time when another agent signed it", async () => {
		venue.state.clockSkewMs = -6 * 60_000;
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + 11_000);
		const other = signerFor(venue, OTHER_AGENT_KEY);
		const until = new Date(Date.now() + 24_000).toLocaleTimeString();
		const canceled = reportRequestOutcome(await sender.cancel(other, keyOf(first)));
		const inspection = await sender.inspect(keyOf(first), other);
		if (inspection.kind !== "inspected") throw new Error(`expected an inspection, got ${inspection.kind}`);
		expect(canceled).toMatchObject({ status: "unsettled", error: expect.stringContaining(until) });
		expect(describeInspection(inspection)).toContain(`It can still execute until ${until}.`);
		expect(canceled).toMatchObject({ canDismiss: true });
	});

	it("offers Dismiss only once a resend past expiry and its margin has failed", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		const { expiresAfter } = sentRequest(first);
		vi.setSystemTime(expiresAfter + 4000);
		venue.nextExchangeRequests("lost");
		const withinMargin = reportRequestOutcome(await sender.retry(keyOf(first)));
		vi.setSystemTime(expiresAfter + 6000);
		venue.nextExchangeRequests("lost");
		const pastMargin = reportRequestOutcome(await sender.retry(keyOf(first)));
		expect(reportSubmit(first)).toMatchObject({ status: "unsettled", canDismiss: false });
		expect(withinMargin).toMatchObject({ status: "unsettled", canDismiss: false });
		expect(pastMargin).toMatchObject({ status: "unsettled", canDismiss: true });
	});

	it("settles a request its post-expiry resend reaches instead of dismissing it", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(sentRequest(first).expiresAfter + 6000);
		const inspection = await sender.inspect(keyOf(first), signerFor(venue));
		expect(inspection).toMatchObject({ kind: "expired" });
		expect(await sender.submit(signerFor(venue), marketBuy())).toMatchObject({ kind: "sent" });
		expect(venue.state.placedLegs).toBe(1);
	});

	it("keeps a request pending when its dismissal cannot be recorded", async () => {
		const { store, sender } = openTab(venue, failingWrites(storage, "hypeterminal:dismissed-request:"), locks);
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(sentRequest(first).expiresAfter + 6000);
		venue.nextExchangeRequests("lost");
		const lookup: Lookup = { kind: "order", statuses: null };
		expect(await sender.dismiss(keyOf(first), lookup, signerFor(venue))).toEqual({
			kind: "refused",
			reason: "storage",
		});
		expect(await pendingNonce(store)).toBe(sentRequest(first).nonce);
	});

	it("keeps a request pending when its Cancel gets no reply, so the late original executes once", async () => {
		const { sender } = openTab(venue, storage, locks);
		venue.nextExchangeRequests("inTransit", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		venue.nextExchangeRequests("lost");
		const canceled = await sender.cancel(signerFor(venue), keyOf(first));
		await sender.submit(signerFor(venue), marketBuy());
		venue.deliverInTransit();
		expect(venue.state.placedLegs).toBe(1);
		expect(canceled).toMatchObject({ kind: "pending" });
	});
});

describe("order sender listing a request that blocks the market", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it("lists a request that blocks the market after the device clock was set back", async () => {
		const tabA = openTab(venue, storage, locks);
		vi.setSystemTime(Date.now() + 60 * 60_000);
		venue.state.clockSkewMs = -60 * 60_000;
		venue.nextExchangeRequests("noReply", "lost", "lost", "lost");
		const first = await tabA.sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() - 60 * 60_000 + 60_000);
		venue.state.clockSkewMs = 0;
		const tabB = openTab(venue, storage, locks);
		await tabB.store.refresh();
		await tabB.clock.now();
		const listedBeforePress = tabB.sender.list(TEST_USER).map(getRequestKey);
		venue.state.rejectWith = REVOKED;
		const press = await tabB.sender.submit(signerFor(venue), marketBuy());
		expect(tabB.sender.list(TEST_USER).map(getRequestKey)).toEqual([keyOf(first)]);
		expect(listedBeforePress).toEqual([keyOf(first)]);
		expect(press).toMatchObject({ kind: "blocked", earlier: { kind: "pending" } });
	});

	it("lists an old unconfirmed request when the device clock runs an hour behind the exchange", async () => {
		venue.state.clockSkewMs = 60 * 60_000;
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + 60_000);
		const tabB = openTab(venue, storage, locks);
		await tabB.store.refresh();
		await tabB.clock.now();
		expect(tabB.sender.list(TEST_USER).map(getRequestKey)).toEqual([keyOf(first)]);
	});

	it("drops another tab's in-flight request from this tab's list once that tab settles it", async () => {
		const bus = createMemoryBus();
		const tabA = openTab(venue, storage, locks, { bus: bus.join() });
		const tabB = openTab(venue, storage, locks, { bus: bus.join() });
		const unsubscribe = tabB.sender.subscribe(() => {});
		await tabB.store.refresh();
		const [replyHeld, releaseReply] = gate();
		const [arrived, markArrived] = gate();
		holdFirstReply(venue, markArrived, replyHeld);
		const pressA = tabA.sender.submit(signerFor(venue), marketBuy());
		await arrived;
		const sentBefore = venue.exchangeRequests.length;
		const pressB = await tabB.sender.submit(signerFor(venue), marketBuy());
		expect(pressB).toMatchObject({ kind: "blocked", earlier: { kind: "live" } });
		expect(venue.exchangeRequests).toHaveLength(sentBefore);
		expect(tabB.sender.list(TEST_USER)).toHaveLength(1);
		releaseReply();
		expect(await pressA).toMatchObject({ kind: "sent", settlement: { kind: "answered" } });
		await vi.waitFor(() => expect(tabB.sender.list(TEST_USER)).toEqual([]));
		expect(venue.state.placedLegs).toBe(1);
		unsubscribe();
	});

	it("lists another tab's request at once when it blocks a press here", async () => {
		const tabA = openTab(venue, storage, locks);
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await tabA.sender.submit(signerFor(venue), marketBuy());
		const tabB = openTab(venue, storage, locks);
		await tabB.store.refresh();
		await tabB.clock.now();
		expect(tabB.sender.list(TEST_USER)).toEqual([]);
		venue.nextExchangeRequests("lost");
		expect(await tabB.sender.submit(signerFor(venue), marketBuy())).toMatchObject({ kind: "blocked" });
		expect(tabB.sender.list(TEST_USER).map(getRequestKey)).toEqual([keyOf(first)]);
	});

	it("lists another tab's request when it blocks a press here, though its change notice never came", async () => {
		const tabB = openTab(venue, storage, locks);
		await tabB.store.refresh();
		await tabB.clock.now();
		venue.nextExchangeRequests("lost", "lost", "lost", "lost", "lost");
		const first = await openTab(venue, storage, locks).sender.submit(signerFor(venue), marketBuy());
		expect(tabB.sender.list(TEST_USER)).toEqual([]);
		expect(await tabB.sender.submit(signerFor(venue), marketBuy())).toMatchObject({ kind: "blocked" });
		expect(tabB.sender.list(TEST_USER).map(getRequestKey)).toEqual([keyOf(first)]);
	});
});

describe("order sender reporting the earlier request a press settled", () => {
	let venue: FakeExchange;
	let storage: MemoryKeyValue;
	let locks: LockManagerLike;

	beforeEach(() => {
		vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-14T12:00:00Z") });
		venue = createFakeExchange();
		storage = createMemoryKeyValue();
		locks = createMemoryLocks();
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	async function unconfirmedPastExpiry(sender: ReturnType<typeof createOrderSender>) {
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await sender.submit(signerFor(venue), marketBuy());
		vi.setSystemTime(Date.now() + PAST_EXPIRY_MS);
		return first;
	}

	it("returns the earlier request's expiry with the new send it made room for", async () => {
		const { sender } = openTab(venue, storage, locks);
		const first = await unconfirmedPastExpiry(sender);
		const press = await sender.submit(signerFor(venue), marketBuy());
		expect(press).toMatchObject({
			kind: "sent",
			settlement: { kind: "answered" },
			earlier: { kind: "expired", request: { nonce: sentRequest(first).nonce } },
		});
		expect(venue.state.placedLegs).toBe(1);
	});

	it("returns the earlier request's expiry when the new ticket then fails to sign", async () => {
		const { sender } = openTab(venue, storage, locks);
		const first = await unconfirmedPastExpiry(sender);
		const rejecting: Signer = {
			user: TEST_USER,
			config: {
				transport: venue.transport,
				wallet: {
					...privateKeyToAccount(TEST_AGENT_KEY),
					signTypedData: async () => {
						throw new Error("User rejected the request.");
					},
				},
			},
		};
		expect(await sender.submit(rejecting, marketBuy())).toMatchObject({
			kind: "failed",
			earlier: { kind: "expired", request: { nonce: sentRequest(first).nonce } },
		});
	});

	it("keeps a request pending here until another tab settles it", async () => {
		const bus = createMemoryBus();
		const tabA = openTab(venue, storage, locks, { bus: bus.join() });
		const tabB = openTab(venue, storage, locks, { bus: bus.join() });
		const unsubscribe = tabA.sender.subscribe(() => {});
		venue.nextExchangeRequests("lost", "lost", "lost", "lost");
		const first = await tabA.sender.submit(signerFor(venue), marketBuy());
		expect(tabA.sender.isPending(keyOf(first))).toBe(true);
		expect(await tabB.sender.cancel(signerFor(venue), keyOf(first))).toMatchObject({ kind: "canceled" });
		await vi.waitFor(() => expect(tabA.sender.isPending(keyOf(first))).toBe(false));
		unsubscribe();
	});

	it("stops calling the earlier request pending as soon as a press settles it, while the new order is still sending", async () => {
		const { sender } = openTab(venue, storage, locks);
		const first = await unconfirmedPastExpiry(sender);
		const [replyHeld, releaseReply] = gate();
		const [arrived, markArrived] = gate();
		venue.state.onReply = async (reply) => {
			if ((reply as { status?: string }).status !== "ok") return;
			venue.state.onReply = null;
			markArrived();
			await replyHeld;
		};
		const press = sender.submit(signerFor(venue), marketBuy());
		await arrived;
		expect(sender.isPending(keyOf(first))).toBe(false);
		releaseReply();
		await press;
		expect(sender.isPending(keyOf(first))).toBe(false);
	});
});

function holdFirstReply(venue: FakeExchange, onArrive: () => void, until: Promise<void>) {
	venue.state.onReply = async () => {
		venue.state.onReply = null;
		onArrive();
		await until;
	};
}

function answerOnlyFirstLeg(venue: FakeExchange) {
	venue.state.onReply = (reply) => {
		(reply as { response?: { data?: { statuses?: unknown[] } } }).response?.data?.statuses?.splice(1);
	};
}

function lookupOf(inspection: Awaited<ReturnType<ReturnType<typeof createOrderSender>["inspect"]>>): Lookup {
	return inspection.kind === "inspected" ? inspection.lookup : { kind: "order", statuses: null };
}

function storedSlotEntry(
	storage: MemoryKeyValue,
): [string, Record<string, unknown> & { request: Record<string, unknown> }] {
	const entry = [...storage.items].find(([key]) => key.endsWith(`:${SLOT}`));
	if (!entry) throw new Error("no stored record for the slot");
	return entry as [string, Record<string, unknown> & { request: Record<string, unknown> }];
}

function rewriteStoredRequest(
	storage: MemoryKeyValue,
	rewrite: (request: Record<string, unknown>) => Record<string, unknown>,
) {
	const [key, record] = storedSlotEntry(storage);
	storage.items.set(key, { ...record, request: rewrite(record.request) });
}
