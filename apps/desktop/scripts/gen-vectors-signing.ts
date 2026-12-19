// Signing vectors: every request comes from the SDK's own exchange functions (validation, key
// order, nonce, hashing, viem signing, the JSON body), captured by a transport that never sends.
import {
	approveAgent,
	approveBuilderFee,
	batchModify,
	cancel,
	cancelByCloid,
	modify,
	noop,
	order,
	scheduleCancel,
	sendAsset,
	spotSend,
	twapCancel,
	twapOrder,
	updateIsolatedMargin,
	updateLeverage,
	usdClassTransfer,
	usdSend,
	withdraw3,
} from "@nktkas/hyperliquid/api/exchange";
import { createL1ActionHash } from "@nktkas/hyperliquid/signing";
import { hashTypedData, type TypedDataDefinition } from "viem";
import { privateKeyToAccount } from "viem/accounts";
import { createL1AgentWallet } from "../../../packages/hl-react/src/signing/l1-agent-wallet";

// TEST KEYS ONLY. Both are public (the first is 0x0123…ef repeated, the second is Hardhat's dev
// account #0). Never fund them and never sign anything real with them.
const TEST_KEYS = [
	"0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
	"0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80",
] as const;

const NONCE_BASE = 1_765_000_000_000;
const VAULT = "0x5AeDA56215b167893e80B4fE645BA6d5Bab767DE";
const BUILDER = "0xB0b0000000000000000000000000000000000B0B";
const DESTINATION = "0xDdDdDDdDDdDDdddDDdDdddDDdDdDDddDdDDdDDdD";
const CLOIDS = [
	"0x00000000000000000000000000000abc",
	"0xABCDEF0123456789ABCDEF0123456789",
	"0x7a5e1d2c3b4a59687766554433221100",
] as const;
const USDC = "USDC:0x6d1e7cde53ba9467b783cb7c530ce054";
const PURR = "PURR:0xc4bf3f870c0e9465323c0b6ed28096c2";

type Chain = "mainnet" | "testnet";
type Params = Record<string, unknown>;
type Opts = { vaultAddress?: string; expiresAfter?: number };
// biome-ignore lint/suspicious/noExplicitAny: each SDK method has its own params type; the vectors feed raw JSON.
type Method = (config: any, params: any, opts?: Opts) => Promise<unknown>;

const L1_METHODS: Record<string, Method> = {
	order,
	cancel,
	cancelByCloid,
	modify,
	batchModify,
	scheduleCancel: (config, params: Params, opts) =>
		"time" in params ? scheduleCancel(config, params as { time: number }, opts) : scheduleCancel(config, opts),
	updateLeverage,
	updateIsolatedMargin,
	twapOrder,
	twapCancel,
	// The SDK takes the nonce as noop's only param; the capture's nonce manager supplies it.
	noop: (config, _params: Params, opts) => noop(config, { nonce: config.nonceManager() }, opts),
};

const USER_METHODS: Record<string, Method> = {
	approveAgent,
	approveBuilderFee,
	usdSend,
	spotSend,
	withdraw3,
	usdClassTransfer,
	sendAsset,
};

class Captured extends Error {
	constructor(readonly payload: Record<string, unknown>) {
		super("captured, not sent");
	}
}

interface Context {
	key: `0x${string}`;
	chain: Chain;
	nonce: number;
	signatureChainId?: `0x${string}`;
}

async function capture(method: Method, params: Params, ctx: Context, opts?: Opts) {
	const account = privateKeyToAccount(ctx.key);
	const agent = createL1AgentWallet(account);
	let digest: string | undefined;
	const wallet = {
		address: account.address,
		async signTypedData(typed: TypedDataDefinition) {
			digest = hashTypedData(typed);
			const signature = await account.signTypedData(typed);
			// The web's agent wallet precomputes the Exchange domain; it must sign the same bytes.
			if (typed.primaryType === "Agent" && (await agent.signTypedData(typed as never)) !== signature) {
				throw new Error("createL1AgentWallet disagrees with viem");
			}
			return signature;
		},
	};
	const transport = {
		isTestnet: ctx.chain === "testnet",
		request(_endpoint: string, payload: Record<string, unknown>): Promise<never> {
			throw new Captured(payload);
		},
	};
	const config = {
		transport,
		wallet,
		nonceManager: () => ctx.nonce,
		...(ctx.signatureChainId ? { signatureChainId: ctx.signatureChainId } : {}),
	};
	try {
		await method(config, structuredClone(params), opts);
	} catch (error) {
		if (!(error instanceof Captured)) throw error;
		if (!digest) throw new Error("the SDK sent without signing");
		return { payload: error.payload, digest, address: account.address.toLowerCase() };
	}
	throw new Error("the SDK returned without sending");
}

const order1 = (a: number, b: boolean, p: string, s: string, r: boolean, t: unknown, c?: string) => ({
	a,
	b,
	p,
	s,
	r,
	t,
	...(c ? { c } : {}),
});
const gtc = { limit: { tif: "Gtc" } };
const trigger = (isMarket: boolean, triggerPx: string, tpsl: "tp" | "sl") => ({
	trigger: { isMarket, triggerPx, tpsl },
});

// Integers on both sides of every msgpack width boundary, up to Number.MAX_SAFE_INTEGER.
const UINT_EDGES = [0, 127, 128, 255, 256, 65_535, 65_536, 4_294_967_295, 4_294_967_296, 9_007_199_254_740_991];
const INT_EDGES = [
	1_000_000, -1, -32, -33, -128, -129, -32_768, -32_769, -2_147_483_648, -2_147_483_649, 5_000_000_000,
	-9_007_199_254_740_991,
];

const L1_CASES: [string, string, Params][] = [
	["order", "limit gtc", { orders: [order1(0, true, "95000", "0.001", false, gtc)], grouping: "na" }],
	[
		"order",
		"limit ioc, trailing zeros, default grouping",
		{ orders: [order1(1, false, "3500.500", "1.2000", false, { limit: { tif: "Ioc" } })] },
	],
	[
		"order",
		"limit alo reduce-only with uppercase cloid",
		{ orders: [order1(5, true, "0.1234", "100", true, { limit: { tif: "Alo" } }, CLOIDS[1])], grouping: "na" },
	],
	[
		"order",
		"frontend market",
		{ orders: [order1(0, false, "90250", "0.01", false, { limit: { tif: "FrontendMarket" } }, CLOIDS[2])] },
	],
	[
		"order",
		"entry with normal tp/sl",
		{
			orders: [
				order1(0, true, "95000", "0.002", false, gtc, CLOIDS[0]),
				order1(0, false, "105000", "0.002", true, trigger(true, "104000", "tp"), CLOIDS[1]),
				order1(0, false, "85000", "0.002", true, trigger(false, "86000", "sl"), CLOIDS[2]),
			],
			grouping: "normalTpsl",
		},
	],
	[
		"order",
		"position tp/sl",
		{
			orders: [
				order1(3, true, "20", "0", true, trigger(true, "22.5", "tp")),
				order1(3, true, "15", "0", true, trigger(true, "16.00", "sl")),
			],
			grouping: "positionTpsl",
		},
	],
	[
		"order",
		"builder fee",
		{ orders: [order1(0, true, "95000", "0.001", false, gtc)], grouping: "na", builder: { b: BUILDER, f: 10 } },
	],
	["order", "tiny spot size", { orders: [order1(10_107, true, "0.000012345", "0.00000001", false, gtc)] }],
	["order", "outcome asset", { orders: [order1(100_000_123, true, "0.5", "10", false, gtc)] }],
	["order", "builder-dex asset", { orders: [order1(110_003, false, "1.0", "00012", false, gtc)] }],
	["order", "leading zeros and bare fraction", { orders: [order1(2, true, "00100.0", ".5", false, gtc)] }],
	[
		"order",
		"sixteen legs across every integer width",
		{
			orders: Array.from({ length: 16 }, (_, i) =>
				order1(UINT_EDGES[i % UINT_EDGES.length], i % 2 === 0, `${100 + i}.5`, `0.0${i + 1}`, false, gtc),
			),
			grouping: "na",
		},
	],
	["cancel", "one order", { cancels: [{ a: 0, o: 12_345 }] }],
	["cancel", "oids across every integer width", { cancels: UINT_EDGES.map((o, a) => ({ a, o })) }],
	["cancel", "fast", { cancels: [{ a: 7, o: 87_654_321_012 }], f: true }],
	["cancelByCloid", "one order", { cancels: [{ asset: 0, cloid: CLOIDS[1] }] }],
	[
		"cancelByCloid",
		"two orders, fast",
		{
			cancels: [
				{ asset: 0, cloid: CLOIDS[0] },
				{ asset: 110_003, cloid: CLOIDS[2] },
			],
			f: true,
		},
	],
	["modify", "by oid", { oid: 87_654_321_012, order: order1(0, true, "94000", "0.001", false, gtc) }],
	[
		"modify",
		"by cloid to a trigger, always place",
		{
			oid: CLOIDS[1],
			order: order1(0, false, "85000", "0.002", true, trigger(false, "86000.0", "sl"), CLOIDS[1]),
			a: true,
		},
	],
	[
		"batchModify",
		"oid and cloid",
		{
			modifies: [
				{ oid: 1, order: order1(0, true, "94000", "0.001", false, gtc) },
				{ oid: CLOIDS[2], order: order1(1, false, "3600", "0.5", false, { limit: { tif: "Alo" } }, CLOIDS[2]) },
			],
		},
	],
	["batchModify", "always place", { modifies: [{ oid: 42, order: order1(4, true, "1.5", "3", false, gtc) }], a: true }],
	["scheduleCancel", "at a time", { time: NONCE_BASE + 60_000 }],
	["scheduleCancel", "clear", {}],
	["updateLeverage", "cross", { asset: 0, isCross: true, leverage: 40 }],
	["updateLeverage", "isolated 1x", { asset: 3, isCross: false, leverage: 1 }],
	["updateLeverage", "isolated 200x on a builder dex", { asset: 110_003, isCross: false, leverage: 200 }],
	...INT_EDGES.map((ntli, i): [string, string, Params] => [
		"updateIsolatedMargin",
		`ntli ${ntli}`,
		{ asset: i, isBuy: i % 2 === 0, ntli },
	]),
	["twapOrder", "plain", { twap: { a: 0, b: true, s: "1.5", r: false, m: 30, t: false } }],
	["twapOrder", "shortest, randomized, reduce-only", { twap: { a: 1, b: false, s: "0.100", r: true, m: 5, t: true } }],
	["twapOrder", "longest", { twap: { a: 10_107, b: true, s: "1000", r: false, m: 1440, t: false } }],
	[
		"twapOrder",
		"trigger without stop",
		{ twap: { a: 0, b: true, s: "1", r: false, m: 60, t: false }, details: { t: { p: "100000.0", a: true }, s: null } },
	],
	[
		"twapOrder",
		"stop without trigger",
		{ twap: { a: 0, b: false, s: "1", r: false, m: 60, t: true }, details: { t: null, s: "90.50" } },
	],
	["twapCancel", "small id", { a: 0, t: 12_345 }],
	["twapCancel", "id past u32", { a: 5, t: 4_294_967_296 }],
	["noop", "nonce only", {}],
];

const USER_CASES: [string, string, Params][] = [
	["approveAgent", "named", { agentAddress: DESTINATION, agentName: "desktop" }],
	["approveAgent", "named with expiry", { agentAddress: DESTINATION, agentName: `desktop valid_until ${NONCE_BASE}` }],
	["approveAgent", "unnamed", { agentAddress: DESTINATION }],
	["approveBuilderFee", "0.1%", { maxFeeRate: "0.1%", builder: BUILDER }],
	["approveBuilderFee", "0.001%", { maxFeeRate: "0.001%", builder: BUILDER }],
	["usdSend", "whole", { destination: DESTINATION, amount: "1" }],
	["usdSend", "trailing zeros", { destination: DESTINATION, amount: "1.500000" }],
	["usdSend", "one micro", { destination: DESTINATION, amount: "0.000001" }],
	["spotSend", "usdc", { destination: DESTINATION, token: USDC, amount: "2.5" }],
	["spotSend", "purr, trailing zeros", { destination: DESTINATION, token: PURR, amount: "1000.000" }],
	["withdraw3", "whole", { destination: DESTINATION, amount: "10" }],
	["withdraw3", "trailing zero", { destination: DESTINATION, amount: "2.10" }],
	["usdClassTransfer", "to perp", { amount: "100", toPerp: true }],
	["usdClassTransfer", "to spot", { amount: "0.50", toPerp: false }],
	[
		"sendAsset",
		"perp to spot",
		{ destination: DESTINATION, sourceDex: "", destinationDex: "spot", token: USDC, amount: "1" },
	],
	[
		"sendAsset",
		"from a sub-account",
		{
			destination: DESTINATION,
			sourceDex: "xyz",
			destinationDex: "",
			token: USDC,
			amount: "0.25",
			fromSubAccount: VAULT,
		},
	],
];

const L1_CONTEXTS: { chain: Chain; vault: boolean; expires: boolean }[] = (["mainnet", "testnet"] as const).flatMap(
	(chain) => [false, true].flatMap((vault) => [false, true].map((expires) => ({ chain, vault, expires }))),
);
const USER_CONTEXTS = (["mainnet", "testnet"] as const).flatMap((chain) =>
	(["0x1", "0x66eee", "0xa4b1"] as const).map((signatureChainId) => ({ chain, signatureChainId })),
);

function signatureOf(payload: Record<string, unknown>) {
	return payload.signature as { r: string; s: string; v: number };
}

async function l1Vectors() {
	const vectors = [];
	for (const [type, name, params] of L1_CASES) {
		for (const { chain, vault, expires } of L1_CONTEXTS) {
			const index = vectors.length;
			const nonce = NONCE_BASE + index;
			const opts: Opts = {
				...(vault ? { vaultAddress: VAULT } : {}),
				...(expires ? { expiresAfter: nonce + 30_000 } : {}),
			};
			const key = TEST_KEYS[index % TEST_KEYS.length];
			const { payload, digest, address } = await capture(L1_METHODS[type], params, { key, chain, nonce }, opts);
			vectors.push({
				name: `${type} ${name} (${chain}${vault ? ", vault" : ""}${expires ? ", expiresAfter" : ""})`,
				type,
				params,
				key,
				address,
				chain,
				nonce,
				vaultAddress: opts.vaultAddress ?? null,
				expiresAfter: opts.expiresAfter ?? null,
				actionHash: createL1ActionHash({
					action: payload.action as never,
					nonce,
					vaultAddress: payload.vaultAddress as `0x${string}` | undefined,
					expiresAfter: payload.expiresAfter as number | undefined,
				}),
				digest,
				signature: signatureOf(payload),
				body: JSON.stringify(payload),
			});
		}
	}
	return vectors;
}

async function userSignedVectors() {
	const vectors = [];
	for (const [type, name, params] of USER_CASES) {
		for (const { chain, signatureChainId } of USER_CONTEXTS) {
			const index = vectors.length;
			const nonce = NONCE_BASE + index;
			const key = TEST_KEYS[index % TEST_KEYS.length];
			const ctx = { key, chain, nonce, signatureChainId };
			const { payload, digest, address } = await capture(USER_METHODS[type], params, ctx);
			vectors.push({
				name: `${type} ${name} (${chain}, ${signatureChainId})`,
				type,
				params,
				key,
				address,
				chain,
				signatureChainId,
				nonce,
				digest,
				signature: signatureOf(payload),
				body: JSON.stringify(payload),
			});
		}
	}
	return vectors;
}

export async function signingVectors() {
	return {
		source: "@nktkas/hyperliquid api/exchange methods and createL1ActionHash, signed by viem with public test keys",
		l1: await l1Vectors(),
		userSigned: await userSignedVectors(),
	};
}
