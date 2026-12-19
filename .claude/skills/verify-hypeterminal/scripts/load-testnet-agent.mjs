#!/usr/bin/env node
// usage: node load-testnet-agent.mjs [app-origin]   switches the app tab to testnet and stores the approved agent key, read from apps/terminal/.env.local so the key never passes through an agent's context
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const origin = process.argv[2] ?? "http://localhost:4320";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const env = Object.fromEntries(
	readFileSync(resolve(root, "apps/terminal/.env.local"), "utf8")
		.split("\n")
		.map((line) => line.match(/^([A-Z0-9_]+)=(.*)$/))
		.filter(Boolean)
		.map((m) => [m[1], m[2].trim()]),
);
const principal = env.HL_TESTNET_PRINCIPAL_ADDRESS.toLowerCase();
const agentAddress = env.HL_TESTNET_AGENT_ADDRESS.toLowerCase();

const agents = await (
	await fetch("https://api.hyperliquid-testnet.xyz/info", {
		method: "POST",
		headers: { "content-type": "application/json" },
		body: JSON.stringify({ type: "extraAgents", user: principal }),
	})
).json();
const approved = agents.find((a) => a.address.toLowerCase() === agentAddress);
if (!approved || approved.validUntil < Date.now()) {
	console.error("agent is not approved (or expired) on testnet for the principal; ask the user to re-approve it");
	process.exit(1);
}

const targets = await (await fetch("http://127.0.0.1:9222/json/list")).json();
const page = targets.find((t) => t.type === "page" && t.url.startsWith(origin));
if (!page) {
	console.error(`no tab open on ${origin} in the Chrome at 127.0.0.1:9222`);
	process.exit(1);
}

const agent = { privateKey: env.HL_TESTNET_AGENT_KEY.toLowerCase(), publicKey: agentAddress, source: "local-registration" };
const expression = `(() => {
	const k = "global-settings-v2";
	const s = JSON.parse(localStorage.getItem(k) || '{"state":{},"version":0}');
	s.state = { ...(s.state || {}), network: "testnet" };
	localStorage.setItem(k, JSON.stringify(s));
	localStorage.setItem(${JSON.stringify(`hyperliquid_agent_Testnet_${principal}`)}, ${JSON.stringify(JSON.stringify(agent))});
	location.reload();
	return "ok";
})()`;

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, returnByValue: true } }));
const res = await new Promise((r) =>
	ws.addEventListener("message", (e) => {
		const m = JSON.parse(e.data);
		if (m.id === 1) r(m);
	}),
);
ws.close();
if (res.result?.result?.value !== "ok") {
	console.error("evaluate failed");
	process.exit(1);
}
console.log(`testnet + agent loaded for ${principal.slice(0, 6)}…${principal.slice(-4)} on ${page.url}`);
