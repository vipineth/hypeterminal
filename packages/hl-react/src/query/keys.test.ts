import { describe, expect, it } from "vitest";
import { infoKeys, serializeKey, subscriptionKeys } from "./keys";

describe("query keys", () => {
	it("shares a subscription key for omitted, empty and undefined-only parameters", () => {
		for (const params of [undefined, {}, { dex: undefined }]) {
			expect(serializeKey(subscriptionKeys.method("allMids", params))).toBe('["hl","subscription","allMids",{}]');
		}
	});

	it("normalizes hexadecimal strings only for subscriptions", () => {
		const params = { user: "0xAbCd" };
		expect(subscriptionKeys.method("userFills", params)[3]).toEqual({ user: "0xabcd" });
		expect(infoKeys.method("userFills", params)[3]).toEqual({ user: "0xAbCd" });
	});

	it("sorts nested fields, preserves array order and snapshots the input", () => {
		const params = { filters: [{ user: "0xABC", dex: "", extra: undefined }, { coin: "BTC" }] };
		const key = subscriptionKeys.method("example", params);
		params.filters.reverse();
		expect(serializeKey(key)).toBe(
			'["hl","subscription","example",{"filters":[{"dex":"","user":"0xabc"},{"coin":"BTC"}]}]',
		);
	});
});
