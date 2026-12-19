//! Parity with the web app: `fixtures/vectors/{book,trades}.json` are `lib/trade/orderbook.ts`,
//! `lib/trade/trades.ts` and the order book panel's row glue, run by `scripts/gen-vectors.sh` over
//! the recorded `l2Book`/`trades` frames in `ht-hl/tests/fixtures` plus a synthetic grid.

use std::path::Path;

use ht_core::book::{
    BookLevel, BookSide, RawBook, RawTrade, TradeSide, aggregate_levels, book_row_text, max_total,
    price_grouping_key, price_grouping_options, process_levels, process_trade, spread_info,
    spread_text, tick_sizes, trade_row_text,
};
use ht_core::display::Locale;
use serde_json::Value;

fn vectors(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/vectors")
        .join(file);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn js_num(value: &Value) -> Option<f64> {
    value.as_str().map(|text| {
        text.parse()
            .unwrap_or_else(|_| panic!("not a JS number: {text}"))
    })
}

#[track_caller]
fn assert_same(rust: Option<f64>, web: &Value, context: &str) {
    let web = js_num(web);
    let same = match (rust, web) {
        (Some(a), Some(b)) => (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits(),
        (None, None) => true,
        _ => false,
    };
    assert!(same, "{context}: web {web:?}, rust {rust:?}");
}

#[track_caller]
fn assert_levels(rust: &[BookLevel], web: &Value, context: &str) {
    let web = web.as_array().unwrap();
    assert_eq!(rust.len(), web.len(), "{context}: level count");
    for (i, (level, expected)) in rust.iter().zip(web).enumerate() {
        let context = format!("{context}[{i}]");
        assert_same(
            Some(level.price),
            &expected["price"],
            &format!("{context}.price"),
        );
        assert_same(
            Some(level.size),
            &expected["size"],
            &format!("{context}.size"),
        );
        assert_same(
            Some(level.total),
            &expected["total"],
            &format!("{context}.total"),
        );
    }
}

fn u8_of(value: &Value) -> u8 {
    u8::try_from(value.as_u64().unwrap()).unwrap()
}

#[test]
fn books_match_web() {
    let vectors = vectors("book.json");
    let books = vectors["books"].as_array().unwrap();
    assert!(books.len() >= 15);
    let mut rows_checked = 0;
    for case in books {
        let name = case["name"].as_str().unwrap();
        let book: RawBook = serde_json::from_value(case["book"].clone()).unwrap();
        let [raw_bids, raw_asks] = &book.levels;

        for view in case["views"].as_array().unwrap() {
            let limit = view["limit"].as_u64().map(|n| n as usize);
            let context = format!("{name} limit {limit:?}");
            let bids = process_levels(raw_bids, limit, false);
            let asks = process_levels(raw_asks, limit, false);
            assert_levels(&bids, &view["bids"], &format!("{context} bids"));
            assert_levels(&asks, &view["asks"], &format!("{context} asks"));
            assert_same(
                Some(max_total(&bids, &asks)),
                &view["maxTotal"],
                &format!("{context} maxTotal"),
            );
            let info = spread_info(&bids, &asks);
            assert_same(info.map(|i| i.mid), &view["spreadInfo"]["mid"], &context);
            assert_same(
                info.map(|i| i.spread),
                &view["spreadInfo"]["spread"],
                &context,
            );
            assert_same(
                info.map(|i| i.spread_pct),
                &view["spreadInfo"]["spreadPct"],
                &context,
            );
        }

        for group in case["rows"].as_array().unwrap() {
            let price_decimals = u8_of(&group["priceDecimals"]);
            let sz_decimals = u8_of(&group["szDecimals"]);
            let quote = group["showInQuote"].as_bool().unwrap();
            let bids = process_levels(raw_bids, None, quote);
            let asks = process_levels(raw_asks, None, quote);
            let max = max_total(&bids, &asks);
            let decimals = if quote { 2 } else { sz_decimals };
            for (levels, side) in [(&bids, "bids"), (&asks, "asks")] {
                let expected = group[side].as_array().unwrap();
                assert_eq!(levels.len(), expected.len());
                for (level, web) in levels.iter().zip(expected) {
                    let row = book_row_text(Locale::EnUs, level, max, price_decimals, decimals);
                    let context = format!(
                        "{name} {side} {group:?}",
                        group = (price_decimals, sz_decimals, quote)
                    );
                    assert_same(Some(row.depth_pct), &web["depthPct"], &context);
                    assert_eq!(row.price, web["price"].as_str().unwrap(), "{context} price");
                    assert_eq!(row.size, web["size"].as_str().unwrap(), "{context} size");
                    assert_eq!(row.total, web["total"].as_str().unwrap(), "{context} total");
                    rows_checked += 1;
                }
            }
        }

        let bids = process_levels(raw_bids, None, false);
        let asks = process_levels(raw_asks, None, false);
        for group in case["aggregated"].as_array().unwrap() {
            let tick = js_num(&group["tick"]).unwrap();
            let context = format!("{name} tick {tick}");
            assert_levels(
                &aggregate_levels(&bids, tick, BookSide::Bid),
                &group["bids"],
                &format!("{context} bids"),
            );
            assert_levels(
                &aggregate_levels(&asks, tick, BookSide::Ask),
                &group["asks"],
                &format!("{context} asks"),
            );
        }

        assert_eq!(
            spread_text(
                Locale::EnUs,
                book.spread.as_deref(),
                case["markPx"].as_str()
            ),
            case["spreadLine"].as_str().unwrap(),
            "{name} spread line"
        );
    }
    assert!(rows_checked > 5000, "only {rows_checked} rows");
}

#[test]
fn price_grouping_matches_web() {
    let vectors = vectors("book.json");
    for case in vectors["grouping"].as_array().unwrap() {
        let mid = js_num(&case["mid"]);
        let options = price_grouping_options(mid);
        let Some(expected) = case["options"].get("out") else {
            assert_eq!(case["options"]["error"], "RangeError");
            assert!(
                options.is_empty(),
                "web throws for {mid:?}, rust {options:?}"
            );
            continue;
        };
        let expected = expected.as_array().unwrap();
        assert_eq!(options.len(), expected.len(), "mid {mid:?}");
        for (option, web) in options.iter().zip(expected) {
            let context = format!("mid {mid:?} {web}");
            assert_eq!(option.key, web["key"].as_str().unwrap(), "{context}");
            assert_eq!(
                u64::from(option.n_sig_figs),
                web["nSigFigs"].as_u64().unwrap(),
                "{context}"
            );
            assert_eq!(
                option.mantissa.map(u64::from),
                web["mantissa"].as_u64(),
                "{context}"
            );
            assert_same(Some(option.tick_size), &web["tickSize"], &context);
            assert_eq!(
                u64::from(option.decimals),
                web["decimals"].as_u64().unwrap(),
                "{context}"
            );
            assert_eq!(option.label, web["label"].as_str().unwrap(), "{context}");
        }
    }
    for case in vectors["groupingKeys"].as_array().unwrap() {
        let selection = &case["selection"];
        let selection = selection["nSigFigs"]
            .as_u64()
            .map(|n| (n as u8, selection["mantissa"].as_u64().map(|m| m as u8)));
        assert_eq!(price_grouping_key(selection), case["key"].as_str().unwrap());
    }
}

#[test]
fn tick_sizes_match_web() {
    let vectors = vectors("book.json");
    for case in vectors["tickSizes"].as_array().unwrap() {
        let price = js_num(&case["price"]);
        let ticks = tick_sizes(price);
        let expected = case["ticks"].as_array().unwrap();
        assert_eq!(ticks.len(), expected.len(), "price {price:?}");
        for (tick, web) in ticks.iter().zip(expected) {
            assert_same(Some(*tick), web, &format!("price {price:?}"));
        }
    }
}

#[test]
fn spread_lines_match_web() {
    let vectors = vectors("book.json");
    for case in vectors["spreadLines"].as_array().unwrap() {
        assert_eq!(
            spread_text(
                Locale::EnUs,
                case["spread"].as_str(),
                case["markPx"].as_str()
            ),
            case["line"].as_str().unwrap(),
            "{case}"
        );
    }
}

#[test]
fn trades_match_web() {
    let vectors = vectors("trades.json");
    let raw: Vec<RawTrade> = serde_json::from_value(vectors["raw"].clone()).unwrap();
    assert!(raw.len() >= 70);
    for zone in vectors["zones"].as_array().unwrap() {
        let expected = zone["processed"].as_array().unwrap();
        assert_eq!(raw.len(), expected.len());
        for (trade, web) in raw.iter().zip(expected) {
            let offset = i32::try_from(web["offsetMinutes"].as_i64().unwrap()).unwrap();
            let processed = process_trade(Locale::EnUs, trade, offset);
            let context = format!("{} {web}", zone["zone"]);
            assert_eq!(processed.id, web["id"].as_str().unwrap(), "{context}");
            assert_eq!(processed.hash, web["hash"].as_str().unwrap(), "{context}");
            assert_eq!(processed.time, web["time"].as_str().unwrap(), "{context}");
            assert_same(Some(processed.price), &web["price"], &context);
            assert_same(Some(processed.size), &web["size"], &context);
            let side = match processed.side {
                TradeSide::Buy => "buy",
                TradeSide::Sell => "sell",
            };
            assert_eq!(side, web["side"].as_str().unwrap(), "{context}");
        }
    }
    let processed: Vec<_> = raw
        .iter()
        .map(|trade| process_trade(Locale::EnUs, trade, 0))
        .collect();
    for group in vectors["rows"].as_array().unwrap() {
        let price_decimals = u8_of(&group["priceDecimals"]);
        let sz_decimals = u8_of(&group["szDecimals"]);
        let quote = group["showInQuote"].as_bool().unwrap();
        for (trade, web) in processed.iter().zip(group["rows"].as_array().unwrap()) {
            let row = trade_row_text(Locale::EnUs, trade, price_decimals, sz_decimals, quote);
            assert_eq!(
                row.price,
                web["price"].as_str().unwrap(),
                "{group:?}",
                group = (price_decimals, sz_decimals, quote)
            );
            assert_eq!(
                row.size,
                web["size"].as_str().unwrap(),
                "{group:?}",
                group = (price_decimals, sz_decimals, quote)
            );
        }
    }
}
