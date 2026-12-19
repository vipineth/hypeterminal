//! The order ticket's submit gate. Port of `apps/terminal/src/lib/errors/stacks/perp-order.ts`
//! and `spot-order.ts`, the validators in `lib/errors/definitions/` they run, `runValidators` in
//! `lib/errors/types.ts`, and the input shapes of `lib/trade/use-order-validation.ts`.
//!
//! Every check reads the flags it is handed (`uses_limit_price`, `scale_order`, ...), never
//! `order_type`, exactly as the TS does. Comparisons keep the TS's direction so NaN inputs fail
//! and pass the same way.

use crate::account::{
    TriggerReferenceSource, TriggerVerdict, check_trigger, get_entry_trigger_reference, is_positive,
};
use crate::big::{js_math_round, js_number_string};
use crate::order_format::{Side, TpSl};
use crate::order_plan::OrderType;

const ORDER_MIN_NOTIONAL_USD: f64 = 10.0;
const SCALE_LEVELS_MIN: f64 = 2.0;
const SCALE_LEVELS_MAX: f64 = 20.0;
const TWAP_MINUTES_MIN: f64 = 5.0;
const TWAP_MINUTES_MAX: f64 = 1440.0;
const TWAP_MIN_NOTIONAL_PER_MINUTE_USD: f64 = 10.0;

#[derive(Debug, Clone, PartialEq)]
pub struct BaseOrderInput {
    pub is_connected: bool,
    pub is_wallet_loading: bool,
    pub available_balance: f64,
    pub collateral_pending: bool,
    pub has_market: bool,
    pub has_asset_index: bool,
    pub needs_agent_approval: bool,
    pub is_ready_to_trade: bool,
    pub price: f64,
    pub size_value: f64,
    pub order_value: f64,
    pub side: Side,
    pub uses_limit_price: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PerpOrderFields {
    pub order_type: OrderType,
    pub is_delisted: bool,
    pub mark_px: f64,
    pub max_size: f64,
    pub uses_trigger_price: bool,
    pub trigger_price_num: Option<f64>,
    pub trigger_price_input: String,
    pub stop_order: bool,
    pub scale_order: bool,
    pub twap_order: bool,
    pub scale_start_price_num: Option<f64>,
    pub scale_end_price_num: Option<f64>,
    pub scale_levels_num: Option<f64>,
    pub twap_minutes_num: Option<f64>,
    pub tp_sl_enabled: bool,
    pub can_use_tp_sl: bool,
    pub tp_price_input: String,
    pub sl_price_input: String,
    pub limit_price_input: String,
    pub live_mark_px: Option<String>,
    pub sz_decimals: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotOrderFields {
    pub base_available: f64,
    pub quote_available: f64,
    pub base_token: String,
    pub quote_token: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OrderFields {
    Perp(PerpOrderFields),
    Spot(SpotOrderFields),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub id: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormValidation {
    /// Failed checks, most urgent first.
    pub errors: Vec<ValidationError>,
    pub can_submit: bool,
    /// The agent key needs approving; every other check is skipped until it is.
    pub needs_approval: bool,
}

impl FormValidation {
    pub fn valid(&self) -> bool {
        self.errors.is_empty() && !self.needs_approval
    }
}

/// `validatePerpOrder` or `validateSpotOrder`, by market kind.
pub fn validate_order(base: &BaseOrderInput, fields: &OrderFields) -> FormValidation {
    if base.needs_agent_approval {
        return FormValidation {
            errors: Vec::new(),
            can_submit: false,
            needs_approval: true,
        };
    }
    let errors = match fields {
        OrderFields::Perp(perp) => run(PERP_RULES, base, perp),
        OrderFields::Spot(spot) => run(SPOT_RULES, base, spot),
    };
    FormValidation {
        can_submit: errors.is_empty(),
        errors,
        needs_approval: false,
    }
}

/// One validator: `check` gives the message when the input fails it.
struct Rule<F> {
    id: &'static str,
    priority: u16,
    check: fn(&BaseOrderInput, &F) -> Option<String>,
}

/// `runValidators`: every failure, stably sorted by priority.
fn run<F>(rules: &[Rule<F>], base: &BaseOrderInput, fields: &F) -> Vec<ValidationError> {
    let mut failed: Vec<(u16, ValidationError)> = rules
        .iter()
        .filter_map(|rule| {
            (rule.check)(base, fields).map(|message| {
                (
                    rule.priority,
                    ValidationError {
                        id: rule.id,
                        message,
                    },
                )
            })
        })
        .collect();
    failed.sort_by_key(|(priority, _)| *priority);
    failed.into_iter().map(|(_, error)| error).collect()
}

/// `getTriggerMessage` (`lib/errors/definitions/tpsl.ts`): why a TP or SL on a `side` position
/// would be refused, or `None` when it would not fire at once.
pub fn trigger_message(
    verdict: TriggerVerdict,
    tpsl: TpSl,
    side: Side,
    source: TriggerReferenceSource,
) -> Option<&'static str> {
    let buy = side == Side::Buy;
    Some(match (verdict, tpsl, source) {
        (TriggerVerdict::Uncrossed, _, _) => return None,
        (TriggerVerdict::Invalid, TpSl::Tp, _) => "Enter a valid TP price",
        (TriggerVerdict::Invalid, TpSl::Sl, _) => "Enter a valid SL price",
        (_, TpSl::Tp, TriggerReferenceSource::Limit) if buy => "TP must be above limit price",
        (_, TpSl::Tp, TriggerReferenceSource::Limit) => "TP must be below limit price",
        (_, TpSl::Sl, TriggerReferenceSource::Limit) if buy => "SL must be below limit price",
        (_, TpSl::Sl, TriggerReferenceSource::Limit) => "SL must be above limit price",
        (_, TpSl::Tp, TriggerReferenceSource::Mark) if buy => "TP must be above mark",
        (_, TpSl::Tp, TriggerReferenceSource::Mark) => "TP must be below mark",
        (_, TpSl::Sl, TriggerReferenceSource::Mark) if buy => "SL must be below mark",
        (_, TpSl::Sl, TriggerReferenceSource::Mark) => "SL must be above mark",
    })
}

fn fail_unless(ok: bool, message: &str) -> Option<String> {
    (!ok).then(|| message.to_owned())
}

/// `isPositive` on a JS number or null: `toBig` refuses non-finite numbers.
fn positive(value: Option<f64>) -> bool {
    value.is_some_and(|n| n.is_finite() && n > 0.0)
}

/// `clampInt(value, min, max)`: a non-finite value clamps to `min`.
fn clamp_int(value: f64, min: f64, max: f64) -> f64 {
    let clamped = if !value.is_finite() || value < min {
        min
    } else if value > max {
        max
    } else {
        value
    };
    js_math_round(clamped)
}

fn opposite(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

// Checks both stacks share.

fn wallet_not_connected<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(base.is_connected, "Not connected")
}

fn wallet_loading<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(!base.is_wallet_loading, "Loading wallet...")
}

fn collateral_pending<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(!base.collateral_pending, "Checking margin…")
}

fn no_balance<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(base.available_balance > 0.0, "No balance")
}

fn no_market<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(base.has_market, "No market")
}

fn market_not_ready<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(base.has_asset_index, "Market not ready")
}

fn signer_not_ready<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(base.is_ready_to_trade, "Signer not ready")
}

fn enter_limit_price<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(
        !base.uses_limit_price || base.price > 0.0,
        "Enter limit price",
    )
}

fn enter_size<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(base.size_value > 0.0, "Enter size")
}

fn min_order_notional<F>(base: &BaseOrderInput, _: &F) -> Option<String> {
    fail_unless(
        base.order_value <= 0.0 || base.order_value >= ORDER_MIN_NOTIONAL_USD,
        "Min order $10",
    )
}

// Perp.

impl PerpOrderFields {
    fn has_tp_sl_input(&self) -> bool {
        self.tp_sl_enabled
            && self.can_use_tp_sl
            && (is_positive(&self.tp_price_input) || is_positive(&self.sl_price_input))
    }

    /// `checkEntryTrigger`. `Err` where the TS throws (a malformed live mark).
    fn entry_trigger(
        &self,
        base: &BaseOrderInput,
        tpsl: TpSl,
    ) -> Option<Result<(TriggerVerdict, TriggerReferenceSource), ()>> {
        let f = self;
        let trigger_px = match tpsl {
            TpSl::Tp => &f.tp_price_input,
            TpSl::Sl => &f.sl_price_input,
        };
        if !f.tp_sl_enabled || !f.can_use_tp_sl || !is_positive(trigger_px) {
            return None;
        }
        let mark = f.live_mark_px.as_deref()?;
        let side = base.side;
        let limit = base
            .uses_limit_price
            .then_some(f.limit_price_input.as_str());
        Some(
            get_entry_trigger_reference(side, limit, mark, f.sz_decimals)
                .and_then(|reference| {
                    check_trigger(trigger_px, &reference.px, side, tpsl, f.sz_decimals)
                        .map(|verdict| (verdict, reference.source))
                })
                .map_err(drop),
        )
    }

    /// The TP or SL validator. A check the TS would throw on fails as an invalid price.
    fn entry_trigger_message(&self, base: &BaseOrderInput, tpsl: TpSl) -> Option<String> {
        let (verdict, source) = match self.entry_trigger(base, tpsl)? {
            Ok((TriggerVerdict::Uncrossed, _)) => return None,
            Ok(found) => found,
            Err(()) => (TriggerVerdict::Invalid, TriggerReferenceSource::Mark),
        };
        trigger_message(verdict, tpsl, base.side, source).map(str::to_owned)
    }

    fn has_trigger_input(&self) -> bool {
        self.uses_trigger_price && is_positive(&self.trigger_price_input)
    }

    /// `checkTriggerOrder`: the entry fires like a TP/SL on the opposite side would close.
    fn trigger_order(&self, base: &BaseOrderInput) -> Option<Result<TriggerVerdict, ()>> {
        if !self.has_trigger_input() {
            return None;
        }
        let mark = self.live_mark_px.as_deref()?;
        let tpsl = if self.stop_order { TpSl::Sl } else { TpSl::Tp };
        Some(
            check_trigger(
                &self.trigger_price_input,
                mark,
                opposite(base.side),
                tpsl,
                self.sz_decimals,
            )
            .map_err(drop),
        )
    }

    fn scale_levels(&self) -> f64 {
        clamp_int(
            js_math_round(self.scale_levels_num.unwrap_or(0.0)),
            0.0,
            SCALE_LEVELS_MAX,
        )
    }

    fn scale_prices(&self) -> Option<(f64, f64)> {
        match (self.scale_start_price_num, self.scale_end_price_num) {
            (start @ Some(s), end @ Some(e)) if positive(start) && positive(end) => Some((s, e)),
            _ => None,
        }
    }

    fn twap_minutes(&self) -> f64 {
        js_math_round(self.twap_minutes_num.unwrap_or(0.0))
    }
}

const PERP_RULES: &[Rule<PerpOrderFields>] = &[
    Rule {
        id: "wallet-not-connected",
        priority: 10,
        check: wallet_not_connected,
    },
    Rule {
        id: "wallet-loading",
        priority: 11,
        check: wallet_loading,
    },
    Rule {
        id: "collateral-pending",
        priority: 29,
        check: collateral_pending,
    },
    Rule {
        id: "no-balance",
        priority: 30,
        check: no_balance,
    },
    Rule {
        id: "no-market",
        priority: 40,
        check: no_market,
    },
    Rule {
        id: "market-not-ready",
        priority: 41,
        check: market_not_ready,
    },
    Rule {
        id: "market-delisted",
        priority: 5,
        check: |_, f| fail_unless(!f.is_delisted, "This market is delisted"),
    },
    Rule {
        id: "signer-not-ready",
        priority: 60,
        check: signer_not_ready,
    },
    Rule {
        id: "no-mark-price",
        priority: 65,
        check: |_, f| {
            fail_unless(
                f.order_type != OrderType::Market || f.mark_px > 0.0,
                "No mark price",
            )
        },
    },
    Rule {
        id: "enter-limit-price",
        priority: 100,
        check: enter_limit_price,
    },
    Rule {
        id: "enter-trigger-price",
        priority: 101,
        check: |_, f| {
            fail_unless(
                !f.uses_trigger_price || positive(f.trigger_price_num),
                "Enter trigger price",
            )
        },
    },
    Rule {
        id: "enter-size",
        priority: 102,
        check: enter_size,
    },
    Rule {
        id: "min-order-notional",
        priority: 103,
        check: min_order_notional,
    },
    Rule {
        id: "exceeds-max-size",
        priority: 104,
        check: |b, f| fail_unless(b.size_value <= f.max_size, "Exceeds max size"),
    },
    Rule {
        id: "enter-tpsl-price",
        priority: 200,
        check: |_, f| {
            fail_unless(
                !f.tp_sl_enabled || !f.can_use_tp_sl || f.has_tp_sl_input(),
                "Enter TP or SL price",
            )
        },
    },
    Rule {
        id: "tpsl-live-mark",
        priority: 201,
        check: |_, f| {
            fail_unless(
                !f.has_tp_sl_input() || f.live_mark_px.is_some(),
                "Waiting for live mark price",
            )
        },
    },
    Rule {
        id: "tp-price-invalid",
        priority: 202,
        check: |b, f| f.entry_trigger_message(b, TpSl::Tp),
    },
    Rule {
        id: "sl-price-invalid",
        priority: 203,
        check: |b, f| f.entry_trigger_message(b, TpSl::Sl),
    },
    Rule {
        id: "trigger-live-mark",
        priority: 300,
        check: |_, f| {
            fail_unless(
                !f.has_trigger_input() || f.live_mark_px.is_some(),
                "Waiting for live mark price",
            )
        },
    },
    Rule {
        id: "trigger-price-crossed",
        priority: 301,
        check: |b, f| {
            let verdict = match f.trigger_order(b)? {
                Ok(TriggerVerdict::Uncrossed) => return None,
                Ok(verdict) => verdict,
                Err(()) => TriggerVerdict::Invalid,
            };
            let buy = b.side == Side::Buy;
            let message = if verdict == TriggerVerdict::Invalid {
                "Enter a valid trigger price"
            } else if f.stop_order {
                if buy {
                    "Stop trigger must be above mark"
                } else {
                    "Stop trigger must be below mark"
                }
            } else if buy {
                "Take profit trigger must be below mark"
            } else {
                "Take profit trigger must be above mark"
            };
            Some(message.into())
        },
    },
    Rule {
        id: "enter-price-range",
        priority: 400,
        check: |_, f| {
            fail_unless(
                !f.scale_order || f.scale_prices().is_some(),
                "Enter price range",
            )
        },
    },
    Rule {
        id: "scale-levels-range",
        priority: 401,
        check: |_, f| {
            let levels = f.scale_levels();
            fail_unless(
                !f.scale_order || (SCALE_LEVELS_MIN..=SCALE_LEVELS_MAX).contains(&levels),
                &format!(
                    "Scale levels must be {}-{}",
                    js_number_string(SCALE_LEVELS_MIN),
                    js_number_string(SCALE_LEVELS_MAX)
                ),
            )
        },
    },
    Rule {
        id: "scale-start-end-differ",
        priority: 402,
        check: |_, f| {
            let differ = match f.scale_prices() {
                Some((start, end)) => start != end,
                None => true,
            };
            fail_unless(!f.scale_order || differ, "Start and end must differ")
        },
    },
    Rule {
        id: "scale-level-min-notional",
        priority: 403,
        check: |b, f| {
            if !f.scale_order {
                return None;
            }
            let levels = f.scale_levels();
            if levels < 2.0 || b.size_value <= 0.0 {
                return None;
            }
            let (start, end) = f.scale_prices()?;
            let lowest = start.min(end);
            let per_level_size = b.size_value / levels;
            fail_unless(
                per_level_size * lowest >= ORDER_MIN_NOTIONAL_USD,
                "Scale level below min notional",
            )
        },
    },
    Rule {
        id: "twap-minutes-range",
        priority: 50,
        check: |_, f| {
            let minutes = f.twap_minutes();
            fail_unless(
                !f.twap_order || (TWAP_MINUTES_MIN..=TWAP_MINUTES_MAX).contains(&minutes),
                &format!(
                    "TWAP minutes must be {}-{}",
                    js_number_string(TWAP_MINUTES_MIN),
                    js_number_string(TWAP_MINUTES_MAX)
                ),
            )
        },
    },
    Rule {
        id: "twap-min-notional",
        priority: 51,
        check: |b, f| {
            if !f.twap_order || b.order_value <= 0.0 {
                return None;
            }
            let minutes = f.twap_minutes();
            if minutes < TWAP_MINUTES_MIN {
                return None;
            }
            let min = minutes * TWAP_MIN_NOTIONAL_PER_MINUTE_USD;
            fail_unless(
                b.order_value >= min,
                &format!(
                    "TWAP order value too small. Min is ${}, which is ${} per minute.",
                    js_number_string(min),
                    js_number_string(TWAP_MIN_NOTIONAL_PER_MINUTE_USD)
                ),
            )
        },
    },
];

// Spot.

const SPOT_RULES: &[Rule<SpotOrderFields>] = &[
    Rule {
        id: "wallet-not-connected",
        priority: 10,
        check: wallet_not_connected,
    },
    Rule {
        id: "wallet-loading",
        priority: 11,
        check: wallet_loading,
    },
    Rule {
        id: "collateral-pending",
        priority: 29,
        check: collateral_pending,
    },
    Rule {
        id: "no-balance",
        priority: 30,
        check: no_balance,
    },
    Rule {
        id: "no-market",
        priority: 40,
        check: no_market,
    },
    Rule {
        id: "market-not-ready",
        priority: 41,
        check: market_not_ready,
    },
    Rule {
        id: "signer-not-ready",
        priority: 60,
        check: signer_not_ready,
    },
    Rule {
        id: "spot-enter-limit-price",
        priority: 100,
        check: enter_limit_price,
    },
    Rule {
        id: "spot-enter-size",
        priority: 101,
        check: enter_size,
    },
    Rule {
        id: "spot-min-order-notional",
        priority: 102,
        check: min_order_notional,
    },
    Rule {
        id: "spot-insufficient-quote",
        priority: 110,
        check: |b, f| {
            if b.side != Side::Buy || b.order_value <= 0.0 {
                return None;
            }
            fail_unless(
                f.quote_available >= b.order_value,
                &format!("Insufficient {} balance", f.quote_token),
            )
        },
    },
    Rule {
        id: "spot-insufficient-base",
        priority: 111,
        check: |b, f| {
            if b.side != Side::Sell || b.size_value <= 0.0 {
                return None;
            }
            fail_unless(
                f.base_available >= b.size_value,
                &format!("Insufficient {} balance", f.base_token),
            )
        },
    },
];
