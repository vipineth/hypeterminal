import { describe, expect, it } from "vitest";
import { RingBuffer } from "../internal/circular-buffer/ring-buffer";
import { getAccumulateConfig } from "./subscription";

type Entry = { order: { oid: number }; status: string; statusTimestamp: number };

function entry(oid: number, status: string, statusTimestamp: number): Entry {
	return { order: { oid }, status, statusTimestamp };
}

function accumulate(batches: Entry[][]): Entry[] {
	const config = getAccumulateConfig("userHistoricalOrders");
	if (!config) throw new Error("userHistoricalOrders is not accumulated");
	const buffer = new RingBuffer<unknown>(config.buffer);
	for (const batch of batches) buffer.add(batch);
	return buffer.getItems() as Entry[];
}

describe("userHistoricalOrders accumulation", () => {
	it("shows the terminal status when the snapshot lists open before canceled", () => {
		const rows = accumulate([[entry(1, "open", 100), entry(1, "canceled", 200)]]);
		expect(rows.map((row) => row.status)).toEqual(["canceled"]);
	});

	it("shows filled when open and filled share a timestamp, in either order", () => {
		expect(accumulate([[entry(1, "open", 100), entry(1, "filled", 100)]])[0].status).toBe("filled");
		expect(accumulate([[entry(1, "filled", 100), entry(1, "open", 100)]])[0].status).toBe("filled");
	});

	it("applies a later incremental update to an order already in the list", () => {
		const rows = accumulate([[entry(1, "open", 100)], [entry(1, "canceled", 200)]]);
		expect(rows.map((row) => row.status)).toEqual(["canceled"]);
	});

	it("keeps the newer status when an older entry arrives late", () => {
		const rows = accumulate([[entry(1, "canceled", 200)], [entry(1, "open", 100)]]);
		expect(rows.map((row) => row.status)).toEqual(["canceled"]);
	});
});
