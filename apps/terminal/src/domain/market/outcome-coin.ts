import type { OutcomeMetaResponse, SettledOutcomeResponse } from "@nktkas/hyperliquid";
import { type OutcomeEvent, parseOutcomeDescription, parseOutcomeEvent } from "@/domain/market/outcome-description";

export type OutcomeCoin =
	| { kind: "active"; encoding: number; outcome: number; side: number }
	| { kind: "settled"; outcome: number }
	| { kind: "book"; encoding: number; outcome: number; side: number };

export interface OutcomeSpec {
	name: string;
	description: string;
	sideSpecs: readonly { name: string }[];
}

export interface OutcomeQuestionSpec {
	name: string;
	description: string;
}

export interface OutcomeInfo {
	spec: OutcomeSpec;
	question: OutcomeQuestionSpec | null;
	settled: boolean;
}

export interface OutcomeTime {
	at: number;
	role: "event" | "listingDeadline";
}

export interface OutcomeLabelParts {
	outcome: number;
	event: OutcomeEvent;
	questionEvent: OutcomeEvent | null;
	sideName: string | null;
}

const OUTCOME_COIN = /^([+#o])(\d+)$/;
const TEMPLATE_PREFIX = "template:";
const PLACEHOLDER = /\{(\w+)\}/g;
const OUTCOME_TIME = /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})$/;

export function parseOutcomeCoin(coin: string): OutcomeCoin | null {
	const match = OUTCOME_COIN.exec(coin);
	if (!match) return null;
	const [, prefix, digits] = match;
	const n = Number(digits);
	if (prefix === "o") return { kind: "settled", outcome: n };
	const encoded = { encoding: n, outcome: Math.floor(n / 10), side: n % 10 };
	return prefix === "+" ? { kind: "active", ...encoded } : { kind: "book", ...encoded };
}

export function indexOutcomeMeta(meta: OutcomeMetaResponse): Map<number, OutcomeInfo> {
	const questionOf = new Map<number, OutcomeQuestionSpec>();
	for (const { name, description, namedOutcomes, fallbackOutcome } of meta.questions) {
		for (const outcome of [...namedOutcomes, fallbackOutcome]) questionOf.set(outcome, { name, description });
	}
	return new Map(
		meta.outcomes.map((spec) => [
			spec.outcome,
			{ spec, question: questionOf.get(spec.outcome) ?? null, settled: false },
		]),
	);
}

export function toSettledOutcomeInfo(settled: NonNullable<SettledOutcomeResponse>): OutcomeInfo {
	const question = settled.question ? { name: settled.question.name, description: settled.question.description } : null;
	return { spec: settled.spec, question, settled: true };
}

export function parseOutcomeTime(value: string | null): number | null {
	const match = value ? OUTCOME_TIME.exec(value) : null;
	if (!match) return null;
	const [, year, month, day, hour, minute] = match.map(Number);
	return Date.UTC(year, month - 1, day, hour, minute);
}

export function getOutcomeSideName(spec: OutcomeSpec, event: OutcomeEvent, side: number): string | null {
	const raw = spec.sideSpecs[side]?.name;
	if (!raw) return null;
	const name = raw.startsWith(TEMPLATE_PREFIX) ? raw.slice(TEMPLATE_PREFIX.length) : raw;
	const keys = Array.from(name.matchAll(PLACEHOLDER), ([, key]) => key);
	if (keys.length === 0) return name;
	const fields = parseOutcomeDescription(spec.description);
	if (keys.every((key) => fields.has(key))) {
		return name.replace(PLACEHOLDER, (_, key: string) => fields.get(key) ?? "");
	}
	const hasParticipants = event.kind === "contest" || event.kind === "spread" || event.kind === "total";
	return (hasParticipants ? event.participants[side] : undefined) ?? null;
}

export function getOutcomeLabelParts(coin: OutcomeCoin, info: OutcomeInfo): OutcomeLabelParts {
	const questionEvent = info.question ? parseOutcomeEvent(info.question) : null;
	const event = parseOutcomeEvent(info.spec, questionEvent ?? undefined);
	return {
		outcome: coin.outcome,
		event,
		questionEvent,
		sideName: coin.kind === "settled" ? null : getOutcomeSideName(info.spec, event, coin.side),
	};
}
