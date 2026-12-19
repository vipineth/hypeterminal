import { t } from "@lingui/core/macro";
import type { OutcomeQuestion } from "@/domain/market/model";
import {
	getOutcomeLabelParts,
	type OutcomeCoin,
	type OutcomeInfo,
	type OutcomeLabelParts,
	type OutcomeTime,
	parseOutcomeTime,
} from "@/domain/market/outcome-coin";
import { isTemplateName, type OutcomeEvent } from "@/domain/market/outcome-description";
import { formatDateTime } from "@/lib/format";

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

interface OutcomeSubtitle {
	context: string | null;
	time: OutcomeTime | null;
	settled: boolean;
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

export function labelOutcome({ outcome, event, questionEvent, sideName }: OutcomeLabelParts): OutcomeLabel {
	const own = summarizeEvent(event);
	const question = questionEvent && summarizeEvent(questionEvent);
	const timed = own.time ? own : question;
	const at = parseOutcomeTime(timed?.time ?? null);
	return {
		title: own.name ?? t`Outcome ${outcome}`,
		side: sideName,
		context: question ? joinPresent([question.name, question.context], ", ") : own.context,
		time: at === null ? null : { at, role: timed?.timeRole ?? "event" },
	};
}

export function getOutcomeLabel(coin: OutcomeCoin, info: OutcomeInfo | undefined): OutcomeLabel | null {
	return info ? labelOutcome(getOutcomeLabelParts(coin, info)) : null;
}

export function getOutcomeQuestionTitle({ id, event }: OutcomeQuestion): string {
	return summarizeEvent(event).name ?? t`Question ${id}`;
}

export function formatOutcomeName(title: string, side: string | null): string {
	return side ? `${title} · ${side}` : title;
}

function formatOutcomeDay({ at, role }: OutcomeTime, locale?: string): string {
	const date = formatDateTime(at, { locale, month: "short", day: "numeric", timeZone: "UTC" });
	return role === "listingDeadline" ? t`Lists by ${date}` : date;
}

function formatOutcomeClock({ at }: OutcomeTime, locale?: string): string {
	return formatDateTime(at, {
		locale,
		hour: "2-digit",
		minute: "2-digit",
		hourCycle: "h23",
		timeZone: "UTC",
		timeZoneName: "short",
	});
}

export function formatOutcomeSubtitle({ context, time, settled }: OutcomeSubtitle, locale?: string): string {
	const day = time && formatOutcomeDay(time, locale);
	const clock = time && formatOutcomeClock(time, locale);
	return [settled ? t`Settled` : null, day, context, clock].filter(Boolean).join(" · ") || t`Outcome`;
}
