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

/// Room for the web chart's ten-pixel label and space between stacked prices.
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

fn label_top(layout: &Layout) -> Pixels {
    // Wide charts leave space beside the OHLC readout. Compact charts stack beneath it.
    layout.candles.top()
        + if layout.width() < 660. {
            px(23.)
        } else {
            px(0.)
        }
}

/// Always keep the position and liquidation labels ahead of open orders. When
/// space runs out, retain the orders nearest the current price and reserve one
/// row for the count. Every in-range order still draws its actual price line.
pub fn labels(layout: &Layout, lines: &[PriceLine], last: f64) -> Vec<(usize, Placed)> {
    let space = layout.candles.bottom() - label_top(layout);
    let capacity = (space.as_f32() / LINE_TAG_HEIGHT).floor() as usize;
    let mut priority: Vec<_> = (0..lines.len()).collect();
    priority.sort_by(|a, b| {
        let first = &lines[*a];
        let second = &lines[*b];
        (first.kind == LineKind::Order)
            .cmp(&(second.kind == LineKind::Order))
            .then_with(|| {
                (first.price - last)
                    .abs()
                    .total_cmp(&(second.price - last).abs())
            })
    });
    // Avoid a fan of long leader lines for a ladder of orders only a pixel
    // apart. Give the two closest orders in a cluster a label. Their other
    // levels are still drawn and included in the overflow count.
    let mut indices = Vec::new();
    let mut orders: Vec<Pixels> = Vec::new();
    for index in priority {
        if indices.len() == capacity {
            break;
        }
        if lines[index].kind == LineKind::Order {
            let y = layout.last_tag_y(lines[index].price);
            if orders
                .iter()
                .filter(|other| (**other - y).abs() < px(LINE_TAG_HEIGHT * 1.5))
                .count()
                >= 2
            {
                continue;
            }
            orders.push(y);
        }
        indices.push(index);
    }
    let overflow = lines.len() > indices.len();
    if overflow {
        indices.truncate(capacity.saturating_sub(1));
    }
    indices.sort_unstable();
    let prices: Vec<_> = indices.iter().map(|index| lines[*index].price).collect();
    indices
        .into_iter()
        .zip(place(layout, &prices, overflow))
        .collect()
}

/// Only labels move. A forward pass separates adjacent prices, then a reverse
/// pass keeps the entire stack inside the pane, preserving price order.
fn place(layout: &Layout, prices: &[f64], overflow: bool) -> Vec<Placed> {
    let tag = px(LINE_TAG_HEIGHT);
    let top = label_top(layout) + tag / 2.;
    let bottom = layout.candles.bottom() - tag / 2. - if overflow { tag } else { px(0.) };
    let mut placed: Vec<_> = prices
        .iter()
        .map(|price| Placed {
            y: layout.y_of(*price),
            edge: if *price > layout.high {
                Some(Edge::Above)
            } else if *price < layout.low {
                Some(Edge::Below)
            } else {
                None
            },
        })
        .collect();
    let mut indices: Vec<_> = (0..prices.len()).collect();
    indices.sort_by(|a, b| prices[*b].total_cmp(&prices[*a]));
    let mut next = top;
    for &index in &indices {
        placed[index].y = placed[index].y.max(next);
        next = placed[index].y + tag;
    }
    next = bottom;
    for &index in indices.iter().rev() {
        placed[index].y = placed[index].y.min(next);
        next = placed[index].y - tag;
    }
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
        let canvas = Bounds::new(point(px(0.), px(0.)), size(px(860.), px(522.)));
        // The candle pane extends from 0 to 400 px, with extra room above for its legend.
        let bars: Vec<_> = (0..200)
            .map(|i| bar(i * 60_000, 100. + (i % 2) as f64))
            .collect();
        Layout::new(canvas, &bars, &Viewport::default())
    }

    #[test]
    fn prices_on_the_pane_map_to_their_y_and_tags_stay_whole() {
        let layout = layout();
        let half = px(LINE_TAG_HEIGHT / 2.);
        let placed = place(&layout, &[100.5, layout.high, layout.low], false);
        assert_eq!(placed[0].edge, None);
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
        let placed = place(&layout, &[high + 0.5, 1e6, low - 0.5, 0.5, 100.5], false);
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
    fn close_prices_keep_their_order_without_covering_each_other() {
        let layout = layout();
        let placed = place(&layout, &[100.5, 100.501], false);
        assert_eq!(placed[1].y, layout.y_of(100.501));
        assert_eq!(placed[0].y - placed[1].y, px(LINE_TAG_HEIGHT));

        // A tag at the bottom price would cross the edge: it stacks above the pinned one.
        let tag = px(LINE_TAG_HEIGHT);
        let placed = place(&layout, &[0.5, layout.low], false);
        assert_eq!(placed[0].y, px(400.) - tag / 2.);
        assert_eq!(placed[1].y, px(400.) - tag / 2. - tag);
        assert_eq!((placed[0].edge, placed[1].edge), (Some(Edge::Below), None));

        // A nearby on-screen order moves clear of the bottom stack too.
        let near = layout.price_at(px(400.) - tag * 1.5);
        let placed = place(&layout, &[0.5, 0.6, near], false);
        assert_eq!(placed[0].y, px(400.) - tag / 2.);
        assert_eq!(placed[1].y, px(400.) - tag / 2. - tag);
        assert_eq!((placed[2].y, placed[2].edge), (px(400.) - tag * 2.5, None));
    }

    #[test]
    fn an_order_ladder_does_not_displace_distant_prices() {
        let layout = layout();
        let lines: Vec<_> = [100.00, 100.01, 100.02, 100.03, 100.04, 100.75]
            .into_iter()
            .map(|price| PriceLine {
                kind: LineKind::Order,
                price,
                buy: true,
                label: "Limit".into(),
                price_text: price.to_string(),
            })
            .collect();
        let visible = labels(&layout, &lines, 100.012);
        assert_eq!(
            visible.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            [1, 2, 5]
        );
        assert_eq!(visible[2].1.y, layout.y_of(100.75));
    }

    #[test]
    fn crowded_charts_keep_the_position_and_the_nearest_orders() {
        let layout = layout();
        let mut lines: Vec<_> = (0..80)
            .map(|i| PriceLine {
                kind: LineKind::Order,
                price: i as f64,
                buy: true,
                label: "Limit".into(),
                price_text: i.to_string(),
            })
            .collect();
        lines[0].kind = LineKind::Position;
        lines[1].kind = LineKind::Liquidation;
        let visible = labels(&layout, &lines, 64.);
        assert_eq!(visible.len(), 4, "two orders in the same offscreen cluster");
        assert!(visible.iter().any(|(i, _)| *i == 63));
        assert_eq!(visible[0].0, 0);
        assert_eq!(visible[1].0, 1);
        assert!(visible.iter().any(|(i, _)| *i == 64));
        assert!(
            visible
                .windows(2)
                .all(|pair| pair[0].1.y - pair[1].1.y >= px(LINE_TAG_HEIGHT))
        );
    }
}
