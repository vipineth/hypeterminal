//! The viewed account's price lines on the chart's market: the position's entry, its liquidation
//! price and each open order, like the web's `use-kline-{position,order}-overlays.ts` and
//! `lib/chart/create-line-overlay.ts`. Read-only.

use gpui_kit::{Pixels, px};
use ht_core::account::get_order_line_label;
use ht_core::display::{
    Locale, NumInput, NumberOpts, SignDisplay, TokenOpts, format_token, format_usd,
};
use ht_core::wire_account::{FrontendOpenOrder, Position};

use super::plot::Layout;

/// A line's tag, tall enough for one line of `text_xs`.
pub const LINE_TAG_HEIGHT: f32 = 16.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Position,
    Liquidation,
    Order,
}

/// One horizontal line at a price, with the tag that names it.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceLine {
    pub kind: LineKind,
    pub price: f64,
    /// Drawn in the up color; else the down color.
    pub buy: bool,
    pub label: String,
    /// The web's `Big(price).toFixed(pricePrecision)`.
    pub price_text: String,
}

impl PriceLine {
    /// The web's `lineAlpha`.
    pub fn line_alpha(&self) -> f32 {
        match self.kind {
            LineKind::Order => 0.35,
            LineKind::Position | LineKind::Liquidation => 0.5,
        }
    }
}

/// The lines for `coin`: the position (matched on the coin, then on the name without its
/// `dex:` prefix, like the web) and the orders on it, trigger orders at their trigger price.
/// The web labels only "Long" or "Short" and the order kind; size and PNL are ours.
pub fn price_lines(
    positions: &[&Position],
    orders: &[FrontendOpenOrder],
    coin: &str,
    sz_decimals: u32,
    price_decimals: u32,
) -> Vec<PriceLine> {
    let short = coin.split_once(':').map_or(coin, |(_, name)| name);
    let position = positions
        .iter()
        .find(|p| p.coin == coin)
        .or_else(|| positions.iter().find(|p| p.coin == short));
    let size = |value: f64| {
        format_token(
            Locale::EnUs,
            NumInput::Num(value),
            TokenOpts {
                number: NumberOpts::decimals(sz_decimals as u8),
                symbol: None,
            },
        )
    };
    let line = |kind, price: f64, buy, label: String| PriceLine {
        kind,
        price,
        buy,
        label,
        price_text: format!("{:.*}", price_decimals as usize, price),
    };
    let mut lines = Vec::new();
    if let Some(p) = position {
        let szi = number(&p.szi);
        let entry = number(&p.entry_px);
        if szi != 0. && entry.is_finite() {
            let long = szi > 0.;
            let pnl = format_usd(
                Locale::EnUs,
                NumInput::Str(&p.unrealized_pnl),
                NumberOpts {
                    sign_display: Some(SignDisplay::ExceptZero),
                    ..NumberOpts::default()
                },
            );
            let side = if long { "Long" } else { "Short" };
            lines.push(line(
                LineKind::Position,
                entry,
                long,
                format!("{side} {} · {pnl}", size(szi.abs())),
            ));
        }
        let liq = p.liquidation_px.as_deref().map_or(f64::NAN, number);
        if szi != 0. && liq > 0. && liq.is_finite() {
            lines.push(line(LineKind::Liquidation, liq, false, "Liq.".into()));
        }
    }
    for order in orders.iter().filter(|order| order.coin == coin) {
        let price = number(if order.is_trigger {
            &order.trigger_px
        } else {
            &order.limit_px
        });
        if !price.is_finite() {
            continue;
        }
        lines.push(line(
            LineKind::Order,
            price,
            order.side == "B",
            format!(
                "{} {}",
                get_order_line_label(order),
                size(number(&order.sz))
            ),
        ));
    }
    lines
}

fn number(text: &str) -> f64 {
    text.parse().unwrap_or(f64::NAN)
}

/// Which way a line off the price range on screen lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Above,
    Below,
}

impl Edge {
    pub fn arrow(self) -> &'static str {
        match self {
            Edge::Above => "↑",
            Edge::Below => "↓",
        }
    }
}

/// Where a line's tag sits: its center, and the edge its price is beyond when the price is off
/// the pane. A line off the pane draws only its tag, pinned to that edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub y: Pixels,
    pub edge: Option<Edge>,
}

/// Places each price's tag on the candle pane, at its price. Tags on the pane may overlap, as on
/// the web; moving them off their lines would misplace them. Tags that would cross an edge (their
/// price off the pane, or within half a tag of its edge) stack against that edge a tag apart, in
/// price order: the highest on top.
pub fn place(layout: &Layout, prices: &[f64]) -> Vec<Placed> {
    let tag = px(LINE_TAG_HEIGHT);
    let (top, bottom) = (layout.candles.top(), layout.candles.bottom());
    let (first, last) = (top + tag / 2., bottom - tag / 2.);
    let ys: Vec<Pixels> = prices.iter().map(|price| layout.y_of(*price)).collect();
    let mut placed: Vec<Placed> = ys
        .iter()
        .map(|y| Placed {
            y: *y,
            edge: if *y < top {
                Some(Edge::Above)
            } else if *y > bottom {
                Some(Edge::Below)
            } else {
                None
            },
        })
        .collect();
    let mut stack = |crosses: &dyn Fn(Pixels) -> bool, at_edge: &dyn Fn(Pixels) -> Pixels| {
        let mut crossing: Vec<usize> = (0..prices.len()).filter(|i| crosses(ys[*i])).collect();
        // Nearest the pane first, so it lands farthest from the edge.
        let from_middle = |i: usize| (ys[i] - (top + bottom) / 2.).abs().as_f32();
        crossing.sort_by(|a, b| from_middle(*a).total_cmp(&from_middle(*b)));
        let count = crossing.len();
        for (k, i) in crossing.into_iter().enumerate() {
            placed[i].y = at_edge(tag * (count - 1 - k) as f32);
        }
    };
    stack(&|y| y < first, &|from_edge| first + from_edge);
    stack(&|y| y > last, &|from_edge| last - from_edge);
    placed
}

#[cfg(test)]
pub mod tests {
    use gpui_kit::{Bounds, point, px, size};
    use ht_core::wire_account::{FrontendOpenOrder, Position};
    use serde_json::json;

    use super::*;
    use crate::chart::series::tests::bar;
    use crate::chart::viewport::Viewport;

    pub fn position(coin: &str, szi: &str, entry: &str, liq: Option<&str>, pnl: &str) -> Position {
        serde_json::from_value(json!({
            "coin": coin, "szi": szi, "entryPx": entry, "positionValue": "0",
            "unrealizedPnl": pnl, "returnOnEquity": "0", "liquidationPx": liq,
            "marginUsed": "0", "maxLeverage": 40,
            "leverage": {"type": "cross", "value": 20},
            "cumFunding": {"allTime": "0", "sinceOpen": "0", "sinceChange": "0"},
        }))
        .unwrap()
    }

    pub fn order(
        coin: &str,
        side: &str,
        sz: &str,
        px: &str,
        kind: &str,
        trigger: Option<&str>,
    ) -> FrontendOpenOrder {
        serde_json::from_value(json!({
            "coin": coin, "side": side, "limitPx": px, "sz": sz, "oid": 1, "timestamp": 0,
            "origSz": sz, "triggerCondition": "N/A", "isTrigger": trigger.is_some(),
            "triggerPx": trigger.unwrap_or("0.0"), "children": [], "isPositionTpsl": false,
            "reduceOnly": trigger.is_some(), "orderType": kind, "tif": null, "cloid": null,
        }))
        .unwrap()
    }

    #[test]
    fn a_position_and_its_orders_make_labelled_lines() {
        let short = position("BTC", "-0.13839", "45564.1", Some("23005436.8"), "57.31835");
        let eth = position("ETH", "2", "1433.19", None, "-3");
        let orders = [
            order("BTC", "B", "0.00914", "45128.0", "Limit", None),
            order("ETH", "B", "1", "1400", "Limit", None),
            order(
                "BTC",
                "B",
                "0.13839",
                "44000",
                "Take Profit Market",
                Some("44100"),
            ),
        ];
        let lines = price_lines(&[&eth, &short], &orders, "BTC", 5, 1);
        let shown: Vec<_> = lines
            .iter()
            .map(|l| (l.kind, l.buy, l.label.as_str(), l.price_text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    LineKind::Position,
                    false,
                    "Short 0.13839 · +$57.32",
                    "45564.1"
                ),
                (LineKind::Liquidation, false, "Liq.", "23005436.8"),
                (LineKind::Order, true, "Limit Buy 0.00914", "45128.0"),
                (LineKind::Order, true, "TP 0.13839", "44100.0"),
            ]
        );
        assert_eq!(lines[0].line_alpha(), 0.5);
        assert_eq!(lines[2].line_alpha(), 0.35);
    }

    #[test]
    fn a_builder_perp_finds_its_position_by_the_short_name_and_no_liq_without_one() {
        let p = position("NVDA", "1", "180", Some("0"), "0");
        let lines = price_lines(&[&p], &[], "xyz:NVDA", 2, 2);
        assert_eq!(lines.len(), 1, "liquidation at 0 is not drawn");
        assert_eq!(lines[0].label, "Long 1.00 · $0.00");
    }

    fn layout() -> Layout {
        let canvas = Bounds::new(point(px(0.), px(0.)), size(px(872.), px(524.)));
        // Prices 100 to 101 over the candle pane, 0..400 px, padded 8% each way.
        let bars: Vec<_> = (0..200)
            .map(|i| bar(i * 60_000, 100. + (i % 2) as f64))
            .collect();
        Layout::new(canvas, &bars, &Viewport::default())
    }

    #[test]
    fn prices_on_the_pane_map_to_their_y_and_tags_stay_whole() {
        let layout = layout();
        let half = px(LINE_TAG_HEIGHT / 2.);
        let placed = place(&layout, &[100.5, layout.high, layout.low]);
        assert_eq!(placed[0].edge, None);
        assert!(
            (placed[0].y - px(200.)).abs() < px(0.01),
            "100.5 sits in the middle of 0..400"
        );
        assert_eq!(placed[0].y, layout.y_of(100.5));
        assert_eq!(
            placed[1],
            Placed {
                y: half,
                edge: None
            },
            "the top price"
        );
        assert_eq!(
            placed[2],
            Placed {
                y: px(400.) - half,
                edge: None
            },
            "the bottom price"
        );
    }

    #[test]
    fn prices_off_the_pane_pin_to_its_edges_in_price_order() {
        let layout = layout();
        let (tag, half) = (px(LINE_TAG_HEIGHT), px(LINE_TAG_HEIGHT / 2.));
        let (high, low) = (layout.high, layout.low);
        let placed = place(&layout, &[high + 0.5, 1e6, low - 0.5, 0.5, 100.5]);
        let above = Some(Edge::Above);
        let below = Some(Edge::Below);
        assert_eq!(
            placed[1],
            Placed {
                y: half,
                edge: above
            },
            "the highest on top"
        );
        assert_eq!(
            placed[0],
            Placed {
                y: half + tag,
                edge: above
            }
        );
        assert_eq!(
            placed[3],
            Placed {
                y: px(400.) - half,
                edge: below
            },
            "the lowest at the bottom"
        );
        assert_eq!(
            placed[2],
            Placed {
                y: px(400.) - half - tag,
                edge: below
            }
        );
        assert_eq!(
            placed[4],
            Placed {
                y: layout.y_of(100.5),
                edge: None
            }
        );
        assert_eq!(Edge::Above.arrow(), "↑");
    }

    #[test]
    fn close_prices_keep_their_tags_on_their_lines() {
        let layout = layout();
        let placed = place(&layout, &[100.5, 100.501]);
        assert_eq!(placed[0].y, layout.y_of(100.5));
        assert_eq!(placed[1].y, layout.y_of(100.501));

        // A tag at the bottom price would cross the edge: it stacks above the pinned one.
        let tag = px(LINE_TAG_HEIGHT);
        let placed = place(&layout, &[0.5, layout.low]);
        assert_eq!(placed[0].y, px(400.) - tag / 2.);
        assert_eq!(placed[1].y, px(400.) - tag / 2. - tag);
        assert_eq!((placed[0].edge, placed[1].edge), (Some(Edge::Below), None));

        // A tag on its line near the bottom keeps it, under the stack; the chart paints the stack
        // over it so an edge tag is never half hidden.
        let near = layout.price_at(px(400.) - tag * 1.5);
        let placed = place(&layout, &[0.5, 0.6, near]);
        assert_eq!(placed[0].y, px(400.) - tag / 2.);
        assert_eq!(placed[1].y, px(400.) - tag / 2. - tag);
        assert_eq!((placed[2].y, placed[2].edge), (layout.y_of(near), None));
    }
}
