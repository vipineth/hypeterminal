import { describe, expect, it } from "vitest";
import { getMaxSizeForOrderEntry, getSizeFromInput } from "./size";

describe("order size limits", () => {
	const perp = {
		isConnected: true,
		isSpotMarket: false,
		side: "buy",
		price: 20,
		szDecimals: 2,
		spotBalance: { baseAvailable: 0, quoteAvailable: 0, baseName: "ETH", quoteName: "USDC" },
	} as const;

	it("keeps positive limits and treats missing or nonpositive capacity as zero", () => {
		expect(getMaxSizeForOrderEntry({ ...perp, perpMaxSize: 1.25 })).toBe(1.25);
		for (const perpMaxSize of [Number.NaN, -1, 0]) {
			expect(getMaxSizeForOrderEntry({ ...perp, perpMaxSize })).toBe(0);
		}
		expect(getMaxSizeForOrderEntry({ ...perp, isConnected: false, perpMaxSize: 1.25 })).toBe(0);
	});

	it("keeps spot buys within the quote balance just below a lot boundary", () => {
		const spot = { ...perp, isSpotMarket: true, price: 15.127, szDecimals: 3, perpMaxSize: 0 };
		function maxBuy(quoteAvailable: number) {
			return getMaxSizeForOrderEntry({ ...spot, spotBalance: { ...spot.spotBalance, quoteAvailable } });
		}

		expect(maxBuy(151.330508)).toBe(10.004);
		expect(maxBuy(151.33050799999998)).toBe(10.003);
	});

	it("rejects invalid quote sizes and rounds down at the lot boundary", () => {
		const quote = { sizeMode: "quote", price: 20, szDecimals: 2 } as const;
		for (const sizeInput of ["", "invalid", "-1", "0.19"]) {
			expect(getSizeFromInput({ ...quote, sizeInput })).toBe("0");
		}
		expect(getSizeFromInput({ ...quote, sizeInput: "0.20" })).toBe("0.01");
		expect(getSizeFromInput({ ...quote, price: 0, sizeInput: "1" })).toBe("0");
	});
});
