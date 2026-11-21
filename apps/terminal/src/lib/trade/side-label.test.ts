import { i18n } from "@lingui/core";
import { afterEach, describe, expect, it } from "vitest";
import { dynamicActivate } from "@/lib/i18n";
import { getSideLabel } from "@/lib/trade/side-label";

describe("getSideLabel", () => {
	afterEach(() => dynamicActivate("en"));

	it("reads an outcome order as a buy or sell from its coin, with or without its market", () => {
		expect(getSideLabel("A", "#14881", undefined)).toBe("Sell");
		expect(getSideLabel("B", "#14880", undefined)).toBe("Buy");
		expect(getSideLabel("A", "#14881", "outcome")).toBe("Sell");
	});

	it("reads spot as buy or sell and perps as long or short", () => {
		expect(getSideLabel("A", "@107", "spot")).toBe("Sell");
		expect(getSideLabel("A", "BTC", "perp")).toBe("Short");
		expect(getSideLabel("B", "xyz:NVDA", "builderPerp")).toBe("Long");
	});

	it("words the direction in the active language", async () => {
		await dynamicActivate("fr");

		expect(i18n.locale).toBe("fr");
		expect(getSideLabel("A", "#14881", undefined)).toBe("Vendre");
		expect(getSideLabel("B", "BTC", "perp")).toBe("Achat");
	});
});
