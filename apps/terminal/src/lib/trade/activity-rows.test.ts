import { describe, expect, it } from "vitest";
import { formatOrderSizeAtPrice } from "@/lib/trade/activity-rows";

describe("formatOrderSizeAtPrice", () => {
	it("shows only the size for market orders, whose limit price is a slippage cap", () => {
		expect(formatOrderSizeAtPrice("0.0068", "1842.7", "Market", undefined)).toBe("0.0068");
		expect(formatOrderSizeAtPrice("0.0068", "1842.7", "Stop Market", undefined)).toBe("0.0068");
		expect(formatOrderSizeAtPrice("0.0068", "1842.7", "Take Profit Market", undefined)).toBe("0.0068");
	});

	it("shows size at the limit price for limit orders", () => {
		expect(formatOrderSizeAtPrice("0.0084", "1440", "Limit", undefined)).toMatch(/^0\.0084 @ 1,?440/);
		expect(formatOrderSizeAtPrice("0.0084", "1440", "Stop Limit", undefined)).toMatch(/ @ /);
	});
});
