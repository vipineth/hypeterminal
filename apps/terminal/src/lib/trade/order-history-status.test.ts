import { expect, it } from "vitest";
import { formatOrderHistoryStatus, isCanceledOrderHistoryStatus } from "@/lib/trade/order-history-status";

it("treats a settlement cancel as canceled", () => {
	expect(formatOrderHistoryStatus("outcomeSettledCanceled")).toBe("Canceled: Market settled");
	expect(isCanceledOrderHistoryStatus("outcomeSettledCanceled")).toBe(true);
	expect(isCanceledOrderHistoryStatus("canceled")).toBe(true);
	expect(isCanceledOrderHistoryStatus("filled")).toBe(false);
});
