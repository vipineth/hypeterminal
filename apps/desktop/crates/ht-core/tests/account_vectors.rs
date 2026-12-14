//! Parity with the web app's account math: `fixtures/vectors/account-{state,math,trade}.json`
//! are the TS functions run by `scripts/gen-vectors.sh` over the captured account fixtures, a
//! grid of synthetic accounts and input grids. Every output must match.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ht_core::account::big::js_number_string;
use ht_core::account::*;
use ht_core::market::{
    MarketModel, MetaPayloads, QuoteToken, parse_markets, parse_outcome_coin, parse_outcome_event,
};
use ht_core::order_format::{Side, TpSl};
use ht_core::wire::OutcomeMeta;
use ht_core::wire_account::{
    ActiveAssetData, ClearinghouseState, FrontendOpenOrder, SettledOutcome, SpotClearinghouseState,
    WebData3UserState,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn desktop() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo() -> PathBuf {
    desktop().join("../..")
}

fn read_json(path: &Path) -> Value {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn vectors(file: &str) -> Value {
    read_json(&desktop().join("fixtures/vectors").join(file))
}

fn from<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|err| panic!("{err}: {value}"))
}

fn str_of(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a string: {value}"))
}

fn model(vectors: &Value) -> MarketModel {
    let paths = &vectors["model"];
    let mut payloads: MetaPayloads = from(&read_json(&repo().join(str_of(&paths["meta"]))));
    payloads.outcome_meta = Some(from(&read_json(
        &repo().join(str_of(&paths["outcomeMeta"])),
    )));
    parse_markets(&payloads)
}

fn outcome_infos(vectors: &Value) -> OutcomeInfos {
    let holdings = read_json(&repo().join(str_of(&vectors["outcomeInfos"])));
    let meta: OutcomeMeta = from(&holdings["outcomeMeta"]);
    let settled: Vec<SettledOutcome> = from(&holdings["settledOutcomes"]);
    with_settled_outcomes(index_outcome_meta(&meta), &settled)
}

/// `null` and a missing key mean the same; JSON numbers compare by value.
fn normalize(value: Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, normalize(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(normalize).collect()),
        Value::Number(n) => json!(n.as_f64().unwrap()),
        other => other,
    }
}

struct Checker {
    equal: usize,
}

impl Checker {
    fn eq(&mut self, label: impl std::fmt::Display, actual: impl Serialize, expected: &Value) {
        let actual = normalize(serde_json::to_value(actual).unwrap());
        assert_eq!(actual, normalize(expected.clone()), "{label}");
        self.equal += 1;
    }
}

/// A JS number as the generator's `num` writes it.
fn num(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "-0".into()
    } else {
        js_number_string(n)
    }
}

fn parse_num(text: &Value) -> f64 {
    match str_of(text) {
        "NaN" => f64::NAN,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        other => other.parse().unwrap(),
    }
}

/// `{ ok }` or `{ throws: true }`, as the generator's `outcome` records it.
fn outcome<T: Serialize, E>(result: Result<T, E>) -> Value {
    match result {
        Ok(value) => json!({ "ok": value }),
        Err(_) => json!({ "throws": true }),
    }
}

fn side(value: &Value) -> Side {
    match str_of(value) {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        other => panic!("side {other}"),
    }
}

fn mode(value: &Value) -> AccountMode {
    match str_of(&value["kind"]) {
        "standard" => AccountMode::Standard {
            raw: if value["raw"] == "disabled" {
                StandardRaw::Disabled
            } else {
                StandardRaw::Default
            },
        },
        "unified" => AccountMode::Unified,
        "portfolio" => AccountMode::Portfolio,
        "legacyDexAbstraction" => AccountMode::LegacyDexAbstraction,
        "unknown" => AccountMode::Unknown {
            raw: str_of(&value["raw"]).into(),
        },
        other => panic!("mode {other}"),
    }
}

fn venue(value: &Value) -> Venue {
    match str_of(&value["kind"]) {
        "spot" => Venue::Spot,
        _ => Venue::dex(str_of(&value["dex"])),
    }
}

fn route(value: &Value) -> VenueRoute {
    VenueRoute {
        from: venue(&value["from"]),
        to: venue(&value["to"]),
    }
}

fn token(value: &Value) -> QuoteToken {
    QuoteToken {
        name: str_of(&value["name"]).into(),
        display_name: str_of(&value["displayName"]).into(),
        token_id: value["tokenId"].as_str().map(str::to_owned),
    }
}

fn limit(value: &Value) -> TransferLimit {
    match str_of(&value["status"]) {
        "pending" => TransferLimit::Pending,
        "unverifiedTransferLimit" => TransferLimit::UnverifiedTransferLimit,
        _ => TransferLimit::Ready {
            amount: str_of(&value["amount"]).into(),
        },
    }
}

fn quote(value: &Value) -> QuoteCheck {
    match str_of(&value["status"]) {
        "live" => QuoteCheck::Live(from::<ActiveAssetData>(&value["quote"])),
        "waiting" => QuoteCheck::Waiting,
        _ => QuoteCheck::Unavailable,
    }
}

fn held(value: &Value) -> HeldOutcomes {
    HeldOutcomes {
        active: from(&value["active"]),
        settled: from(&value["settled"]),
    }
}

/// The generator's `accountOf`: fixture streams, inline streams, and replaced dex ledgers.
fn account(input: &Value) -> AccountState {
    match str_of(&input["status"]) {
        "loading" => return AccountState::Loading,
        "error" => return AccountState::Error,
        _ => {}
    }
    let captured = input["fixture"]
        .as_str()
        .map(|path| read_json(&repo().join(path)));
    let pick = |key: &str| {
        let inline = &input[key];
        if inline.is_null() {
            captured.as_ref().map(|captured| captured[key].clone())
        } else {
            Some(inline.clone())
        }
    };
    let replace: Vec<(String, ClearinghouseState)> = if input["replace"].is_null() {
        Vec::new()
    } else {
        from(&input["replace"])
    };
    let states: Vec<(String, ClearinghouseState)> = pick("clearinghouseStates")
        .filter(|states| !states.is_null())
        .map_or_else(Vec::new, |states| from(&states));
    let states = states
        .into_iter()
        .map(|(dex, state)| {
            let replaced = replace.iter().rev().find(|(name, _)| *name == dex);
            let state = replaced.map_or(state, |(_, state)| state.clone());
            (dex, state)
        })
        .collect();
    let spot: SpotClearinghouseState =
        pick("spot").map_or_else(|| from(&json!({ "balances": [] })), |spot| from(&spot));
    AccountState::Ready(build_account_state(AccountStreams {
        user: pick("user")
            .and_then(|user| user.as_str().map(str::to_owned))
            .unwrap_or_else(|| "0x00000000000000000000000000000000000000a1".into()),
        mode: if input["mode"].is_null() {
            AccountMode::Standard {
                raw: StandardRaw::Default,
            }
        } else {
            mode(&input["mode"])
        },
        spot_current: input["spotCurrent"].as_bool().unwrap_or(true),
        perp_current: input["perpCurrent"].as_bool().unwrap_or(true),
        clearinghouse_states: states,
        spot,
    }))
}

fn main_transfer(value: &Value) -> MainTransfer {
    match str_of(value) {
        "perpToSpot" => MainTransfer::PerpToSpot,
        "spotToPerp" => MainTransfer::SpotToPerp,
        _ => MainTransfer::Withdraw,
    }
}

#[test]
fn account_fixtures_decode() {
    let dir = repo().join("apps/terminal/src/domain/trade/__fixtures__/account");
    let mut decoded = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let fixture = read_json(&entry.unwrap().path());
        let _: Vec<(String, ClearinghouseState)> = from(&fixture["clearinghouseStates"]);
        let _: SpotClearinghouseState = from(&fixture["spot"]);
        let _: WebData3UserState = from(&fixture["webData3UserState"]);
        for quote in fixture["activeAssetData"].as_object().unwrap().values() {
            let _: ActiveAssetData = from(quote);
        }
        decoded += 1;
    }
    let holdings = read_json(
        &repo().join("apps/terminal/src/domain/trade/__fixtures__/outcomes/mainnet-0x3bf3.json"),
    );
    let _: SpotClearinghouseState = from(&holdings["spot"]);
    let _: OutcomeMeta = from(&holdings["outcomeMeta"]);
    let _: Vec<SettledOutcome> = from(&holdings["settledOutcomes"]);
    assert_eq!(decoded, 5, "every account fixture decodes");
}

#[test]
fn account_state_matches_typescript() {
    let vectors = vectors("account-state.json");
    let model = model(&vectors);
    let infos = outcome_infos(&vectors);
    let market = |name: &Value| {
        model
            .market(str_of(name))
            .unwrap_or_else(|| panic!("no market {name}"))
    };
    let cases = vectors["cases"].as_array().unwrap();
    assert!(
        cases.len() >= 60,
        "expected every case, got {}",
        cases.len()
    );
    let mut check = Checker { equal: 0 };
    let mut seen = HashSet::new();
    let mut fund_plans = 0;

    for case in cases {
        let name = str_of(&case["name"]);
        let account = account(&case["input"]);
        let ready = match &account {
            AccountState::Ready(ready) => Some(ready),
            _ => None,
        };

        for entry in case["spotAvailable"].as_array().unwrap() {
            let token = str_of(&entry["token"]);
            let out = get_spot_available(ready.unwrap(), token);
            check.eq(format!("{name}: spotAvailable {token}"), out, &entry["out"]);
        }
        for entry in case["collateralSource"].as_array().unwrap() {
            let out = get_collateral_source(ready.unwrap(), market(&entry["market"]));
            check.eq(
                format!("{name}: source {}", entry["market"]),
                out,
                &entry["out"],
            );
        }
        for entry in case["collateral"].as_array().unwrap() {
            let label = format!(
                "{name}: collateral {} {} {}",
                entry["market"], entry["side"], entry["quote"]
            );
            let out = get_trade_collateral(
                &account,
                market(&entry["market"]),
                side(&entry["side"]),
                &quote(&entry["quote"]),
            );
            check.eq(&label, &out, &entry["out"]);
            if let Collateral::Ready {
                source, shortfall, ..
            } = &out
            {
                let kind = |value: Value| value["kind"].to_string();
                seen.insert(format!(
                    "source {}",
                    kind(serde_json::to_value(source).unwrap())
                ));
                if let Some(shortfall) = shortfall {
                    seen.insert(format!(
                        "shortfall {}",
                        kind(serde_json::to_value(shortfall).unwrap())
                    ));
                }
            }
            let shortfall = match &out {
                Collateral::Ready { shortfall, .. } => shortfall.as_ref(),
                _ => None,
            };
            check.eq(
                format!("{label} locks"),
                locks_order_entry(shortfall),
                &entry["locks"],
            );
            if let Some(plans) = entry["fundPlans"].as_array() {
                let Some(Shortfall::DexEmpty(empty)) = shortfall else {
                    panic!("{label}: TS planned funding for a non-empty dex");
                };
                for plan in plans {
                    let need = parse_num(&plan["need"]);
                    let decimals = plan["decimals"].as_u64().unwrap() as u32;
                    let out = outcome(get_fund_dex_plan(empty, need, decimals));
                    check.eq(format!("{label} fund {need} {decimals}"), out, &plan["out"]);
                    fund_plans += 1;
                }
            } else {
                assert!(
                    !matches!(shortfall, Some(Shortfall::DexEmpty(_))),
                    "{label}: no TS plan"
                );
            }
        }
        for entry in case["transferLimits"].as_array().unwrap() {
            let out = get_transfer_limit(&account, main_transfer(&entry["route"]));
            check.eq(
                format!("{name}: transfer {}", entry["route"]),
                out,
                &entry["out"],
            );
        }
        for entry in case["spendLimits"].as_array().unwrap() {
            let place = if entry["place"] == "perp" {
                SpendPlace::Perp
            } else {
                SpendPlace::Spot
            };
            let out = get_spend_limit(&account, place, str_of(&entry["token"]));
            check.eq(
                format!("{name}: spend {} {}", entry["place"], entry["token"]),
                out,
                &entry["out"],
            );
        }
        let spendable = ready.map(get_spendable_spot_tokens);
        check.eq(format!("{name}: spendable"), spendable, &case["spendable"]);
        check.eq(
            format!("{name}: held"),
            get_held_outcomes(&account),
            &case["held"],
        );
        for entry in case["balances"].as_array().unwrap() {
            let with_outcomes = entry["withOutcomes"] == true;
            let out = get_balances(
                &account,
                model.dexes(),
                entry["dexesLoading"] == true,
                entry["hideSmall"] == true,
                with_outcomes.then_some(&infos),
            );
            let label = format!(
                "{name}: balances loading={} hideSmall={} outcomes={with_outcomes}",
                entry["dexesLoading"], entry["hideSmall"]
            );
            check.eq(label, out, &entry["out"]);
        }
        for entry in case["summary"].as_array().unwrap() {
            let selected = (!entry["market"].is_null()).then(|| market(&entry["market"]));
            let out = get_account_summary(&account, selected);
            check.eq(
                format!("{name}: summary {}", entry["market"]),
                out,
                &entry["out"],
            );
        }
        for entry in case["venueLimits"].as_array().unwrap() {
            let token_name = str_of(&entry["token"]);
            let token =
                token(&json!({ "name": token_name, "displayName": token_name, "tokenId": null }));
            let out = get_venue_limit(&account, &venue(&entry["venue"]), &token);
            check.eq(
                format!("{name}: venue limit {} {token_name}", entry["venue"]),
                out,
                &entry["out"],
            );
        }
        for entry in case["transferVenues"].as_array().unwrap() {
            let tradable: HashSet<String> = from(&entry["tradable"]);
            let out =
                get_transfer_venues(&account, model.dexes(), &tradable, &route(&entry["route"]));
            check.eq(
                format!("{name}: venues {} {:?}", entry["route"], tradable),
                out,
                &entry["out"],
            );
        }
        let caps: Vec<Value> = ready
            .map(|ready| {
                ready
                    .dexes()
                    .iter()
                    .map(|(dex, state)| json!({ "dex": dex, "out": get_dex_withdraw_cap(state) }))
                    .collect()
            })
            .unwrap_or_default();
        check.eq(
            format!("{name}: withdraw caps"),
            caps,
            &case["withdrawCaps"],
        );
    }

    for kind in [
        "source \"dex\"",
        "source \"mainVia\"",
        "source \"spot\"",
        "source \"exchangeOnly\"",
        "shortfall \"dexEmpty\"",
        "shortfall \"inUse\"",
        "shortfall \"noFunds\"",
    ] {
        assert!(seen.contains(kind), "no collateral case reaches {kind}");
    }
    assert!(fund_plans > 100, "only {fund_plans} fund plans compared");

    // The TS parses `hold` strictly and throws; Rust reads it like every other amount.
    for entry in vectors["malformedHold"].as_array().unwrap() {
        assert_eq!(
            entry["out"],
            json!({ "throws": true }),
            "TS on hold {}",
            entry["hold"]
        );
    }

    assert!(check.equal > 10_000, "only {} values compared", check.equal);
    println!(
        "account-state vectors: {} cases, {} values equal",
        cases.len(),
        check.equal
    );
}

#[test]
fn account_math_matches_typescript() {
    let vectors = vectors("account-math.json");
    let model = model(&vectors);
    let infos = outcome_infos(&vectors);
    let mut check = Checker { equal: 0 };

    for entry in vectors["modes"].as_array().unwrap() {
        let out = parse_account_mode(entry["abstraction"].as_str(), entry["legacy"].as_bool());
        check.eq(
            format!("mode {} {}", entry["abstraction"], entry["legacy"]),
            out,
            &entry["out"],
        );
    }

    let transfer = &vectors["transfer"];
    for entry in transfer["venues"].as_array().unwrap() {
        let v = venue(&entry["venue"]);
        check.eq(
            format!("wire {}", entry["venue"]),
            v.wire_dex(),
            &entry["wire"],
        );
        check.eq(
            format!("builder {}", entry["venue"]),
            v.is_builder(),
            &entry["builder"],
        );
    }
    for entry in transfer["same"].as_array().unwrap() {
        let out = venue(&entry["from"]).same(&venue(&entry["to"]));
        check.eq(format!("same {entry}"), out, &entry["out"]);
    }
    let usdc = token(
        &json!({ "name": "USDC", "displayName": "USDC", "tokenId": "0x6d1e7cde53ba9467b783cb7c530ce054" }),
    );
    for entry in transfer["routeTokens"].as_array().unwrap() {
        let out = get_route_token(&route(&entry["route"]), model.dexes(), &usdc);
        check.eq(
            format!("route token {}", entry["route"]),
            out,
            &entry["out"],
        );
    }
    for entry in transfer["sendAssets"].as_array().unwrap() {
        let out = build_send_asset(
            "0x00000000000000000000000000000000000000a1",
            &route(&entry["route"]),
            &token(&entry["token"]),
            "12.5",
        );
        check.eq(
            format!("send {} {}", entry["route"], entry["token"]),
            out,
            &entry["out"],
        );
    }
    let mut tradable: Vec<String> = get_tradable_dexes(model.listed()).into_iter().collect();
    tradable.sort();
    check.eq("tradable dexes", tradable, &transfer["tradableDexes"]);
    for entry in transfer["fundingNeeds"].as_array().unwrap() {
        let order = &entry["order"];
        let legs = order["legs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|leg| FundingLeg {
                side: side(&leg["side"]),
                size: str_of(&leg["size"]).into(),
                price: str_of(&leg["price"]).into(),
            })
            .collect();
        let out = get_funding_need(&FundingOrder {
            legs,
            mark_px: str_of(&order["markPx"]).into(),
            leverage: parse_num(&order["leverage"]),
            fee_rate: parse_num(&order["feeRate"]),
        });
        check.eq(
            format!("funding need {order}"),
            outcome(out.map(num)),
            &entry["out"],
        );
    }

    let balances = &vectors["balances"];
    for entry in balances["spendChecks"].as_array().unwrap() {
        let out = is_within_spend_limit(str_of(&entry["amount"]), &limit(&entry["limit"]));
        check.eq(format!("spend check {entry}"), out, &entry["out"]);
    }
    for entry in balances["decimals"].as_array().unwrap() {
        let kind = match str_of(&entry["type"]) {
            "perp" => BalanceKind::Perp,
            "spot" => BalanceKind::Spot,
            _ => BalanceKind::Outcome(OutcomeHolding {
                label: String::new(),
                side: None,
                context: None,
                time: None,
                settled: false,
            }),
        };
        let row = BalanceRow {
            key: String::new(),
            asset: String::new(),
            dex_label: None,
            available: None,
            in_order: String::new(),
            total: String::new(),
            usd_value: String::new(),
            entry_ntl: String::new(),
            transfer: None,
            can_send: false,
            kind,
        };
        let decimals = entry["tokenDecimals"].as_u64().map(|d| d as u32);
        check.eq(
            format!("decimals {entry}"),
            get_balance_decimals(&row, decimals),
            &entry["out"],
        );
    }
    for entry in balances["unlisted"].as_array().unwrap() {
        let meta = (entry["withMeta"] == true).then_some(&infos);
        let out = get_unlisted_outcomes(&held(&entry["held"]), meta);
        check.eq(format!("unlisted {entry}"), out, &entry["out"]);
    }
    for entry in balances["settledLookups"].as_array().unwrap() {
        let unlisted: Vec<u64> = from(&entry["unlisted"]);
        let checked: Vec<bool> = from(&entry["checked"]);
        let out = get_settled_lookups(&held(&entry["held"]), &unlisted, &checked);
        check.eq(format!("settled lookups {entry}"), out, &entry["out"]);
    }

    assert!(check.equal > 500, "only {} values compared", check.equal);
    println!("account-math vectors: {} values equal", check.equal);
}

#[test]
fn trade_math_matches_typescript() {
    let vectors = vectors("account-trade.json");
    let model = model(&vectors);
    let infos = outcome_infos(&vectors);
    let mut check = Checker { equal: 0 };

    let tpsl = &vectors["tpsl"];
    for entry in tpsl["prices"].as_array().unwrap() {
        let (reference, percent) = (str_of(&entry["reference"]), str_of(&entry["percent"]));
        let (side, decimals) = (
            side(&entry["side"]),
            entry["decimals"].as_u64().unwrap() as u32,
        );
        let label = format!("tp/sl {entry}");
        check.eq(
            &label,
            calculate_tp_price(reference, side, percent, decimals),
            &entry["tp"],
        );
        check.eq(
            &label,
            calculate_sl_price(reference, side, percent, decimals),
            &entry["sl"],
        );
    }
    for entry in tpsl["pnl"].as_array().unwrap() {
        let out = calculate_estimated_pnl(
            str_of(&entry["reference"]),
            side(&entry["side"]),
            str_of(&entry["size"]),
            str_of(&entry["target"]),
        );
        check.eq(format!("pnl {entry}"), out.map(num), &entry["out"]);
    }
    for entry in tpsl["triggers"].as_array().unwrap() {
        let tpsl = if entry["tpsl"] == "tp" {
            TpSl::Tp
        } else {
            TpSl::Sl
        };
        let out = check_trigger(
            str_of(&entry["triggerPx"]),
            str_of(&entry["referencePx"]),
            side(&entry["side"]),
            tpsl,
            entry["szDecimals"].as_u64().unwrap() as u32,
        );
        check.eq(format!("trigger {entry}"), outcome(out), &entry["out"]);
    }
    for entry in tpsl["entryReferences"].as_array().unwrap() {
        let out = get_entry_trigger_reference(
            side(&entry["side"]),
            entry["limitPriceInput"].as_str(),
            str_of(&entry["markPx"]),
            entry["szDecimals"].as_u64().unwrap() as u32,
        );
        check.eq(
            format!("entry reference {entry}"),
            outcome(out),
            &entry["out"],
        );
    }
    for entry in tpsl["riskReward"].as_array().unwrap() {
        let out = format_risk_reward_ratio(str_of(&entry["ratio"])).map(|display| {
            json!({
                "risk": num(display.risk),
                "reward": num(display.reward),
                "label": display.label,
                "isFavorable": display.is_favorable,
            })
        });
        check.eq(
            format!("risk reward {}", entry["ratio"]),
            out,
            &entry["out"],
        );
    }

    let metrics = &vectors["metrics"];
    for entry in metrics["orderMetrics"].as_array().unwrap() {
        let out = get_order_metrics(
            parse_num(&entry["sizeValue"]),
            parse_num(&entry["price"]),
            (!entry["leverage"].is_null()).then(|| parse_num(&entry["leverage"])),
            parse_num(&entry["feeRate"]),
        )
        .map(|m| {
            json!({
                "orderValue": num(m.order_value),
                "marginRequired": num(m.margin_required),
                "estimatedFee": num(m.estimated_fee),
            })
        });
        check.eq(
            format!("order metrics {entry}"),
            outcome(out),
            &entry["out"],
        );
    }
    for entry in metrics["liquidation"].as_array().unwrap() {
        let out = get_liquidation_info(
            parse_num(&entry["price"]),
            parse_num(&entry["sizeValue"]),
            (!entry["leverage"].is_null()).then(|| parse_num(&entry["leverage"])),
            side(&entry["side"]),
        )
        .map(|info| json!({ "liqPrice": info.liq_price.map(num), "liqWarning": info.liq_warning }));
        check.eq(format!("liquidation {entry}"), outcome(out), &entry["out"]);
    }

    let open = &vectors["openOrders"];
    let orders: Vec<FrontendOpenOrder> = from(&open["orders"]);
    for (order, entry) in orders.iter().zip(open["perOrder"].as_array().unwrap()) {
        let out = json!({
            "oid": order.oid,
            "takeProfit": is_take_profit_order(order),
            "stop": is_stop_order(order),
            "marketTrigger": is_market_trigger_order(order),
            "closePosition": is_close_position_order(order),
            "value": get_order_value(order).map(num),
            "lineLabel": get_order_line_label(order),
            "typeConfig": get_order_type_config(order),
        });
        check.eq(format!("order {}", order.oid), out, entry);
    }
    check.eq(
        "tp/sl by coin",
        build_tp_sl_orders_by_coin(&orders),
        &open["tpslByCoin"],
    );
    for entry in open["cancels"].as_array().unwrap() {
        let oids: Vec<u64> = from(&entry["oids"]);
        let selected = orders
            .iter()
            .filter(|order| oids.contains(&order.oid))
            .map(|order| (order.coin.as_str(), order.oid));
        check.eq(
            format!("cancels {oids:?}"),
            get_order_cancels(selected, &model),
            &entry["out"],
        );
    }
    for entry in open["historyStatuses"].as_array().unwrap() {
        let status = str_of(&entry["status"]);
        check.eq(
            format!("history {status}"),
            format_order_history_status(status),
            &entry["label"],
        );
        check.eq(
            format!("history {status}"),
            is_canceled_order_history_status(status),
            &entry["canceled"],
        );
    }

    let labels = &vectors["outcomeLabels"];
    for entry in labels["times"].as_array().unwrap() {
        let out = parse_outcome_time(Some(str_of(&entry["value"])));
        check.eq(format!("time {}", entry["value"]), out, &entry["out"]);
    }
    let mut kinds = HashSet::new();
    let edge_meta: OutcomeMeta = from(&labels["edgeMeta"]);
    let label_sets = labels["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|fixture| {
            let meta: OutcomeMeta = from(&read_json(&repo().join(str_of(&fixture["fixture"]))));
            (fixture["fixture"].to_string(), meta, &fixture["labels"])
        })
        .chain([("edge meta".to_owned(), edge_meta, &labels["edgeLabels"])]);
    for (source, meta, cases) in label_sets {
        let meta_infos = index_outcome_meta(&meta);
        for entry in cases.as_array().unwrap() {
            let coin = str_of(&entry["coin"]);
            let parsed = parse_outcome_coin(coin);
            let info = parsed.and_then(|parsed| meta_infos.get(&parsed.outcome()));
            if let Some(info) = info {
                let question = info
                    .question
                    .as_ref()
                    .map(|q| parse_outcome_event(&q.name, &q.description, None));
                let event =
                    parse_outcome_event(&info.spec.name, &info.spec.description, question.as_ref());
                for event in [Some(event), question].into_iter().flatten() {
                    kinds.insert(serde_json::to_value(&event).unwrap()["kind"].to_string());
                }
            }
            let out = parsed.and_then(|parsed| get_outcome_label(parsed, info));
            check.eq(format!("label {coin} in {source}"), out, &entry["out"]);
        }
    }
    assert_eq!(
        kinds.len(),
        18,
        "every outcome event kind labelled: {kinds:?}"
    );
    for entry in labels["settledInfos"].as_array().unwrap() {
        let coin = str_of(&entry["coin"]);
        let out = parse_outcome_coin(coin)
            .and_then(|parsed| get_outcome_label(parsed, infos.get(&parsed.outcome())));
        check.eq(format!("settled label {coin}"), out, &entry["out"]);
    }

    let numbers = &vectors["numbers"];
    let opt_num = |n: Option<f64>| n.map(num);
    for entry in numbers["values"].as_array().unwrap() {
        let value = str_of(&entry["value"]);
        check.eq(
            format!("toNumber {value:?}"),
            opt_num(to_number(value)),
            &entry["toNumber"],
        );
        check.eq(
            format!("toNumberOrZero {value:?}"),
            num(to_number_or_zero(value)),
            &entry["toNumberOrZero"],
        );
        check.eq(
            format!("isPositive {value:?}"),
            is_positive(value),
            &entry["isPositive"],
        );
        for row in entry["decimals"].as_array().unwrap() {
            let decimals = row["decimals"].as_u64().unwrap() as u32;
            let label = format!("{value:?} at {decimals}");
            check.eq(
                format!("floor {label}"),
                opt_num(floor(value, decimals)),
                &row["floor"],
            );
            check.eq(
                format!("floorToString {label}"),
                outcome(floor_to_string(value, decimals)),
                &row["floorToString"],
            );
            check.eq(
                format!("truncate {label}"),
                truncate_decimals(value, decimals),
                &row["truncate"],
            );
        }
    }
    for entry in numbers["limitInputs"].as_array().unwrap() {
        let out = limit_decimal_input(
            str_of(&entry["input"]),
            entry["maxDecimals"].as_u64().unwrap() as usize,
        );
        check.eq(format!("limit input {entry}"), out, &entry["out"]);
    }
    for entry in numbers["balanceChecks"].as_array().unwrap() {
        let (amount, available) = (str_of(&entry["amount"]), str_of(&entry["available"]));
        check.eq(
            format!("within {entry}"),
            is_amount_within_balance(amount, available),
            &entry["within"],
        );
        check.eq(
            format!("exceeds {entry}"),
            exceeds_balance(amount, available),
            &entry["exceeds"],
        );
    }
    for entry in numbers["avgPrices"].as_array().unwrap() {
        let out = get_avg_price(str_of(&entry["notional"]), str_of(&entry["size"]));
        check.eq(format!("avg price {entry}"), opt_num(out), &entry["out"]);
    }
    for entry in numbers["riskRewards"].as_array().unwrap() {
        let out = get_risk_reward_ratio(entry["tpPnl"].as_f64(), entry["slPnl"].as_f64());
        check.eq(
            format!("risk reward ratio {entry}"),
            opt_num(out),
            &entry["out"],
        );
    }

    assert!(check.equal > 5_000, "only {} values compared", check.equal);
    println!("account-trade vectors: {} values equal", check.equal);
}
