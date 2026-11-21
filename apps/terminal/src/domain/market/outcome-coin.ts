import { t } from "@lingui/core/macro";
import type { OutcomeMetaResponse, SettledOutcomeResponse } from "@nktkas/hyperliquid";
import {
	isTemplateName,
	type OutcomeEvent,
	parseOutcomeDescription,
	parseOutcomeEvent,
} from "@/domain/market/outcome-description";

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

export interface OutcomeLabel {
	title: string;
	side: string | null;
	context: string | null;
	time: OutcomeTime | null;
}

interface EventSummary {
	name: string | null;
	context: string | null;
	time: string | null;
	timeRole?: OutcomeTime["role"];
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

function getRangeName(underlying: string, lower: string | null, upper: string | null): string {
	if (lower && lower === upper) return `${underlying} ${lower}`;
	if (lower && upper) return `${underlying} ${lower}–${upper}`;
	if (lower) return `${underlying} ≥ ${lower}`;
	return `${underlying} < ${upper}`;
}

function getRateMoveName(move: Extract<OutcomeEvent, { kind: "rateMove" }>["move"]): string {
	switch (move) {
		case "increase":
			return t`Rate hike`;
		case "decrease":
			return t`Rate cut`;
		case "noChange":
			return t`No rate change`;
	}
}

function joinPresent(parts: readonly (string | null)[], separator = " "): string | null {
	return parts.filter(Boolean).join(separator) || null;
}

function summarizeEvent(event: OutcomeEvent): EventSummary {
	switch (event.kind) {
		case "price": {
			const { underlying, target, expiry } = event;
			const name = event.condition === "touch" ? t`${underlying} touches ${target}` : `${underlying} ≥ ${target}`;
			return { name, context: null, time: expiry };
		}
		case "priceBucket":
			return { name: event.underlying, context: null, time: event.expiry };
		case "priceRange":
			return { name: getRangeName(event.underlying, event.lower, event.upper), context: null, time: event.expiry };
		case "contest": {
			const [a, b] = event.participants;
			return { name: t`${a} vs ${b}`, context: event.competition, time: event.scheduledStart };
		}
		case "spread": {
			const [a, b] = event.participants;
			return { name: `${a} ${event.spread}`, context: t`${a} vs ${b}`, time: event.scheduledStart };
		}
		case "total": {
			const [a, b] = event.participants;
			const { line } = event;
			return { name: t`Total ${line}`, context: t`${a} vs ${b}`, time: event.scheduledStart };
		}
		case "scalar":
			return {
				name: getRangeName(event.subject, event.low, event.high),
				context: null,
				time: event.scheduledStart,
			};
		case "participant":
			return { name: event.participant, context: null, time: null };
		case "draw":
			return { name: t`Draw`, context: null, time: null };
		case "other":
			return { name: t`Other`, context: null, time: null };
		case "fallback":
			return { name: t`None of these`, context: null, time: null };
		case "tournament":
			return { name: joinPresent([event.competition, event.season]), context: null, time: event.deadline };
		case "ipoMarketCap": {
			const { company, thresholdB } = event;
			return {
				name: t`${company} first-day market cap ≥ ${thresholdB}B`,
				context: null,
				time: event.deadline,
				timeRole: "listingDeadline",
			};
		}
		case "rateDecision":
			return { name: `${event.institution}, ${event.label}`, context: null, time: event.scheduled };
		case "rateMove":
			return { name: getRateMoveName(event.move), context: null, time: null };
		case "executive":
			return { name: `${event.company} ${event.role}`, context: null, time: event.deadline };
		case "award":
			return { name: joinPresent([event.award, event.period]), context: null, time: event.deadline };
		case "unknown":
			return { name: isTemplateName(event.name) ? null : event.name, context: null, time: null };
	}
}

function getSideName(spec: OutcomeSpec, event: OutcomeEvent, side: number): string | null {
	const raw = spec.sideSpecs[side]?.name;
	if (!raw) return null;
	const name = raw.startsWith(TEMPLATE_PREFIX) ? raw.slice(TEMPLATE_PREFIX.length) : raw;
	const fields = parseOutcomeDescription(spec.description);
	const keys = Array.from(name.matchAll(PLACEHOLDER), ([, key]) => key);
	if (keys.every((key) => fields.has(key))) {
		return name.replace(PLACEHOLDER, (_, key: string) => fields.get(key) ?? "");
	}
	const hasParticipants = event.kind === "contest" || event.kind === "spread" || event.kind === "total";
	return (hasParticipants ? event.participants[side] : undefined) ?? null;
}

export function getOutcomeLabel(coin: OutcomeCoin, info: OutcomeInfo | undefined): OutcomeLabel | null {
	if (!info) return null;
	const questionEvent = info.question ? parseOutcomeEvent(info.question) : undefined;
	const event = parseOutcomeEvent(info.spec, questionEvent);
	const own = summarizeEvent(event);
	const question = questionEvent && summarizeEvent(questionEvent);
	const timed = own.time ? own : question;
	const at = parseOutcomeTime(timed?.time ?? null);
	return {
		title: own.name ?? t`Outcome ${coin.outcome}`,
		side: coin.kind === "settled" ? null : getSideName(info.spec, event, coin.side),
		context: question ? joinPresent([question.name, question.context], ", ") : own.context,
		time: at === null ? null : { at, role: timed?.timeRole ?? "event" },
	};
}
