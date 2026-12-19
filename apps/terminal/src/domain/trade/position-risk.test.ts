import { describe, expect, it } from "vitest";
import { getPositionRisk, getPriceTrackLayout } from "@/domain/trade/position-risk";

describe("getPositionRisk", () => {
	it("is none at exactly 15% and warn just under it", () => {
		expect(getPositionRisk("100", "85")?.level).toBe("none");
		expect(getPositionRisk("100", "85.01")?.level).toBe("warn");
	});

	it("is warn at exactly 5% and hot under it, for a short with liq above mark", () => {
		expect(getPositionRisk("100", "105")).toEqual({ liqDistancePercent: "5", level: "warn" });
		expect(getPositionRisk("100", "104")?.level).toBe("hot");
	});

	it("has no risk without a liquidation price", () => {
		expect(getPositionRisk("100", null)).toBeNull();
	});
});

describe("getPriceTrackLayout", () => {
	it("places a short in profit as a gain band from liq toward the target", () => {
		expect(getPriceTrackLayout({ liqPx: "120", entryPx: "100", markPx: "90", endPx: "80" })).toEqual({
			entry: 50,
			mark: 75,
			sl: null,
			band: { left: 50, width: 25, tone: "gain" },
		});
	});
});
