import { describe, expect, it } from "vitest";
import { type OutcomeEvent, parseOutcomeEvent } from "@/domain/market/outcome-description";

const SPORTS_RESULT =
	"competition:Spanish La Liga|contestType:Match|countedPlay:regulation time, 90 minutes plus stoppage time|officialSource:Spanish La Liga|participantA:Racing Santander|participantB:Real Sociedad|resolutionDeadline:20270222-1515|scheduledStart:20261122-1515|season:2026/27|sport:Soccer|stage:Matchday 13";
const PITT_VT =
	"participantA:Pittsburgh Panthers|participantB:Virginia Tech Hokies|resolutionDeadline:20261003-2300|scheduledStart:20261002-2300";
const BTC_BUCKET = "class:priceBucket|underlying:BTC|expiry:20261122-0600|priceThresholds:54649,56880|period:1d";

describe("parseOutcomeEvent", () => {
	it.each<[string, string, OutcomeEvent]>([
		[
			"template:binaryPrice",
			"perp:xyz:ANT|priceDescription:xyz:ANT-USDC perp mark|seconds:60|threshold:88.61|time:20261121-2100",
			{ kind: "price", condition: "above", underlying: "xyz:ANT", target: "88.61", expiry: "20261121-2100" },
		],
		[
			"template:binaryPrice6",
			"perp:BTC|priceDescription:the Hyperliquid BTC perp trade|seconds:90|threshold:86000|time:20261006-2300",
			{ kind: "price", condition: "above", underlying: "BTC", target: "86000", expiry: "20261006-2300" },
		],
		[
			"template:binaryPriceExternal",
			"feed:https://data.chain.link/streams/btc-usd-twap-60s-streams|instrument:BTC/USD|priceDescription:BTC/USD|seconds:60|shortName:BTC|threshold:57942.57|time:20261121-0715",
			{ kind: "price", condition: "above", underlying: "BTC", target: "57942.57", expiry: "20261121-0715" },
		],
		[
			"template:priceTouch",
			"perp:xyz:CL|priceDescription:xyz:CL-USDC perp mark|seconds:3|target:105|time:20261201-0000",
			{ kind: "price", condition: "touch", underlying: "xyz:CL", target: "105", expiry: "20261201-0000" },
		],
		[
			"Recurring",
			"class:priceBinary|underlying:SOL|expiry:20261122-0600|targetPrice:65.395|period:1d",
			{ kind: "price", condition: "above", underlying: "SOL", target: "65.395", expiry: "20261122-0600" },
		],
		[
			"Recurring",
			BTC_BUCKET,
			{ kind: "priceBucket", underlying: "BTC", thresholds: ["54649", "56880"], expiry: "20261122-0600" },
		],
		[
			"template:sportsContestResult",
			SPORTS_RESULT,
			{
				kind: "contest",
				competition: "Spanish La Liga",
				participants: ["Racing Santander", "Real Sociedad"],
				scheduledStart: "20261122-1515",
				deadline: "20270222-1515",
			},
		],
		[
			"template:sportsContestWinner7",
			"competition:NBA|contestType:game|officialSource:ESPN|participantA:Atlanta Hawks|participantB:Dallas Mavericks|resolutionDeadline:20261017-0600|scheduledStart:20261017-0000|season:2027|shortNameA:Hawks|shortNameB:Mavericks|sport:basketball|stage:Preseason",
			{
				kind: "contest",
				competition: "NBA",
				participants: ["Atlanta Hawks", "Dallas Mavericks"],
				scheduledStart: "20261017-0000",
				deadline: "20261017-0600",
			},
		],
		[
			"template:sportsContestParticipant2",
			"participant:Crystal Palace",
			{ kind: "participant", participant: "Crystal Palace" },
		],
		[
			"template:sportsTournamentParticipant",
			"participant:Buffalo Bills",
			{ kind: "participant", participant: "Buffalo Bills" },
		],
		["template:sportsContestDraw2", "", { kind: "draw" }],
		[
			"template:sportsTournamentWinner",
			"competition:English Premier League|officialSource:English Premier League|resolutionDeadline:20270605-1200|season:2026/2027|sport:football/soccer",
			{ kind: "tournament", competition: "English Premier League", season: "2026/2027", deadline: "20270605-1200" },
		],
		[
			"template:companyIpoFirstDayMarketCap",
			"company:Anthropic|listingDeadline:20270501-0359|marketCapThresholdB:1500",
			{ kind: "ipoMarketCap", company: "Anthropic", thresholdB: "1500", deadline: "20270501-0359" },
		],
		[
			"template:policyRateDecision",
			"decisionDeadline:20270127-1900|decisionLabel:December 2026|institution:Federal Open Market Committee|officialSource:Federal Open Market Committee|policyMeasure:the upper bound of the target range for the federal funds rate|scheduledDecision:20261209-1900",
			{
				kind: "rateDecision",
				institution: "Federal Open Market Committee",
				label: "December 2026",
				scheduled: "20261209-1900",
				deadline: "20270127-1900",
			},
		],
		["template:policyRateDecrease", "", { kind: "rateMove", move: "decrease" }],
		["template:policyRateIncrease3", "", { kind: "rateMove", move: "increase" }],
		["template:policyRateNoChange", "", { kind: "rateMove", move: "noChange" }],
		[
			"template:aiModelHeadToHead",
			"dateTime:20261002-1700|modelA:gemini-4-argon-high|modelB:claude-opus-5.5-high|shortNameA:Gemini|shortNameB:Opus",
			{
				kind: "contest",
				competition: null,
				participants: ["gemini-4-argon-high", "claude-opus-5.5-high"],
				scheduledStart: "20261002-1700",
				deadline: null,
			},
		],
		[
			"template:sportsSpread",
			`${PITT_VT}|shortNameA:Pitt|spread:+2.5`,
			{
				kind: "spread",
				participants: ["Pittsburgh Panthers", "Virginia Tech Hokies"],
				spread: "+2.5",
				scheduledStart: "20261002-2300",
			},
		],
		[
			"template:sportsTotal",
			`${PITT_VT}|line:54.5`,
			{
				kind: "total",
				participants: ["Pittsburgh Panthers", "Virginia Tech Hokies"],
				line: "54.5",
				scheduledStart: "20261002-2300",
			},
		],
		[
			"template:scalarPrice3",
			"high:5.5|low:5.25|perp:frce:US10Y|seconds:3600|time:20261015-1600",
			{ kind: "priceRange", underlying: "frce:US10Y", lower: "5.25", upper: "5.5", expiry: "20261015-1600" },
		],
		[
			"template:sportsScalarMarket3",
			"event:Lontong|high:2|low:1|measure:Lontong|scheduledStart:20261212-1212",
			{ kind: "scalar", subject: "Lontong", low: "1", high: "2", scheduledStart: "20261212-1212" },
		],
		[
			"template:companyNextExecutivePerson",
			"person:Cristiano Ronaldo",
			{ kind: "participant", participant: "Cristiano Ronaldo" },
		],
		[
			"template:awardCandidate",
			"candidate:Black Bag|subject:Black Bag",
			{ kind: "participant", participant: "Black Bag" },
		],
		[
			"template:companyNextExecutive",
			"company:NVIDIA|deadline:20261202-0000|role:CEO",
			{ kind: "executive", company: "NVIDIA", role: "CEO", deadline: "20261202-0000" },
		],
		[
			"template:awardWinner",
			"award:Booker Prize|awardingBody:Booker Prize Foundation|period:2026|resolutionDeadline:20261116-0000",
			{ kind: "award", award: "Booker Prize", period: "2026", deadline: "20261116-0000" },
		],
		["template fallback", "other", { kind: "fallback" }],
		["Recurring Fallback", "other", { kind: "fallback" }],
		["Fallback", "", { kind: "fallback" }],
		["template:awardOther", "", { kind: "other" }],
		["template:companyNextExecutiveOther", "", { kind: "other" }],
	])("reads %s", (name, description, expected) => {
		expect(parseOutcomeEvent({ name, description })).toEqual(expected);
	});

	it.each([
		["May CPI year-over-year", "The question resolves by assigning Yes to exactly one of Below 4.3%."],
		["template:sportsSpread", "participantA:Pittsburgh Panthers|participantB:Virginia Tech Hokies"],
		["template:binaryPrice", "perp:BTC|time:20261006-2300"],
		["template:sportsContestResult", "participantA:Racing Santander"],
		["toString", ""],
	])("keeps the raw name and description of %s when it cannot read the template", (name, description) => {
		expect(parseOutcomeEvent({ name, description })).toEqual({ kind: "unknown", name, description });
	});

	it("labels each named outcome of a price bucket question with the threshold range its index points at", () => {
		const bucket = parseOutcomeEvent({ name: "Recurring", description: BTC_BUCKET });
		const member = (index: number) => ({ name: "Recurring Named Outcome", description: `index:${index}` });

		expect([0, 1, 2].map((index) => parseOutcomeEvent(member(index), bucket))).toEqual([
			{ kind: "priceRange", underlying: "BTC", lower: null, upper: "54649", expiry: "20261122-0600" },
			{ kind: "priceRange", underlying: "BTC", lower: "54649", upper: "56880", expiry: "20261122-0600" },
			{ kind: "priceRange", underlying: "BTC", lower: "56880", upper: null, expiry: "20261122-0600" },
		]);
		expect(parseOutcomeEvent(member(3), bucket)).toEqual({ kind: "unknown", ...member(3) });
		expect(parseOutcomeEvent({ name: "Recurring Fallback", description: "other" }, bucket)).toEqual({
			kind: "fallback",
		});
	});

	it("reads a named outcome by its own template when its question is not a price bucket", () => {
		const contest = parseOutcomeEvent({ name: "template:sportsContestResult", description: SPORTS_RESULT });

		expect(
			parseOutcomeEvent(
				{ name: "template:sportsContestParticipant2", description: "participant:Real Sociedad" },
				contest,
			),
		).toEqual({ kind: "participant", participant: "Real Sociedad" });
	});
});
