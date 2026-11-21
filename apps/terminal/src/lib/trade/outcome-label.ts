import { t } from "@lingui/core/macro";
import type { OutcomeTime } from "@/domain/market/outcome-coin";
import { formatDateTime } from "@/lib/format";

interface OutcomeSubtitle {
	context: string | null;
	time: OutcomeTime | null;
	settled: boolean;
}

export function formatOutcomeName(title: string, side: string | null): string {
	return side ? `${title} · ${side}` : title;
}

function formatOutcomeTime({ at, role }: OutcomeTime, locale?: string): string {
	const date = formatDateTime(at, {
		locale,
		month: "short",
		day: "numeric",
		hour: "2-digit",
		minute: "2-digit",
		hourCycle: "h23",
		timeZone: "UTC",
		timeZoneName: "short",
	});
	return role === "listingDeadline" ? t`Lists by ${date}` : date;
}

export function formatOutcomeSubtitle({ context, time, settled }: OutcomeSubtitle, locale?: string): string {
	const date = time ? formatOutcomeTime(time, locale) : null;
	return [settled ? t`Settled` : null, context, date].filter(Boolean).join(" · ") || t`Outcome`;
}
