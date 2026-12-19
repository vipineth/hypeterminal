// Golden vectors for the desktop's "paste a link" connect flow: the web's own createPhoneLinkUrl
// and readPhoneLink (apps/terminal/src/lib/phone-link/link-payload.ts) over a grid of links the
// web makes, hand-built payloads at every schema edge, and broken encodings.
import { createPhoneLinkUrl, readPhoneLink } from "@/lib/phone-link/link-payload";

// TEST KEYS ONLY. Hardhat's dev accounts #0 and #1: keys the whole internet knows. Never fund them.
const KEYS = [
	"0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80",
	"0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d",
] as const;
const OWNER = "0xAbCdEf0123456789aBcDeF0123456789AbCdEf01";
const ORIGIN = "https://app.example.com";
const NOW = 1_800_000_000_000;
// secp256k1's group order n: n and above are not private keys, n - 1 is the largest that is.
const CURVE_ORDER = "fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141";
const LARGEST_KEY = "fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364140";

type Network = "Mainnet" | "Testnet";

const base64Url = (bytes: Uint8Array | string) => Buffer.from(bytes).toString("base64url");
const raw = (json: string) => `${ORIGIN}/link#${base64Url(json)}`;
const payload = (fields: Record<string, unknown>) =>
	raw(JSON.stringify({ v: 1, address: OWNER, key: KEYS[0], network: "Mainnet", validUntil: NOW + 1, ...fields }));
const made = (fields: { key?: string; network?: Network; validUntil?: number; address?: string } = {}) =>
	createPhoneLinkUrl(ORIGIN, {
		address: (fields.address ?? OWNER) as `0x${string}`,
		agentKey: (fields.key ?? KEYS[0]) as `0x${string}`,
		network: fields.network ?? "Mainnet",
		validUntil: fields.validUntil ?? NOW + 60_000,
	});
const fragmentOf = (url: string) => url.slice(url.indexOf("#") + 1);

function inputs(): [string, string][] {
	const link = made();
	const fragment = fragmentOf(link);
	const standard = Buffer.from(fragment, "base64url").toString("base64");
	return [
		["web link, mainnet", link],
		["web link, testnet", made({ network: "Testnet" })],
		["web link, second key", made({ key: KEYS[1] })],
		["web link, lowercase owner", made({ address: OWNER.toLowerCase() })],
		["web link, expires now", made({ validUntil: NOW })],
		["web link, expired a millisecond ago", made({ validUntil: NOW - 1 })],
		["web link, expires in a millisecond", made({ validUntil: NOW + 1 })],
		["web link, expired testnet", made({ network: "Testnet", validUntil: NOW - 1 })],
		[
			"web link, another origin",
			createPhoneLinkUrl("http://localhost:3000", {
				address: OWNER,
				agentKey: KEYS[0],
				network: "Mainnet",
				validUntil: NOW + 5,
			}),
		],
		["bare fragment with #", `#${fragment}`],
		["bare fragment", fragment],
		["link with spaces around", `  ${link}\n`],
		["fragment with spaces around", `\t${fragment} `],
		["fragment with js-only whitespace around", `﻿${fragment}　`],
		["fragment with a space inside", `${fragment.slice(0, 10)} ${fragment.slice(10)}`],
		["fragment with a newline inside", `${fragment.slice(0, 7)}\n${fragment.slice(7)}`],
		["fragment as standard base64", standard],
		["fragment with padding", `${fragment}${"=".repeat((4 - (fragment.length % 4)) % 4)}`],
		["fragment with too much padding", `${fragment}===`],
		["fragment cut by one char", fragment.slice(0, -1)],
		["fragment cut by two chars", fragment.slice(0, -2)],
		["fragment cut by three chars", fragment.slice(0, -3)],
		["fragment with a bad char", `${fragment.slice(0, 5)}*${fragment.slice(6)}`],
		["fragment with non-ascii", `${fragment}é`],
		["two hashes", `${link}#more`],
		["empty", ""],
		["only a hash", "#"],
		["plain text", "hello"],
		["walletconnect uri", "wc:7f6e504bfad60b485450578e05678ed3e8e8c4751d3c6160be17160d63ec90f9@2?relay-protocol=irn"],
		["url without fragment", `${ORIGIN}/link`],
		["base64 of not json", raw("not json")],
		["base64 of null", raw("null")],
		["base64 of an array", raw("[1]")],
		["base64 of a string", raw('"x"')],
		[
			"uppercase hex address and key",
			payload({ address: OWNER.toUpperCase().replace("0X", "0x"), key: KEYS[1].toUpperCase().replace("0X", "0x") }),
		],
		["0X address prefix", payload({ address: OWNER.replace("0x", "0X") })],
		["0X key prefix", payload({ key: KEYS[0].replace("0x", "0X") })],
		["key without 0x", payload({ key: KEYS[0].slice(2) })],
		["short key", payload({ key: "0x1234" })],
		["long key", payload({ key: `${KEYS[0]}00` })],
		["zero key", payload({ key: `0x${"0".repeat(64)}` })],
		["key equal to the curve order", payload({ key: `0x${CURVE_ORDER}` })],
		["largest key", payload({ key: `0x${LARGEST_KEY}` })],
		["short address", payload({ address: "0x123" })],
		["address with a trailing newline", payload({ address: `${OWNER}\n` })],
		["version 2", payload({ v: 2 })],
		["version as a string", payload({ v: "1" })],
		["missing version", raw(JSON.stringify({ address: OWNER, key: KEYS[0], network: "Mainnet", validUntil: NOW + 1 }))],
		["missing key", raw(JSON.stringify({ v: 1, address: OWNER, network: "Mainnet", validUntil: NOW + 1 }))],
		["missing expiry", raw(JSON.stringify({ v: 1, address: OWNER, key: KEYS[0], network: "Mainnet" }))],
		["lowercase network", payload({ network: "mainnet" })],
		["unknown network", payload({ network: "Devnet" })],
		["expiry as a string", payload({ validUntil: String(NOW + 1) })],
		["expiry zero", payload({ validUntil: 0 })],
		["expiry negative", payload({ validUntil: -1 })],
		["expiry fractional", payload({ validUntil: NOW + 0.5 })],
		["expiry of one", payload({ validUntil: 1 })],
		["expiry at the largest safe integer", payload({ validUntil: Number.MAX_SAFE_INTEGER })],
		["expiry past the largest safe integer", raw(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":9007199254740992}`)],
		["expiry rounding down to safe", raw(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":9007199254740991.4}`)],
		["expiry in exponent form", raw(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":1.9e12}`)],
		["expiry with a zero fraction", raw(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":1900000000000.0}`)],
		["version 1.0", raw(`{"v":1.0,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":1900000000000}`)],
		["version 1e0", raw(`{"v":1e0,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":1900000000000}`)],
		["extra fields", payload({ name: "desktop", extra: [1, { a: null }] })],
		["duplicate keys, last wins", raw(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Testnet","network":"Mainnet","validUntil":1900000000000}`)],
		["duplicate keys, last is bad", raw(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","network":"Devnet","validUntil":1900000000000}`)],
		[
			"latin-1 bytes in an extra field",
			`${ORIGIN}/link#${base64Url(Buffer.concat([Buffer.from(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":1900000000000,"n":"`), Buffer.from([0xe9, 0xff]), Buffer.from('"}')]))}`,
		],
		["json with whitespace", raw(` {\n\t"v" : 1 , "address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":1900000000000}\r\n`)],
		["json with trailing garbage", raw(`{"v":1,"address":"${OWNER}","key":"${KEYS[0]}","network":"Mainnet","validUntil":1900000000000}x`)],
	];
}

export function linkVectors() {
	const cases = inputs().flatMap(([name, input]) =>
		(["Mainnet", "Testnet"] as const).map((network) => ({
			name,
			input,
			nowMs: NOW,
			network,
			...readPhoneLink(input, { nowMs: NOW, network }),
		})),
	);
	return {
		source: "apps/terminal/src/lib/phone-link/link-payload.ts createPhoneLinkUrl, readPhoneLink",
		cases,
	};
}
