//! Pure Hyperliquid domain logic shared by every HypeTerminal desktop surface. No IO.

mod js;
pub mod market;
pub mod order_format;
pub mod signing;
pub mod wire;

pub const APP_NAME: &str = "HypeTerminal";
