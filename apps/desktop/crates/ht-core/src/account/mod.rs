//! Read-only account math: ledgers, balances, collateral, transfers, TP/SL and open orders.
//! Ports of `apps/terminal/src/domain/trade/{account-mode,balances,dex-transfer}.ts`,
//! `domain/trade/order/metrics.ts` and `lib/trade/{numbers,tpsl,open-orders,outcome-label}.ts`.
//! Amounts stay strings and every sum, difference and ratio runs through [`big::Big`], which
//! matches big.js digit for digit.

mod balances;
pub use crate::big;
mod metrics;
mod numbers;
mod open_orders;
mod outcome_label;
mod state;
mod tpsl;
mod transfer;

pub use balances::*;
pub use metrics::*;
pub use numbers::*;
pub use open_orders::*;
pub use outcome_label::*;
pub use state::*;
pub use tpsl::*;
pub use transfer::*;
