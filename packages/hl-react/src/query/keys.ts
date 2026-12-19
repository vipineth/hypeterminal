const HEX_REGEX = /^0x[0-9a-f]+$/i;

function stableValue(value: unknown, lowercaseHex: boolean): unknown {
	if (lowercaseHex && typeof value === "string" && HEX_REGEX.test(value)) {
		return value.toLowerCase();
	}
	if (Array.isArray(value)) {
		return value.map((item) => stableValue(item, lowercaseHex));
	}
	if (value && typeof value === "object") {
		const entries = Object.entries(value as Record<string, unknown>);
		if (entries.length === 1) {
			const [key, item] = entries[0];
			return item === undefined ? {} : { [key]: stableValue(item, lowercaseHex) };
		}
		return Object.fromEntries(
			entries
				.filter(([, v]) => v !== undefined)
				.sort(([a], [b]) => a.localeCompare(b))
				.map(([k, v]) => [k, stableValue(v, lowercaseHex)]),
		);
	}
	return value;
}

export function createKey(scope: string, method: string, params?: unknown) {
	return ["hl", scope, method, params == null ? {} : stableValue(params, false)] as const;
}

export const infoKeys = {
	method: <TParams>(method: string, params?: TParams) => createKey("info", method, params),
};

export const subscriptionKeys = {
	method: <TParams>(method: string, params?: TParams) =>
		["hl", "subscription", method, params == null ? {} : stableValue(params, true)] as const,
};

export const statusKeys = {
	http: () => ["hl", "status", "http"] as const,
};

export function serializeKey(key: readonly unknown[]): string {
	return JSON.stringify(key);
}
