import type { CandleWsEvent } from "@nktkas/hyperliquid";
import { expect, it } from "vitest";
import { candlesToKLineData } from "./candle";

function candle(t: number, n: number, c: string): CandleWsEvent {
	return { s: "BTC", i: "1m", t, T: t + 59_999, n, o: "100", h: "110", l: "90", c, v: String(n) };
}

it("keeps the candle with more trades and includes new minutes received during the history request", () => {
	const history = [candle(60_000, 5, "101"), candle(120_000, 3, "102")];
	const pending = new Map([
		[180_000, candle(180_000, 1, "104")],
		[120_000, candle(120_000, 4, "103")],
		[60_000, candle(60_000, 1, "100")],
	]);

	expect(candlesToKLineData(history, pending)).toMatchObject([
		{ timestamp: 60_000, close: 101 },
		{ timestamp: 120_000, close: 103 },
		{ timestamp: 180_000, close: 104 },
	]);
});
