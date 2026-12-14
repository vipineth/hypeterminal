//! The trades tape: `processTrades` in `apps/terminal/src/lib/trade/trades.ts` and the row glue
//! in `components/trade/orderbook/trades-panel.tsx`.

use serde::Deserialize;

use crate::display::{self, Locale, NumberOpts};

/// One `trades` event entry, the fields the tape reads. Same shape as `ht_hl`'s trade frames.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RawTrade {
    pub coin: String,
    /// `"B"` is a buy (the taker lifted the ask); anything else is a sell.
    pub side: String,
    pub px: String,
    pub sz: String,
    pub time: i64,
    pub hash: String,
    pub tid: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeSide {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessedTrade {
    /// `hash:tid`, the row key.
    pub id: String,
    pub hash: String,
    /// `02:30:45 PM` in the given UTC offset.
    pub time: String,
    pub price: f64,
    pub size: f64,
    pub side: TradeSide,
}

/// `processTrades` for one trade. The web uses the browser's zone; here the caller passes the
/// UTC offset in effect at `trade.time`.
pub fn process_trade(locale: Locale, trade: &RawTrade, utc_offset_minutes: i32) -> ProcessedTrade {
    ProcessedTrade {
        id: format!("{}:{}", trade.hash, trade.tid),
        hash: trade.hash.clone(),
        time: display::format_time_of_day(locale, trade.time, utc_offset_minutes),
        price: crate::js::number(&trade.px),
        size: crate::js::number(&trade.sz),
        side: if trade.side == "B" {
            TradeSide::Buy
        } else {
            TradeSide::Sell
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeRowText {
    pub price: String,
    pub size: String,
}

/// `TradeRow`: price at the market's price decimals; size in base, or `price × size` with 2
/// decimals when the tape shows quote.
pub fn trade_row_text(
    locale: Locale,
    trade: &ProcessedTrade,
    price_decimals: u8,
    sz_decimals: u8,
    show_in_quote: bool,
) -> TradeRowText {
    let size = if show_in_quote {
        display::format_number(
            locale,
            (trade.price * trade.size).into(),
            NumberOpts::decimals(2),
        )
    } else {
        display::format_number(locale, trade.size.into(), NumberOpts::decimals(sz_decimals))
    };
    TradeRowText {
        price: display::format_number(
            locale,
            trade.price.into(),
            NumberOpts::decimals(price_decimals),
        ),
        size,
    }
}
