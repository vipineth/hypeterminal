import type { Market } from "@/domain/market/model";
import { toSafeBig } from "@/lib/trade/numbers";

const DAY_MS = 86_400_000;

interface FillLike {
	time: number;
	dir: string;
	closedPnl: string;
}

export interface FillDay<T> {
	key: string;
	time: number;
	daysAgo: number;
	fills: T[];
	realizedPnl: string;
}

export function isRealizingFill(fill: FillLike, kind: Market["kind"] | undefined): boolean {
	if (kind === "spot") return false;
	return fill.dir.startsWith("Close") || !toSafeBig(fill.closedPnl).eq(0);
}

function startOfLocalDay(time: number): number {
	const date = new Date(time);
	date.setHours(0, 0, 0, 0);
	return date.getTime();
}

export function groupFillsByDay<T extends FillLike>(
	fills: readonly T[],
	isRealizing: (fill: T) => boolean,
	now: number = Date.now(),
): FillDay<T>[] {
	const today = startOfLocalDay(now);
	const days = new Map<number, FillDay<T>>();

	for (const fill of fills) {
		const dayStart = startOfLocalDay(fill.time);
		let day = days.get(dayStart);
		if (!day) {
			day = {
				key: String(dayStart),
				time: dayStart,
				daysAgo: Math.round((today - dayStart) / DAY_MS),
				fills: [],
				realizedPnl: "0",
			};
			days.set(dayStart, day);
		}
		day.fills.push(fill);
		if (isRealizing(fill)) day.realizedPnl = toSafeBig(day.realizedPnl).plus(toSafeBig(fill.closedPnl)).toString();
	}

	return [...days.values()].sort((a, b) => b.time - a.time);
}
