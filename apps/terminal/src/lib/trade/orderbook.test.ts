import { expect, it } from "vitest";
import { getMaxTotal, processLevels } from "./orderbook";

const bids = [
	{ px: "100", sz: "1", n: 1 },
	{ px: "90", sz: "2", n: 1 },
];

it("accumulates each level at its own price and scales depth in quote units", () => {
	const asks = [
		{ px: "110", sz: "1", n: 1 },
		{ px: "120", sz: "2", n: 1 },
	];
	const quoteBids = processLevels(bids, 2, true);
	const quoteAsks = processLevels(asks, 2, true);
	expect(quoteBids[1]).toEqual({ price: 90, size: 180, total: 280 });
	expect(quoteAsks[1]).toEqual({ price: 120, size: 240, total: 350 });
	expect(getMaxTotal(quoteBids, quoteAsks)).toBe(350);
});

it("keeps base quantities and processes only visible levels", () => {
	expect(processLevels(bids)[1]).toEqual({ price: 90, size: 2, total: 3 });
	expect(processLevels(bids, 1, true)).toEqual([{ price: 100, size: 100, total: 100 }]);
	expect(processLevels(bids, 0)).toEqual([]);
	expect(processLevels(undefined)).toEqual([]);
});
