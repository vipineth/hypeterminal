// Order result vectors: the web's own reply readers (toLegState, interpretOrderStatuses, and
// reportSettlement's answered branch for orders and TWAPs) over every status shape the SDK can
// return, plus odd shapes the TS falls through on. Canceled legs only come from order lookups,
// so a few groups reach summarizeLegStates through reportSettlement's consumed branch.
import "@/lib/i18n";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import type { OrderStatusResponse } from "@nktkas/hyperliquid";
import type { PlanLeg } from "@/domain/trade/order-intent";
import { interpretOrderStatuses, type OrderResult, reportSettlement } from "@/lib/trade/extract-order-status";
import { type LegState, lookupToLegState, toLegState } from "@/lib/trade/leg-state";
import type { Settlement } from "@/lib/trade/order-sender";
import type { PendingRequest } from "@/lib/trade/pending-requests";

const terminal = resolve(import.meta.dirname, "../../terminal");

const STATUSES: Record<string, unknown> = {
	restingOid: { resting: { oid: 101 } },
	restingCloid: { resting: { oid: 102, cloid: "0x0123456789abcdef0123456789abcdef" } },
	restingNull: { resting: null },
	filled: { filled: { totalSz: "1.5", avgPx: "97123.5", oid: 103 } },
	filledCloid: { filled: { totalSz: "1", avgPx: "0.5", oid: 104, cloid: "0x0123456789abcdef0123456789abcdef" } },
	filledShort: { filled: { totalSz: "0.4", avgPx: "99", oid: 105 } },
	filledNoAvg: { filled: { totalSz: "1.5", oid: 106 } },
	filledNumericAvg: { filled: { totalSz: "1.5", avgPx: 99, oid: 107 } },
	filledNumericTotal: { filled: { totalSz: 1.5, avgPx: "99" } },
	filledEmpty: { filled: {} },
	filledNull: { filled: null },
	filledEmptyTotal: { filled: { totalSz: "", avgPx: "1" } },
	filledPadded: { filled: { totalSz: " 0.4 ", avgPx: "99" } },
	filledTiny: { filled: { totalSz: "0.99999999", avgPx: "2" } },
	filledJunk: { filled: { totalSz: "abc", avgPx: "2" } },
	errorMinValue: { error: "Order must have minimum value of $10." },
	errorMargin: { error: "Insufficient margin to place order. asset=0" },
	errorEmpty: { error: "" },
	errorEscape: { error: "Bad \\u0041 \\x42 \\u00zz text" },
	errorNumber: { error: 5 },
	errorAndResting: { error: "Post only order would have immediately matched", resting: { oid: 1 } },
	restingAndFilled: { resting: { oid: 1 }, filled: { totalSz: "1", avgPx: "1" } },
	waitingForFill: "waitingForFill",
	waitingForTrigger: "waitingForTrigger",
	success: "success",
	otherString: "resting",
	emptyObject: {},
	nullStatus: null,
	numberStatus: 42,
	booleanStatus: true,
	arrayStatus: [{ resting: { oid: 1 } }],
};

const s = (name: string) => {
	if (!(name in STATUSES)) throw new Error(`unknown status ${name}`);
	return STATUSES[name];
};

const leg = (role: PlanLeg["role"], price = "100"): PlanLeg => ({ role, price });
const scale = (...prices: string[]): PlanLeg[] => prices.map((price) => leg("scaleLeg", price));
const BRACKET = [leg("entry", "97000"), leg("takeProfit", "99000"), leg("stopLoss", "95000")];
const POSITION_TPSL = [leg("takeProfit", "99000"), leg("stopLoss", "95000")];
const SCALE = scale("100", "99.5", "99", "98.5");

interface OrderCase {
	name: string;
	legs: PlanLeg[];
	sizes: string[];
	statuses: string[];
}

function orderCases(): OrderCase[] {
	const cases: OrderCase[] = [];
	const add = (name: string, legs: PlanLeg[], statuses: string[], sizes: string[] = []) =>
		cases.push({ name, legs, sizes, statuses });

	for (const role of ["entry", "takeProfit", "stopLoss", "order", "scaleLeg"] as const) {
		for (const status of Object.keys(STATUSES)) add(`${role} ${status}`, [leg(role, "97123.5")], [status], ["1"]);
	}
	for (const status of ["filled", "filledShort", "filledPadded", "filledTiny", "filledJunk", "filledEmptyTotal"]) {
		for (const size of ["1", "0.4", "2", "", " 1 ", "abc", "0"]) {
			add(`order ${status} of size ${JSON.stringify(size)}`, [leg("order")], [status], [size]);
		}
		add(`order ${status} without sizes`, [leg("order")], [status]);
	}

	add("no statuses", [leg("order")], []);
	add("no statuses, no legs", [], []);
	add("more statuses than legs", [], ["filled", "restingOid"], ["1.5", "1"]);
	add("unnamed short fill", [], ["filledShort"], ["1"]);

	add("bracket filled", BRACKET, ["filled", "waitingForTrigger", "waitingForTrigger"], ["1.5", "1.5", "1.5"]);
	add("bracket resting", BRACKET, ["restingCloid", "waitingForTrigger", "waitingForTrigger"]);
	add("bracket short fill", BRACKET, ["filledShort", "waitingForTrigger", "waitingForTrigger"], ["1", "1", "1"]);
	add("bracket same rejection", BRACKET, ["errorMinValue", "errorMinValue", "errorMinValue"]);
	add("bracket two rejections", BRACKET, ["errorMinValue", "errorMargin", "errorMargin"]);
	add("bracket empty rejections", BRACKET, ["errorEmpty", "errorEmpty", "errorEmpty"]);
	add("bracket entry rejected", BRACKET, ["errorMargin", "waitingForTrigger", "waitingForTrigger"]);
	add("bracket stop rejected", BRACKET, ["filled", "waitingForTrigger", "errorMargin"], ["1.5", "1.5", "1.5"]);
	add("bracket short fill and a rejection", BRACKET, ["filledShort", "errorMargin", "waitingForTrigger"], ["1"]);
	add("bracket escaped rejection", BRACKET, ["filled", "errorEscape", "waitingForTrigger"]);
	add("bracket entry answered only", BRACKET, ["filled"], ["1.5"]);
	add("bracket entry rejected only", BRACKET, ["errorMargin"]);
	add("bracket two answered", BRACKET, ["restingOid", "waitingForTrigger"]);
	add("bracket two answered, one rejected", BRACKET, ["restingOid", "errorMargin"]);
	add("bracket escaped, one missing", BRACKET, ["errorEscape", "waitingForTrigger"]);

	add("position tpsl set", POSITION_TPSL, ["waitingForTrigger", "waitingForTrigger"]);
	add("position tpsl filled at once", POSITION_TPSL, ["filled", "waitingForTrigger"]);
	add("position tpsl one rejected", POSITION_TPSL, ["errorMargin", "waitingForTrigger"]);
	add("position tpsl first answered", POSITION_TPSL, ["waitingForTrigger"]);

	add("scale all resting", SCALE, ["restingOid", "restingOid", "restingCloid", "waitingForFill"]);
	add("scale all filled", SCALE, ["filled", "filled", "filled", "filled"]);
	add("scale mixed", SCALE, ["filled", "restingOid", "filled", "restingOid"]);
	add("scale short fill", SCALE, ["filledShort", "restingOid", "restingOid", "restingOid"], ["1", "1", "1", "1"]);
	add("scale mixed with short fills", SCALE, ["filledShort", "restingOid", "filled", "filledShort"], ["1", "1", "1", "1"]);
	add("scale some rejected", SCALE, ["restingOid", "errorMargin", "restingOid", "errorMinValue"]);
	add("scale one rejected", SCALE, ["restingOid", "restingOid", "restingOid", "errorMargin"]);
	add("scale rejected and short fill", SCALE, ["filledShort", "errorMargin", "restingOid", "restingOid"], ["1", "1"]);
	add("scale rejected without reason", SCALE, ["errorEmpty", "restingOid", "restingOid", "restingOid"]);
	add("scale all same rejection", SCALE, ["errorMargin", "errorMargin", "errorMargin", "errorMargin"]);
	add("scale all different rejections", SCALE, ["errorMargin", "errorMinValue", "errorMargin", "errorEscape"]);
	add("scale all rejected, one empty", SCALE, ["errorMargin", "errorEmpty", "errorMargin", "errorMargin"]);
	add("scale half answered", SCALE, ["restingOid", "filled"]);
	add("scale half answered, one rejected", SCALE, ["restingOid", "errorMargin"]);
	add("scale half answered, both rejected", SCALE, ["errorMargin", "errorMinValue"]);
	add("scale odd shapes", SCALE, ["nullStatus", "arrayStatus", "success", "emptyObject"]);
	return cases;
}

function request(kind: "order" | "twap", legs: PlanLeg[], sizes: string[]): PendingRequest {
	return {
		kind,
		legs,
		body: JSON.stringify({ action: kind === "order" ? { orders: sizes.map((size) => ({ s: size })) } : {} }),
	} as unknown as PendingRequest;
}

function answered(kind: "order" | "twap", response: unknown, legs: PlanLeg[] = [], sizes: string[] = []) {
	return reportSettlement({ kind: "answered", request: request(kind, legs, sizes), response } as Settlement);
}

function state(value: LegState) {
	switch (value.status) {
		case "placed":
			return { status: "placed", outcome: value.outcome, filledSz: value.filledSz ?? null, avgPx: value.avgPx ?? null };
		case "rejected":
			return { status: "rejected", reason: value.reason ?? null };
		case "canceled":
			return { status: "canceled", marketSettled: value.cause === "marketSettled" };
		case "missing":
			return { status: "missing" };
	}
}

function result(value: OrderResult) {
	if (value.ok) return { ok: true, outcome: value.outcome, detail: value.detail ?? null, avgPx: value.avgPx ?? null };
	if (value.status === "unsettled") throw new Error("an answered reply never stays unsettled");
	return { ok: false, status: value.status, error: value.error };
}

function orderVectors() {
	return orderCases().map(({ name, legs, sizes, statuses }) => {
		const raw = statuses.map(s);
		const response = { type: "order", data: { statuses: raw } };
		return {
			name,
			legs,
			sizes,
			response,
			states: raw.map((status) => state(toLegState(status))),
			statusesResult: result(interpretOrderStatuses(raw, legs, sizes)),
			replyResult: result(answered("order", response, legs, sizes)),
		};
	});
}

// Order replies whose shape is off: no data, no statuses, statuses not a list.
function oddReplies() {
	const legs = [leg("order")];
	const replies: Record<string, unknown> = {
		null: null,
		array: [],
		noData: { type: "order" },
		dataNull: { type: "order", data: null },
		statusesMissing: { type: "order", data: {} },
		statusesObject: { type: "order", data: { statuses: { 0: { resting: { oid: 1 } } } } },
		dataArray: { type: "order", data: [{ statuses: [] }] },
	};
	return Object.entries(replies).map(([name, response]) => ({
		name,
		legs,
		sizes: ["1"],
		response,
		result: result(answered("order", response, legs, ["1"])),
	}));
}

function lookupStatus(status: string, isTrigger = false): OrderStatusResponse {
	return {
		status: "order",
		order: { status, statusTimestamp: 0, order: { isTrigger } },
	} as unknown as OrderStatusResponse;
}

// Canceled legs come only from order lookups; reportSettlement's consumed branch hands them to
// summarizeLegStates unchanged when no leg is missing.
function canceledVectors() {
	const cases: [string, PlanLeg[], OrderStatusResponse[]][] = [
		["single settled", [leg("order")], [lookupStatus("outcomeSettledCanceled")]],
		["single canceled", [leg("order")], [lookupStatus("canceled")]],
		["bracket settled", BRACKET, BRACKET.map(() => lookupStatus("outcomeSettledCanceled", true))],
		["bracket settled and canceled", BRACKET, [lookupStatus("outcomeSettledCanceled"), lookupStatus("canceled", true), lookupStatus("outcomeSettledCanceled", true)]],
		["filled then settled", [leg("order")], [lookupStatus("filled")]],
		["bracket filled, children canceled", BRACKET, [lookupStatus("filled"), lookupStatus("canceled", true), lookupStatus("marginCanceled", true)]],
		["scale canceled and placed", SCALE, [lookupStatus("open"), lookupStatus("canceled"), lookupStatus("outcomeSettledCanceled"), lookupStatus("open")]],
		["scale rejected by lookup", SCALE, [lookupStatus("rejected"), lookupStatus("rejected"), lookupStatus("open"), lookupStatus("perpMarginRejected")]],
		["scale all rejected by lookup", SCALE, SCALE.map(() => lookupStatus("rejected"))],
		["triggered and open", POSITION_TPSL, [lookupStatus("triggered", true), lookupStatus("open", true)]],
	];
	return cases.map(([name, legs, statuses]) => ({
		name,
		legs,
		states: statuses.map((status) => state(lookupToLegState(status))),
		result: result(
			reportSettlement({
				kind: "consumed",
				request: request("order", legs, []),
				lookup: { kind: "order", statuses },
			} as Settlement),
		),
	}));
}

function twapVectors() {
	const replies: Record<string, unknown> = {
		running: { type: "twapOrder", data: { status: { running: { twapId: 77 } } } },
		runningNull: { type: "twapOrder", data: { status: { running: null } } },
		error: { type: "twapOrder", data: { status: { error: "Invalid TWAP duration: 1 min(s)" } } },
		errorEmpty: { type: "twapOrder", data: { status: { error: "" } } },
		errorAndRunning: { type: "twapOrder", data: { status: { error: "both", running: { twapId: 1 } } } },
		errorNumberAndRunning: { type: "twapOrder", data: { status: { error: 5, running: { twapId: 1 } } } },
		errorNumber: { type: "twapOrder", data: { status: { error: 5 } } },
		emptyStatus: { type: "twapOrder", data: { status: {} } },
		statusString: { type: "twapOrder", data: { status: "running" } },
		statusArray: { type: "twapOrder", data: { status: [{ running: {} }] } },
		statusNull: { type: "twapOrder", data: { status: null } },
		noStatus: { type: "twapOrder", data: {} },
		noData: { type: "twapOrder" },
		null: null,
		array: [],
	};
	return Object.entries(replies).map(([name, response]) => ({
		name,
		response,
		result: result(answered("twap", response)),
	}));
}

// getOutcomeLabel is module-private and its only exported callers are React hooks that need
// wagmi and hl-react providers, so read its cases from the source instead of running it.
function outcomeLabels() {
	const source = readFileSync(resolve(terminal, "src/components/trade/tradebox/order-toast.tsx"), "utf8");
	const body = /function getOutcomeLabel\(outcome: OrderOutcome\): string \{([\s\S]*?)\n\}/.exec(source)?.[1];
	if (!body) throw new Error("getOutcomeLabel not found in order-toast.tsx");
	const labels = [...body.matchAll(/case "(\w+)":\s*return t`([^`$]*)`;/g)].map(([, outcome, label]) => ({
		outcome,
		label,
	}));
	const outcomes = labels.map((entry) => entry.outcome).sort();
	const expected = ["filled", "partiallyFilled", "resting", "triggerSet", "twapStarted"];
	if (outcomes.join() !== expected.join()) throw new Error(`getOutcomeLabel cases changed: ${outcomes.join()}`);
	return labels;
}

export function orderResultVectors() {
	return {
		source:
			"apps/terminal/src/lib/trade/leg-state.ts toLegState; lib/trade/extract-order-status.ts interpretOrderStatuses, reportSettlement (answered, consumed); components/trade/tradebox/order-toast.tsx getOutcomeLabel (read from source)",
		toLegState: Object.entries(STATUSES).map(([name, status]) => ({ name, status, state: state(toLegState(status)) })),
		orders: orderVectors(),
		oddReplies: oddReplies(),
		canceled: canceledVectors(),
		twap: twapVectors(),
		outcomeLabels: outcomeLabels(),
	};
}
