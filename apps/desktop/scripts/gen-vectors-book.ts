// Golden vectors for the order book panel, the trades tape and the display formatters.
// Every expected value comes from running the web app's own functions. The only code mirrored
// here is the few lines of JSX glue in orderbook-panel.tsx, orderbook-row.tsx and
// trades-panel.tsx that combine those functions, marked where it appears.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { get24hChange, getAvgPrice, getOiUsd, getPercent } from "@/domain/market/calculations";
import { formatNumber, formatPercent, formatPrice, formatToken, formatUSD, shortenAddress } from "@/lib/format";
import {
	aggregateLevels,
	type BookLevel,
	getMaxTotal,
	getPriceGroupingKey,
	getPriceGroupingOptions,
	getSpreadInfo,
	getTickSizes,
	processLevels,
	type RawBookLevel,
} from "@/lib/trade/orderbook";
import { processTrades, type RawTrade } from "@/lib/trade/trades";
import { getResolvedFormatLocale } from "@/stores/use-global-settings-store";

const desktop = resolve(import.meta.dirname, "..");
const HL_FIXTURES = resolve(desktop, "crates/ht-hl/tests/fixtures");

type Num = number | null | undefined;

// JSON cannot carry NaN, Infinity or -0, so every number travels as its JS string form.
function num(value: Num): string | null {
	if (value === null || value === undefined) return null;
	return Object.is(value, -0) ? "-0" : String(value);
}

function attempt<T>(run: () => T): { out: T } | { error: string } {
	try {
		return { out: run() };
	} catch (error) {
		return { error: error instanceof Error ? error.name : String(error) };
	}
}

function frames<T>(file: string): T[] {
	return readFileSync(resolve(HL_FIXTURES, file), "utf8")
		.split("\n")
		.filter(Boolean)
		.map((line) => (JSON.parse(line) as { data: T }).data);
}

function levelOut(level: BookLevel) {
	return { price: num(level.price), size: num(level.size), total: num(level.total) };
}

// Inputs: a value as the web hands it to a formatter (number, string, null or undefined).
type Input = { num: string } | { str: string } | null;

function inputOf(value: unknown): Input {
	if (typeof value === "number") return { num: num(value) as string };
	if (typeof value === "string") return { str: value };
	return null;
}

// ----- order book -----

// Feed quote amounts to the web accumulator so each level contributes at its own price.
function quoteLevel(level: RawBookLevel): RawBookLevel {
	return { ...level, sz: String(Number(level.px) * Number(level.sz)) };
}

// Depth bar width and the three cell strings.
function rowView(level: BookLevel, maxTotal: number, priceDecimals: number, showInQuote: boolean, szDecimals: number) {
	const depthPct = maxTotal > 0 ? (level.total / maxTotal) * 100 : 0;
	const displayDecimals = showInQuote ? 2 : szDecimals;
	return {
		depthPct: num(depthPct),
		price: formatNumber(level.price, priceDecimals),
		size: formatNumber(level.size, { decimals: displayDecimals, compact: true }),
		total: formatNumber(level.total, { decimals: displayDecimals, compact: true }),
	};
}

// Mirrors the spread line in orderbook-panel.tsx.
function spreadLine(spread: string | undefined, markPx: string | undefined) {
	const spreadPct = getPercent(spread, markPx);
	return `${formatNumber(spread, 2)} (${formatNumber(spreadPct, 3)}%)`;
}

function groupingOut(mid: Num) {
	return attempt(() =>
		getPriceGroupingOptions(mid ?? undefined).map((option) => ({
			key: option.key,
			nSigFigs: option.nSigFigs,
			mantissa: option.mantissa ?? null,
			tickSize: num(option.tickSize),
			decimals: option.decimals,
			label: option.label,
		})),
	);
}

type Book = { levels: [RawBookLevel[], RawBookLevel[]]; spread?: string };

const LIMITS = [undefined, 0, 1, 3, 20, 50];
const SZ_DECIMALS = [0, 1, 2, 3, 4, 5, 6, 7, 8];

function bookCase(name: string, book: Book, markPx: string | undefined) {
	const [rawBids, rawAsks] = book.levels;
	const markNum = markPx === undefined ? undefined : Number(markPx);
	const options = getPriceGroupingOptions(markNum);
	const priceDecimalsList = [...new Set([2, ...options.map((option) => option.decimals)])];
	const views = LIMITS.map((limit) => {
		const bids = processLevels(rawBids, limit);
		const asks = processLevels(rawAsks, limit);
		const maxTotal = getMaxTotal(bids, asks);
		const spreadInfo = getSpreadInfo(bids, asks);
		return {
			limit: limit ?? null,
			bids: bids.map(levelOut),
			asks: asks.map(levelOut),
			maxTotal: num(maxTotal),
			spreadInfo: {
				mid: num(spreadInfo.mid),
				spread: num(spreadInfo.spread),
				spreadPct: num(spreadInfo.spreadPct),
			},
		};
	});
	const bids = processLevels(rawBids);
	const asks = processLevels(rawAsks);
	const quoteBids = processLevels(rawBids.map(quoteLevel));
	const quoteAsks = processLevels(rawAsks.map(quoteLevel));
	const rows = [];
	for (const priceDecimals of priceDecimalsList) {
		for (const szDecimals of SZ_DECIMALS) {
			for (const showInQuote of [false, true]) {
				if (showInQuote && szDecimals !== 0) continue;
				const bidRows = showInQuote ? quoteBids : bids;
				const askRows = showInQuote ? quoteAsks : asks;
				const maxTotal = getMaxTotal(bidRows, askRows);
				rows.push({
					priceDecimals,
					szDecimals,
					showInQuote,
					bids: bidRows.map((level) => rowView(level, maxTotal, priceDecimals, showInQuote, szDecimals)),
					asks: askRows.map((level) => rowView(level, maxTotal, priceDecimals, showInQuote, szDecimals)),
				});
			}
		}
	}
	const ticks = [...getTickSizes(bids[0]?.price), ...getTickSizes(asks[0]?.price), 0, Number.NaN];
	const aggregated = ticks.map((tick) => ({
		tick: num(tick),
		bids: aggregateLevels(bids, tick, "bid").map(levelOut),
		asks: aggregateLevels(asks, tick, "ask").map(levelOut),
	}));
	return {
		name,
		book,
		markPx: markPx ?? null,
		views,
		rows,
		aggregated,
		spreadLine: spreadLine(book.spread, markPx),
	};
}

function lv(px: string, sz: string, n = 1): RawBookLevel {
	return { px, sz, n };
}

function ladder(start: number, step: number, count: number, size: (i: number) => string): RawBookLevel[] {
	return Array.from({ length: count }, (_, i) => lv(String(start + step * i), size(i), i + 1));
}

const SYNTHETIC_BOOKS: { name: string; book: Book; markPx: string | undefined }[] = [
	{ name: "empty", book: { levels: [[], []] }, markPx: undefined },
	{ name: "empty bids", book: { levels: [[], [lv("100.5", "2")]], spread: "0.5" }, markPx: "100.25" },
	{ name: "empty asks", book: { levels: [[lv("99.5", "2")], []] }, markPx: "99.5" },
	{ name: "one level each", book: { levels: [[lv("10", "1")], [lv("11", "3")]], spread: "1" }, markPx: "10.5" },
	{
		name: "crossed",
		book: { levels: [[lv("101", "1"), lv("100", "2")], [lv("99", "1.5"), lv("102", "4")]], spread: "-2" },
		markPx: "100",
	},
	{
		name: "zero best bid",
		book: { levels: [[lv("0", "5"), lv("0", "1")], [lv("0.0001", "1")]] },
		markPx: "0.00005",
	},
	{
		name: "huge prices",
		book: {
			levels: [ladder(123456789012, -1000, 25, (i) => `${i + 0.5}`), ladder(123456790012, 1000, 25, (i) => `${i * 3}`)],
			spread: "1000",
		},
		markPx: "123456789512",
	},
	{
		name: "tiny prices",
		book: {
			levels: [
				ladder(0.000012345, -0.000000001, 22, (i) => `${(i + 1) * 1000000}`),
				ladder(0.000012346, 0.000000001, 22, (i) => `${(i + 1) * 123456.789}`),
			],
			spread: "0.000000001",
		},
		markPx: "0.0000123455",
	},
	{
		name: "fractional sizes accumulate",
		book: {
			levels: [ladder(3.21, -0.01, 30, () => "0.1"), ladder(3.22, 0.01, 30, () => "0.2")],
			spread: "0.01",
		},
		markPx: "3.215",
	},
	{
		name: "unparsable levels",
		book: { levels: [[lv("abc", "1"), lv("", ""), lv(" 5 ", "1e3")], [lv("0x10", "2"), lv("6", "NaN")]] },
		markPx: "5.5",
	},
	{
		name: "big sizes compact",
		book: {
			levels: [ladder(2.5, -0.5, 4, (i) => `${12345 * 10 ** i}.678`), ladder(3, 0.5, 4, (i) => `${9999.5 * 10 ** i}`)],
			spread: "0.5",
		},
		markPx: "2.75",
	},
];

const MID_GRID: Num[] = (() => {
	const mids: Num[] = [];
	for (let k = -12; k <= 25; k += 1) {
		const x = 10 ** k;
		mids.push(x, x * (1 - 2 ** -52), x * (1 + 2 ** -52), 9.99995 * x, 2.5 * x);
	}
	mids.push(46191.5, 97123.456, 0.00012345, 1, 3.2, 1e-100, 1e-300, 5e-324, 1e300, Number.MAX_VALUE);
	mids.push(0, -0, -1, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, null, undefined);
	return mids;
})();

const SPREAD_GRID: [string | undefined, string | undefined][] = [
	[undefined, "46191.5"],
	["1", "46191.5"],
	["0.5", undefined],
	["1.0", "0"],
	["0.0001", "0.01234"],
	["12.30", "97123.456"],
	["1", "3"],
	["abc", "100"],
	["", "100"],
];

function bookVectors() {
	const recorded = frames<Book & { coin: string; time: number }>("l2Book.jsonl").map((frame, i) =>
		bookCase(`l2Book.jsonl frame ${i}`, { levels: frame.levels, spread: frame.spread }, frame.levels[0][0]?.px),
	);
	return {
		source:
			"apps/terminal/src/lib/trade/orderbook.ts; glue from components/trade/orderbook/orderbook-panel.tsx and orderbook-row.tsx",
		books: [...recorded, ...SYNTHETIC_BOOKS.map(({ name, book, markPx }) => bookCase(name, book, markPx))],
		grouping: MID_GRID.map((mid) => ({ mid: num(mid), options: groupingOut(mid) })),
		groupingKeys: [null, { nSigFigs: 5 }, { nSigFigs: 5, mantissa: 2 }, { nSigFigs: 3 }].map(
			(selection) => ({
				selection,
				key: getPriceGroupingKey(selection as Parameters<typeof getPriceGroupingKey>[0]),
			}),
		),
		tickSizes: MID_GRID.map((price) => ({ price: num(price), ticks: getTickSizes(price ?? undefined).map(num) })),
		spreadLines: SPREAD_GRID.map(([spread, markPx]) => ({
			spread: spread ?? null,
			markPx: markPx ?? null,
			line: spreadLine(spread, markPx),
		})),
	};
}

// ----- trades -----

// processTrades formats time with the runtime's default locale and time zone. Vectors pin both to
// en-US and an explicit fixed-offset zone by filling in those defaults while the real function runs.
function withLocaleAndZone<T>(timeZone: string, run: () => T): T {
	const original = Date.prototype.toLocaleTimeString;
	Date.prototype.toLocaleTimeString = function (this: Date, _locales, options) {
		return original.call(this, "en-US", { ...options, timeZone });
	};
	try {
		return run();
	} finally {
		Date.prototype.toLocaleTimeString = original;
	}
}

// The Rust side takes the UTC offset in effect at each trade's time, so vectors carry it per trade.
const ZONES = ["UTC", "Asia/Kolkata", "Asia/Kathmandu", "Etc/GMT+5", "Etc/GMT-14", "Pacific/Marquesas", "America/New_York"];

function offsetMinutes(timeZone: string, time: number): number {
	const name = new Intl.DateTimeFormat("en-US", { timeZone, timeZoneName: "longOffset" })
		.formatToParts(time)
		.find((part) => part.type === "timeZoneName")?.value;
	const match = name?.match(/^GMT(?:([+-])(\d\d):(\d\d))?$/);
	if (!match) throw new Error(`no offset for ${timeZone}: ${name}`);
	const minutes = Number(match[2] ?? 0) * 60 + Number(match[3] ?? 0);
	return match[1] === "-" ? -minutes : minutes;
}

const SYNTHETIC_TIMES = [
	0, 43_199_999, 43_200_000, 46_800_000, 86_399_999, 1_797_287_610_776, 1_700_000_000_123, 4_102_444_799_000,
];

function trade(side: string, px: string, sz: string, time: number, tid: number): RawTrade {
	return {
		coin: "X",
		side,
		px,
		sz,
		time,
		hash: `0x${tid.toString(16).padStart(64, "0")}`,
		tid,
		users: ["0x0", "0x0"],
	} as RawTrade;
}

// Mirrors TradeRow in trades-panel.tsx.
function tradeRow(price: number, size: number, szDecimals: number, priceDecimals: number, showInQuote: boolean) {
	return {
		price: formatNumber(price, priceDecimals),
		size: showInQuote ? formatNumber(price * size, 2) : formatNumber(size, szDecimals),
	};
}

function tradesVectors() {
	const recorded = frames<RawTrade[]>("trades.jsonl").flat();
	const synthetic = [
		...SYNTHETIC_TIMES.map((time, i) => trade(i % 2 ? "B" : "A", "46191.5", "0.00047", time, i)),
		trade("B", "0.000012345", "123456789", 1_000, 100),
		trade("A", "123456789012", "0.5", 2_000, 101),
		trade("X", "1", "1", 3_000, 102),
		trade("A", "abc", "", 4_000, 103),
	];
	const raw = [...recorded, ...synthetic];
	const zones = ZONES.map((zone) => ({
		zone,
		processed: withLocaleAndZone(zone, () => processTrades(raw)).map((processed, i) => ({
			offsetMinutes: offsetMinutes(zone, raw[i].time),
			id: processed.id,
			hash: processed.hash,
			time: processed.time,
			price: num(processed.price),
			size: num(processed.size),
			side: processed.side,
		})),
	}));
	const processed = processTrades(raw);
	const rows = [];
	for (const priceDecimals of [0, 1, 2, 5]) {
		for (const szDecimals of SZ_DECIMALS) {
			rows.push({
				priceDecimals,
				szDecimals,
				showInQuote: false,
				rows: processed.map((p) => tradeRow(p.price, p.size, szDecimals, priceDecimals, false)),
			});
		}
		rows.push({
			priceDecimals,
			szDecimals: 0,
			showInQuote: true,
			rows: processed.map((p) => tradeRow(p.price, p.size, 0, priceDecimals, true)),
		});
	}
	return {
		source: "apps/terminal/src/lib/trade/trades.ts processTrades; glue from components/trade/orderbook/trades-panel.tsx",
		raw,
		zones,
		rows,
	};
}

// ----- display formatters and market calculations -----

const NUMBERS: number[] = [
	0, -0, 1, -1, 0.5, -0.5, 1.005, -1.005, 0.125, 2.5, 1.255, 0.1 + 0.2, 0.001, -0.001, 0.000001, -0.0000001, 1e-7,
	1.5e-10, 5e-324, 0.00047, 123.456789, 999.9995, 1234.5678, -1234.5678, 9999.994, 9999.995, 9999.99, 10000, -10000,
	12345.678, 46191.5, 99999.5, 999499, 999500, 999995, -999995, 999999.5, 1e6, 1234567.891, 9.99995e8, 1e9,
	999999999999.5, 1e12, 9.999995e14, 1e15, 1.5e15, 1e18, 1e21, 1.23e25, Number.MAX_SAFE_INTEGER, 1e300,
	Number.MAX_VALUE, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY,
];

const STRINGS: string[] = [
	"",
	"  ",
	"0",
	"-0",
	"1.0",
	"95001.5",
	"2.0001",
	" 42.50 ",
	" 42.5﻿",
	"1.5e3",
	"1e5",
	"1E-7",
	"5.",
	".5",
	"-.5",
	"+5",
	"0x10",
	"abc",
	"1,000",
	"NaN",
	"Infinity",
	"-1234.5678",
	"0.000000012345",
	"123456789.123456789",
	"99999.99999",
	"1e400",
	"1e-400",
	"00012.30",
	`1.${"1".repeat(100)}`,
	`1.${"1".repeat(101)}`,
];

const VALUES: unknown[] = [...NUMBERS, ...STRINGS, null, undefined];

type Opts = number | string | Record<string, unknown> | undefined;

const FORMATTERS: { fn: string; run: (value: never, opts: never) => string; opts: Opts[] }[] = [
	{
		fn: "formatNumber",
		run: formatNumber,
		opts: [
			undefined,
			0,
			2,
			3,
			8,
			100,
			{ compact: true },
			{ decimals: 0, compact: true },
			{ decimals: 2, compact: true },
			{ decimals: 5, compact: true },
			{ signDisplay: "exceptZero" },
			{ decimals: 2, maximumFractionDigits: 4 },
			{ minimumFractionDigits: 5 },
		],
	},
	{
		fn: "formatUSD",
		run: formatUSD,
		opts: [
			undefined,
			0,
			2,
			4,
			{ compact: false },
			{ decimals: 0, compact: true },
			{ decimals: 6, compact: false },
			{ signDisplay: "exceptZero" },
			{ signDisplay: "exceptZero", compact: false },
			{ decimals: 2, signDisplay: "auto", maximumFractionDigits: 0 },
		],
	},
	{
		fn: "formatPrice",
		run: formatPrice,
		opts: [
			undefined,
			{ decimals: 0 },
			{ decimals: 4 },
			{ decimals: 2, trimZeros: false },
			{ decimals: 6, compact: true },
			{ compact: true },
			{ decimals: 8, trimZeros: true },
			{ decimals: 4, signDisplay: "exceptZero", minimumFractionDigits: 1 },
		],
	},
	{
		fn: "formatToken",
		run: formatToken,
		opts: [
			undefined,
			2,
			"ETH",
			"",
			{ decimals: 2, symbol: "ETH" },
			{ decimals: 0, compact: true },
			{ compact: true, symbol: "BTC" },
			{ decimals: 3, maximumFractionDigits: 6, minimumFractionDigits: 1, signDisplay: "exceptZero", symbol: "HYPE" },
		],
	},
	{
		fn: "formatPercent",
		run: formatPercent,
		opts: [
			undefined,
			0,
			1,
			3,
			{ compact: true },
			{ decimals: 0, compact: true },
			{ signDisplay: "exceptZero" },
			{ signDisplay: "auto" },
			{ maximumFractionDigits: 2 },
			{ maximumFractionDigits: 1 },
			{ minimumFractionDigits: 4, maximumFractionDigits: 4 },
			{ minimumFractionDigits: 4, signDisplay: "exceptZero" },
		],
	},
];

const ADDRESSES = [
	"",
	"0x",
	"0x1234567",
	"0x12345678",
	"0x1234567890123456789012345678901234567890",
	"abcdefghij",
	"abcdefg",
	"abcdefgh",
];

const ADDRESS_LENGTHS: [number | undefined, number | undefined][] = [
	[undefined, undefined],
	[4, 4],
	[6, 4],
	[2, 0],
	[0, 3],
	[0, 0],
	[10, 10],
];

const CALC_INPUTS: unknown[] = [
	"100",
	"0",
	"-0",
	"1",
	"3",
	"7",
	"0.1",
	"-50",
	"46191.5",
	"123456789.123456789",
	"1e-25",
	"1e25",
	"",
	" 12 ",
	"abc",
	"+5",
	"5.",
	"1e400",
	"0.000000000000000000001",
	3,
	0.1,
	-0,
	1e21,
	1e-7,
	Number.NaN,
	Number.POSITIVE_INFINITY,
	null,
	undefined,
];

const CALCS: { fn: string; run: (a: never, b: never) => number | null }[] = [
	{ fn: "getPercent", run: getPercent },
	{ fn: "getAvgPrice", run: getAvgPrice },
	{ fn: "get24hChange", run: get24hChange },
	{ fn: "getOiUsd", run: getOiUsd },
];

function displayVectors() {
	const locale = getResolvedFormatLocale();
	if (locale !== "en-US") throw new Error(`display vectors need the en-US format locale, got ${locale}`);
	return {
		source: "apps/terminal/src/lib/format.ts (en-US), apps/terminal/src/domain/market/calculations.ts",
		locale,
		formatters: FORMATTERS.flatMap(({ fn, run, opts }) =>
			opts.map((opt) => ({
				fn,
				opts: opt ?? null,
				cases: VALUES.map((value) => ({
					in: inputOf(value),
					...attempt(() => run(value as never, opt as never)),
				})),
			})),
		),
		shortenAddress: ADDRESSES.flatMap((address) =>
			ADDRESS_LENGTHS.map(([start, end]) => ({
				address,
				start: start ?? null,
				end: end ?? null,
				out: shortenAddress(address, start, end),
			})),
		),
		calculations: CALCS.map(({ fn, run }) => ({
			fn,
			cases: CALC_INPUTS.flatMap((a) =>
				CALC_INPUTS.map((b) => {
					const out = attempt(() => run(a as never, b as never));
					return {
						a: inputOf(a),
						b: inputOf(b),
						...("out" in out ? { out: num(out.out) } : out),
					};
				}),
			),
		})),
	};
}

export function bookVectorFiles(): Record<string, unknown> {
	return {
		"book.json": bookVectors(),
		"trades.json": tradesVectors(),
		"display.json": displayVectors(),
	};
}
