type Fields = ReadonlyMap<string, string>;

export type RateMove = "decrease" | "increase" | "noChange";

export type OutcomeEvent =
	| { kind: "price"; condition: "above" | "touch"; underlying: string; target: string; expiry: string }
	| { kind: "priceBucket"; underlying: string; thresholds: readonly string[]; expiry: string }
	| { kind: "priceRange"; underlying: string; lower: string | null; upper: string | null; expiry: string }
	| {
			kind: "contest";
			competition: string | null;
			participants: readonly [string, string];
			scheduledStart: string | null;
			deadline: string | null;
	  }
	| { kind: "spread"; participants: readonly [string, string]; spread: string; scheduledStart: string | null }
	| { kind: "total"; participants: readonly [string, string]; line: string; scheduledStart: string | null }
	| { kind: "scalar"; subject: string; low: string; high: string; scheduledStart: string | null }
	| { kind: "participant"; participant: string }
	| { kind: "draw" }
	| { kind: "other" }
	| { kind: "fallback" }
	| { kind: "tournament"; competition: string; season: string | null; deadline: string | null }
	| { kind: "ipoMarketCap"; company: string; thresholdB: string; deadline: string | null }
	| { kind: "rateDecision"; institution: string; label: string; scheduled: string | null; deadline: string | null }
	| { kind: "rateMove"; move: RateMove }
	| { kind: "executive"; company: string; role: string; deadline: string | null }
	| { kind: "award"; award: string; period: string | null; deadline: string | null }
	| { kind: "unknown"; name: string; description: string };

type PriceBucketEvent = Extract<OutcomeEvent, { kind: "priceBucket" }>;

type TemplateParser = (fields: Fields) => OutcomeEvent | null;

interface Described {
	name: string;
	description: string;
}

const TEMPLATE_PREFIX = "template:";
const TEMPLATE_VERSION = /\d+$/;

export function parseOutcomeDescription(description: string): Map<string, string> {
	const fields = new Map<string, string>();
	for (const part of description.split("|")) {
		const colon = part.indexOf(":");
		if (colon > 0) fields.set(part.slice(0, colon), part.slice(colon + 1).trim());
	}
	return fields;
}

export function isTemplateName(name: string): boolean {
	return name.startsWith(TEMPLATE_PREFIX);
}

function parsePrice(
	condition: "above" | "touch",
	underlying: string | undefined,
	target: string | undefined,
	expiry: string | undefined,
): OutcomeEvent | null {
	if (!underlying || !target || !expiry) return null;
	return { kind: "price", condition, underlying, target, expiry };
}

function parsePriceBucket(fields: Fields): OutcomeEvent | null {
	const underlying = fields.get("underlying");
	const thresholds = fields.get("priceThresholds");
	const expiry = fields.get("expiry");
	if (!underlying || !thresholds || !expiry) return null;
	return { kind: "priceBucket", underlying, thresholds: thresholds.split(","), expiry };
}

function parseScalarPrice(fields: Fields): OutcomeEvent | null {
	const underlying = fields.get("perp");
	const lower = fields.get("low");
	const upper = fields.get("high");
	const expiry = fields.get("time");
	if (!underlying || !lower || !upper || !expiry) return null;
	return { kind: "priceRange", underlying, lower, upper, expiry };
}

function getParticipants(fields: Fields, a: string, b: string): readonly [string, string] | null {
	const participantA = fields.get(a);
	const participantB = fields.get(b);
	return participantA && participantB ? [participantA, participantB] : null;
}

function parseContest(fields: Fields): OutcomeEvent | null {
	const participants = getParticipants(fields, "participantA", "participantB");
	if (!participants) return null;
	return {
		kind: "contest",
		competition: fields.get("competition") ?? null,
		participants,
		scheduledStart: fields.get("scheduledStart") ?? null,
		deadline: fields.get("resolutionDeadline") ?? null,
	};
}

function parseHeadToHead(fields: Fields): OutcomeEvent | null {
	const participants = getParticipants(fields, "modelA", "modelB");
	if (!participants) return null;
	return {
		kind: "contest",
		competition: null,
		participants,
		scheduledStart: fields.get("dateTime") ?? null,
		deadline: null,
	};
}

function parseSpread(fields: Fields): OutcomeEvent | null {
	const participants = getParticipants(fields, "participantA", "participantB");
	const spread = fields.get("spread");
	if (!participants || !spread) return null;
	return { kind: "spread", participants, spread, scheduledStart: fields.get("scheduledStart") ?? null };
}

function parseTotal(fields: Fields): OutcomeEvent | null {
	const participants = getParticipants(fields, "participantA", "participantB");
	const line = fields.get("line");
	if (!participants || !line) return null;
	return { kind: "total", participants, line, scheduledStart: fields.get("scheduledStart") ?? null };
}

function parseScalar(fields: Fields): OutcomeEvent | null {
	const subject = fields.get("event") ?? fields.get("measure");
	const low = fields.get("low");
	const high = fields.get("high");
	if (!subject || !low || !high) return null;
	return { kind: "scalar", subject, low, high, scheduledStart: fields.get("scheduledStart") ?? null };
}

function parseParticipant(key: string): TemplateParser {
	return (fields) => {
		const participant = fields.get(key);
		return participant ? { kind: "participant", participant } : null;
	};
}

function parseTournament(fields: Fields): OutcomeEvent | null {
	const competition = fields.get("competition");
	if (!competition) return null;
	return {
		kind: "tournament",
		competition,
		season: fields.get("season") ?? null,
		deadline: fields.get("resolutionDeadline") ?? null,
	};
}

function parseIpoMarketCap(fields: Fields): OutcomeEvent | null {
	const company = fields.get("company");
	const thresholdB = fields.get("marketCapThresholdB");
	if (!company || !thresholdB) return null;
	return { kind: "ipoMarketCap", company, thresholdB, deadline: fields.get("listingDeadline") ?? null };
}

function parseRateDecision(fields: Fields): OutcomeEvent | null {
	const institution = fields.get("institution");
	const label = fields.get("decisionLabel");
	if (!institution || !label) return null;
	return {
		kind: "rateDecision",
		institution,
		label,
		scheduled: fields.get("scheduledDecision") ?? null,
		deadline: fields.get("decisionDeadline") ?? null,
	};
}

function parseExecutive(fields: Fields): OutcomeEvent | null {
	const company = fields.get("company");
	const role = fields.get("role");
	if (!company || !role) return null;
	return { kind: "executive", company, role, deadline: fields.get("deadline") ?? null };
}

function parseAward(fields: Fields): OutcomeEvent | null {
	const award = fields.get("award");
	if (!award) return null;
	return {
		kind: "award",
		award,
		period: fields.get("period") ?? null,
		deadline: fields.get("resolutionDeadline") ?? null,
	};
}

function always(event: OutcomeEvent): TemplateParser {
	return () => event;
}

const TEMPLATES = new Map<string, TemplateParser>([
	["binaryPrice", (f) => parsePrice("above", f.get("perp"), f.get("threshold"), f.get("time"))],
	["binaryPriceExternal", (f) => parsePrice("above", f.get("shortName"), f.get("threshold"), f.get("time"))],
	["priceTouch", (f) => parsePrice("touch", f.get("perp"), f.get("target"), f.get("time"))],
	["scalarPrice", parseScalarPrice],
	["scalePrice", parseScalarPrice],
	["class:priceBinary", (f) => parsePrice("above", f.get("underlying"), f.get("targetPrice"), f.get("expiry"))],
	["class:priceBucket", parsePriceBucket],
	["sportsContestWinner", parseContest],
	["sportsContestResult", parseContest],
	["aiModelHeadToHead", parseHeadToHead],
	["sportsSpread", parseSpread],
	["sportsTotal", parseTotal],
	["sportsScalarMarket", parseScalar],
	["sportsContestParticipant", parseParticipant("participant")],
	["sportsTournamentParticipant", parseParticipant("participant")],
	["companyNextExecutivePerson", parseParticipant("person")],
	["awardCandidate", parseParticipant("candidate")],
	["sportsContestDraw", always({ kind: "draw" })],
	["sportsTournamentWinner", parseTournament],
	["companyIpoFirstDayMarketCap", parseIpoMarketCap],
	["companyNextExecutive", parseExecutive],
	["awardWinner", parseAward],
	["policyRateDecision", parseRateDecision],
	["policyRateDecrease", always({ kind: "rateMove", move: "decrease" })],
	["policyRateIncrease", always({ kind: "rateMove", move: "increase" })],
	["policyRateNoChange", always({ kind: "rateMove", move: "noChange" })],
	["companyNextExecutiveOther", always({ kind: "other" })],
	["awardOther", always({ kind: "other" })],
	["template fallback", always({ kind: "fallback" })],
	["Recurring Fallback", always({ kind: "fallback" })],
	["Fallback", always({ kind: "fallback" })],
]);

function getTemplateKey(name: string, fields: Fields): string {
	if (isTemplateName(name)) return name.slice(TEMPLATE_PREFIX.length).replace(TEMPLATE_VERSION, "");
	const outcomeClass = fields.get("class");
	return outcomeClass ? `class:${outcomeClass}` : name;
}

function getPriceRange(bucket: PriceBucketEvent, index: string | undefined): OutcomeEvent | null {
	const { underlying, thresholds, expiry } = bucket;
	const position = Number(index);
	if (index === undefined || !Number.isInteger(position) || position < 0 || position > thresholds.length) return null;
	return {
		kind: "priceRange",
		underlying,
		lower: thresholds[position - 1] ?? null,
		upper: thresholds[position] ?? null,
		expiry,
	};
}

export function parseOutcomeEvent({ name, description }: Described, question?: OutcomeEvent): OutcomeEvent {
	const fields = parseOutcomeDescription(description);
	const range = question?.kind === "priceBucket" ? getPriceRange(question, fields.get("index")) : null;
	if (range) return range;
	const parse = TEMPLATES.get(getTemplateKey(name, fields));
	return parse?.(fields) ?? { kind: "unknown", name, description };
}
