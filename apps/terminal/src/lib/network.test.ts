import { describe, expect, it } from "vitest";
import { networkStorageKey } from "@/lib/network";

describe("networkStorageKey", () => {
	it("keeps mainnet and testnet caches apart", () => {
		expect(networkStorageKey("hl-rq-cache-v1", "mainnet")).not.toBe(networkStorageKey("hl-rq-cache-v1", "testnet"));
	});
});
