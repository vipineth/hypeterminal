import { infoKey, infoPersistedKey } from "@hypeterminal/hl-react/hooks/useInfo";
import { dehydrate, hydrate, QueryClient } from "@tanstack/react-query";
import { expect, it, vi } from "vitest";
import { shouldPersistQuery } from "./query-persistence";

it("restores opted-in results while another metadata request is pending", async () => {
	const client = new QueryClient();
	const ready = infoPersistedKey("perpDexs");
	const pending = infoPersistedKey("spotMeta");
	const transient = infoKey("allPerpMetas");
	client.setQueryData(ready, ["dex"]);
	client.setQueryData(transient, ["metadata"]);
	const request = client.fetchQuery({ queryKey: pending, queryFn: async () => ["spot"] });
	const stored = JSON.stringify(dehydrate(client, { shouldDehydrateQuery: shouldPersistQuery }));
	await request;

	const restored = new QueryClient();
	hydrate(restored, JSON.parse(stored));
	expect(restored.getQueryData(ready)).toEqual(["dex"]);
	expect(restored.getQueryState(pending)).toBeUndefined();
	expect(restored.getQueryState(transient)).toBeUndefined();
});

it("shares concurrent persisted reads and fetches again after invalidation", async () => {
	const client = new QueryClient();
	const queryFn = vi.fn(async () => ["spot"]);
	const read = () => client.fetchQuery({ queryKey: infoPersistedKey("spotMeta"), queryFn, staleTime: Infinity });
	await Promise.all([read(), read()]);
	await read();
	expect(queryFn).toHaveBeenCalledTimes(1);
	await client.invalidateQueries({ queryKey: infoPersistedKey("spotMeta") });
	await read();
	expect(queryFn).toHaveBeenCalledTimes(2);
});
