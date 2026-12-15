mod account;
mod book;
mod chart;
mod favorites;
mod feeds;
mod format;
mod hl;
mod markets;
mod positions;
mod selector;
mod shell;
mod store;
mod theme;
mod trade;
mod trades;
mod user;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::*;

use crate::account::{Account, InfoAgentCheck, keystore};
use crate::hl::{Connection, Hyperliquid};
use crate::markets::Markets;
use crate::shell::Shell;
use crate::store::{SelectedMarket, Store};
use crate::trade::HlExchange;

/// `HT_DATA_DIR` wins. The `verify` profile (set by `scripts/drive.sh`) starts from a fresh dir on
/// every launch so scenarios do not inherit each other's picks.
fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HT_DATA_DIR") {
        return dir.into();
    }
    match std::env::var("HT_PROFILE").as_deref() {
        Ok("verify") => {
            std::env::temp_dir().join(format!("hypeterminal-verify-{}", std::process::id()))
        }
        _ => dirs::data_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(ht_core::APP_NAME),
    }
}

fn main() {
    let store = Store::in_dir(&data_dir());
    let network = store.load().network();
    let hyperliquid = Hyperliquid::start(network);
    let check = Arc::new(InfoAgentCheck {
        runtime: hyperliquid.runtime.clone(),
        info: hyperliquid.info.clone(),
    });
    let exchange = Arc::new(HlExchange::new(hyperliquid.runtime.clone(), network));
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            shell::bind_keys(cx);
            shell::install_app_menu(cx);
            let markets = cx.new(|cx| Markets::new(hyperliquid.market_updates(), cx));
            let connection = cx.new(|cx| Connection::new(hyperliquid.ws.watch_state(), cx));
            let keys = keystore::for_this_launch();
            let account =
                cx.new(|cx| Account::new(network, store.clone(), keys, check, exchange, cx));
            Account::install(account, cx);
            let selected = cx.new(|_| SelectedMarket::new(store));
            cx.set_global(chart::CandleSource::for_app(&hyperliquid));
            cx.set_global(hyperliquid);
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| Shell::new(markets, selected, connection, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
