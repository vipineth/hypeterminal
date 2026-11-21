import { readFileSync } from "node:fs";
import type { OutcomeMetaResponse } from "@nktkas/hyperliquid";
import { describe, expect, it } from "vitest";
import {
	indexOutcomeMeta,
	type OutcomeCoin,
	type OutcomeInfo,
	type OutcomeQuestionSpec,
	parseOutcomeCoin,
	toSettledOutcomeInfo,
} from "@/domain/market/outcome-coin";
import { isTemplateName, parseOutcomeDescription } from "@/domain/market/outcome-description";
import { formatOutcomeName, formatOutcomeSubtitle, getOutcomeLabel } from "@/lib/trade/outcome-label";

type Snapshot = OutcomeMetaResponse;
type SnapshotOutcome = Snapshot["outcomes"][number];

const SNAPSHOTS: Record<string, Snapshot> = {
	mainnet: JSON.parse(readFileSync(new URL("./__fixtures__/outcome-meta-mainnet.json", import.meta.url), "utf8")),
	testnet: JSON.parse(readFileSync(new URL("./__fixtures__/outcome-meta-testnet.json", import.meta.url), "utf8")),
};
const UNSHOWN_FIELDS = new Set(["seconds", "priceDescription", "officialSource", "stage"]);
const UNSHOWN_ONLY_PAIRS: Record<string, Record<string, string>> = {
	mainnet: {},
	testnet: {
		"12334/12335": "Kalshi and Polymarket mirrors of one question, differing only in officialSource and stage",
		"15630/15633": "the same tug-of-war entrant under two resolution sources",
		"15631/15628": "the fallbacks of those two tug-of-war questions",
		"19705/19704": "two BTC ≥ 1 test probes differing only in priceDescription",
	},
};

function info(
	description: string,
	sideNames: string[],
	question: OutcomeQuestionSpec | null = null,
	name = "template:test",
): OutcomeInfo {
	return {
		spec: { name, description, sideSpecs: sideNames.map((sideName) => ({ name: sideName })) },
		question,
		settled: false,
	};
}

function active(outcome: number, side: number): OutcomeCoin {
	return { kind: "active", encoding: outcome * 10 + side, outcome, side };
}

function render(coin: OutcomeCoin, outcomeInfo: OutcomeInfo) {
	const label = getOutcomeLabel(coin, outcomeInfo);
	if (!label) throw new Error(`no label for outcome ${coin.outcome}`);
	return {
		name: formatOutcomeName(label.title, label.side),
		subtitle: formatOutcomeSubtitle({ ...label, settled: outcomeInfo.settled }, "en-US"),
	};
}

function hasUsableText(spec: SnapshotOutcome, question: OutcomeQuestionSpec | null): boolean {
	return parseOutcomeDescription(spec.description).size > 0 || !isTemplateName(spec.name) || question !== null;
}

function getShownFields(description: string) {
	return [...parseOutcomeDescription(description)].filter(([key]) => !UNSHOWN_FIELDS.has(key));
}

function getShownIdentity(spec: SnapshotOutcome, question: OutcomeQuestionSpec | null): string {
	const sides = spec.sideSpecs.map((side) => side.name);
	const asked = question && [question.name, getShownFields(question.description)];
	return JSON.stringify([spec.name.replace(/\d+$/, ""), getShownFields(spec.description), sides, asked]);
}

describe("parseOutcomeCoin", () => {
	it.each([
		["+14880", { kind: "active", encoding: 14880, outcome: 1488, side: 0 }],
		["+14881", { kind: "active", encoding: 14881, outcome: 1488, side: 1 }],
		["o1488", { kind: "settled", outcome: 1488 }],
		["#419890", { kind: "book", encoding: 419890, outcome: 41989, side: 0 }],
	])("reads %s", (coin, expected) => {
		expect(parseOutcomeCoin(coin)).toEqual(expected);
	});

	it.each(["USDC", "@107", "+abc", "HYPE", "+", "o", "+1.5"])("ignores %s", (coin) => {
		expect(parseOutcomeCoin(coin)).toBeNull();
	});
});

describe("getOutcomeLabel", () => {
	const nfl = {
		name: "template:sportsTournamentWinner",
		description: "competition:NFL|season:2027|resolutionDeadline:20270221-1200",
	};
	const match = {
		name: "template:sportsContestResult",
		description:
			"competition:English Premier League|participantA:Liverpool|participantB:Arsenal|scheduledStart:20261122-1500",
	};
	const fomc = {
		name: "template:policyRateDecision",
		description:
			"decisionLabel:December 2026|institution:Federal Open Market Committee|scheduledDecision:20261209-1900",
	};
	const bucket = {
		name: "Recurring",
		description: "class:priceBucket|underlying:BTC|expiry:20261122-0600|priceThresholds:54649,56880",
	};
	const pittVt = "participantA:Pittsburgh Panthers|participantB:Virginia Tech Hokies|scheduledStart:20261002-2300";

	it("names a participant by participant and side, with its question as context", () => {
		const bills = info("participant:Buffalo Bills", ["Yes", "No"], nfl, "template:sportsTournamentParticipant");
		expect(getOutcomeLabel(active(1488, 0), bills)).toEqual({
			title: "Buffalo Bills",
			side: "Yes",
			context: "NFL 2027",
			time: { at: Date.UTC(2027, 1, 21, 12, 0), role: "event" },
		});
		expect(getOutcomeLabel(active(1488, 1), bills)?.side).toBe("No");
		const liverpool = info("participant:Liverpool", ["Yes", "No"], match, "template:sportsContestParticipant2");
		expect(getOutcomeLabel(active(37312, 0), liverpool)).toMatchObject({
			title: "Liverpool",
			context: "Liverpool vs Arsenal, English Premier League",
		});
	});

	it("names a head-to-head after both teams and falls back to the team when its short name is missing", () => {
		const description = "competition:MLB|participantA:Arsenal|participantB:Chelsea|shortNameA:ARS";
		const game = info(
			description,
			["template:{shortNameA}", "template:{shortNameB}"],
			null,
			"template:sportsContestWinner2",
		);
		expect(getOutcomeLabel(active(12562, 0), game)).toMatchObject({
			title: "Arsenal vs Chelsea",
			side: "ARS",
			context: "MLB",
		});
		expect(getOutcomeLabel(active(12562, 1), game)?.side).toBe("Chelsea");
	});

	it("dates price outcomes so the same strike at two expiries reads apart", () => {
		const weekly = (time: string) =>
			info(
				`perp:BTC|seconds:90|threshold:68000|time:${time}`,
				["template:Yes", "template:No"],
				null,
				"template:binaryPrice",
			);
		const nov23 = getOutcomeLabel(active(37389, 0), weekly("20261123-0800"));
		const nov27 = getOutcomeLabel(active(41462, 0), weekly("20261127-0800"));
		expect(nov23).toMatchObject({
			title: "BTC ≥ 68000",
			side: "Yes",
			time: { at: Date.UTC(2026, 10, 23, 8, 0), role: "event" },
		});
		expect(nov27).toMatchObject({
			title: "BTC ≥ 68000",
			side: "Yes",
			time: { at: Date.UTC(2026, 10, 27, 8, 0), role: "event" },
		});
	});

	it.each([
		["template:priceTouch", "perp:xyz:CL|seconds:3|target:105|time:20261201-0000", null, "xyz:CL touches 105"],
		[
			"template:companyIpoFirstDayMarketCap",
			"company:Anthropic|listingDeadline:20270501-0359|marketCapThresholdB:1500",
			null,
			"Anthropic first-day market cap ≥ 1500B",
		],
		["Recurring Named Outcome", "index:1", bucket, "BTC 54649–56880"],
		["Recurring Named Outcome", "index:0", bucket, "BTC < 54649"],
		["template:scalarPrice3", "high:5.5|low:5.25|perp:frce:US10Y|time:20261015-1600", null, "frce:US10Y 5.25–5.5"],
		["template:policyRateIncrease", "", fomc, "Rate hike"],
		["template:sportsContestDraw2", "", match, "Draw"],
		["template fallback", "other", match, "None of these"],
		["template:awardOther", "", null, "Other"],
		[
			"Below 4.3%",
			"This outcome resolves to Yes if CPI is below 4.3%.",
			{ name: "May CPI year-over-year", description: "" },
			"Below 4.3%",
		],
	])("titles %s as the outcome it describes", (name, description, question, title) => {
		expect(getOutcomeLabel(active(1, 0), info(description, ["Yes", "No"], question, name))?.title).toBe(title);
	});

	it("takes context and time from the question when the outcome itself has none", () => {
		const hike = info("", ["Yes", "No"], fomc, "template:policyRateIncrease");
		expect(getOutcomeLabel(active(19990, 0), hike)).toEqual({
			title: "Rate hike",
			side: "Yes",
			context: "Federal Open Market Committee, December 2026",
			time: { at: Date.UTC(2026, 11, 9, 19, 0), role: "event" },
		});
		const cpi = info("", ["Yes", "No"], { name: "May CPI year-over-year", description: "" }, "Below 4.3%");
		expect(getOutcomeLabel(active(10218, 0), cpi)?.context).toBe("May CPI year-over-year");
	});

	it("keeps sports lines in the label, settled or not", () => {
		const spread = info(`${pittVt}|spread:+2.5`, ["template:Yes", "template:No"], null, "template:sportsSpread");
		const total = info(`${pittVt}|line:54.5`, ["template:Over", "template:Under"], null, "template:sportsTotal");
		const settle = (outcomeInfo: OutcomeInfo) => ({ ...outcomeInfo, settled: true });
		expect(render(active(22499, 0), spread).name).toBe("Pittsburgh Panthers +2.5 · Yes");
		expect(render({ kind: "settled", outcome: 22499 }, settle(spread))).toEqual({
			name: "Pittsburgh Panthers +2.5",
			subtitle: "Settled · Oct 2 · Pittsburgh Panthers vs Virginia Tech Hokies · 23:00 UTC",
		});
		expect(render(active(22498, 0), total)).toEqual({
			name: "Total 54.5 · Over",
			subtitle: "Oct 2 · Pittsburgh Panthers vs Virginia Tech Hokies · 23:00 UTC",
		});
		expect(render({ kind: "settled", outcome: 22498 }, settle(total))).toEqual({
			name: "Total 54.5",
			subtitle: "Settled · Oct 2 · Pittsburgh Panthers vs Virginia Tech Hokies · 23:00 UTC",
		});
		const grouped = info(`${pittVt}|line:54.5`, ["template:Over", "template:Under"], match, "template:sportsTotal");
		expect(render({ kind: "settled", outcome: 22498 }, settle(grouped)).name).toBe("Total 54.5");
	});

	it("dates an IPO market cap outcome by its listing deadline", () => {
		const ipo = info(
			"company:Anthropic|listingDeadline:20270501-0359|marketCapThresholdB:1500",
			["Yes", "No"],
			null,
			"template:companyIpoFirstDayMarketCap",
		);
		expect(render(active(19821, 0), ipo)).toEqual({
			name: "Anthropic first-day market cap ≥ 1500B · Yes",
			subtitle: "Lists by May 1 · 03:59 UTC",
		});
	});

	it("labels a settled outcome from its settled spec and question, without a side", () => {
		const settled = toSettledOutcomeInfo({
			spec: {
				outcome: 27102,
				name: "Recurring Named Outcome",
				description: "index:1",
				sideSpecs: [{ name: "Yes" }, { name: "No" }],
				quoteToken: "USDC",
			},
			settleFraction: "0.0",
			details: "price:61952.3",
			question: { question: { settled: 1736 }, ...bucket },
		});
		expect(getOutcomeLabel({ kind: "settled", outcome: 27102 }, settled)).toEqual({
			title: "BTC 54649–56880",
			side: null,
			context: "BTC",
			time: { at: Date.UTC(2026, 10, 22, 6, 0), role: "event" },
		});
	});

	it("falls back to the outcome number only when the metadata names nothing", () => {
		expect(getOutcomeLabel(active(37313, 0), undefined)).toBeNull();
		expect(getOutcomeLabel(active(37313, 0), info("", ["Yes", "No"]))?.title).toBe("Outcome 37313");
	});
});

describe.each(Object.entries(SNAPSHOTS))("every %s outcome side", (network, snapshot) => {
	const index = indexOutcomeMeta(snapshot);
	const rows = snapshot.outcomes.flatMap((spec) => {
		const outcomeInfo = index.get(spec.outcome);
		if (!outcomeInfo) throw new Error(`outcome ${spec.outcome} missing from its own index`);
		return spec.sideSpecs.map((_, side) => ({ spec, info: outcomeInfo, coin: active(spec.outcome, side) }));
	});

	it("reads as the outcome it is, never as the raw coin, a bare number or a placeholder", () => {
		const offenders = rows.flatMap(({ spec, info: outcomeInfo, coin }) => {
			const { name, subtitle } = render(coin, outcomeInfo);
			const bare = name.startsWith(`Outcome ${spec.outcome}`) && hasUsableText(spec, outcomeInfo.question);
			const broken = name.includes("{") || subtitle.includes("{") || name.startsWith("+") || bare;
			return broken ? [`+${coin.kind === "active" ? coin.encoding : ""} ${name} | ${subtitle}`] : [];
		});
		expect(offenders).toEqual([]);
	});

	it("reads apart from every other outcome, except pinned pairs that differ only in fields the label does not show", () => {
		const seen = new Map<string, { outcome: number; identity: string }>();
		const offenders: string[] = [];
		const unshownOnly: string[] = [];
		for (const { spec, info: outcomeInfo, coin } of rows) {
			const { name, subtitle } = render(coin, outcomeInfo);
			const shown = `${name} | ${subtitle}`;
			const identity = getShownIdentity(spec, outcomeInfo.question);
			const earlier = seen.get(shown);
			if (earlier && earlier.outcome !== spec.outcome) {
				const pair = `${earlier.outcome}/${spec.outcome}`;
				if (earlier.identity === identity) unshownOnly.push(pair);
				else offenders.push(`${pair} both read ${shown}`);
			}
			seen.set(shown, { outcome: spec.outcome, identity });
		}
		expect(offenders).toEqual([]);
		expect([...new Set(unshownOnly)]).toEqual(Object.keys(UNSHOWN_ONLY_PAIRS[network]));
	});

	it("reads the same once settled, from what settledOutcome returns", () => {
		const offenders = snapshot.outcomes.flatMap((spec) => {
			const question = index.get(spec.outcome)?.question;
			if (!question) return [];
			const settled = toSettledOutcomeInfo({
				spec,
				settleFraction: "0.0",
				details: "",
				question: { question: { settled: 0 }, ...question },
			});
			const before = getOutcomeLabel(active(spec.outcome, 0), index.get(spec.outcome));
			const after = getOutcomeLabel({ kind: "settled", outcome: spec.outcome }, settled);
			return after?.title === before?.title &&
				after?.context === before?.context &&
				after?.time?.at === before?.time?.at
				? []
				: [`${spec.outcome}: ${before?.title} became ${after?.title}`];
		});
		expect(offenders).toEqual([]);
	});
});
