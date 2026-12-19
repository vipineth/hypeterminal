//! Pure Hyperliquid domain logic shared by every HypeTerminal desktop surface. No IO.

pub mod account;
pub mod big;
pub mod book;
pub mod display;
mod js;
pub mod link;
pub mod market;
pub mod order_form;
pub mod order_format;
pub mod order_plan;
pub mod order_result;
pub mod signing;
pub mod wire;
pub mod wire_account;

pub const APP_NAME: &str = "HypeTerminal";
