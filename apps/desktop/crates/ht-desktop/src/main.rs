mod account;
mod book;
mod chart;
mod favorites;
mod feeds;
mod format;
mod hl;
mod icons;
mod markets;
mod positions;
mod selector;
mod settings;
mod shell;
mod store;
mod theme;
mod trade;
mod trades;
mod user;
mod workspace;

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::*;

use crate::account::keystore;
use crate::settings::{HlBackend, Preferences, Workspace};
use crate::store::Store;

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
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // GPUI selects between faces by weight. A lone variable font renders
            // every weight as Regular on macOS.
            use std::borrow::Cow;
            if let Err(error) = cx.text_system().add_fonts(vec![
                Cow::Borrowed(include_bytes!("../assets/Inter-Regular.ttf")),
                Cow::Borrowed(include_bytes!("../assets/Inter-Medium.ttf")),
                Cow::Borrowed(include_bytes!("../assets/Inter-SemiBold.ttf")),
                Cow::Borrowed(include_bytes!("../assets/Inter-Bold.ttf")),
            ]) {
                eprintln!("Could not load Inter: {error}");
            }
            theme::init(cx);
            shell::bind_keys(cx);
            settings::init(cx);
            shell::install_app_menu(cx);
            let preferences = cx.new(|_| Preferences::new(store.clone()));
            Preferences::install(preferences.clone(), cx);
            let backend = Rc::new(HlBackend::spawn());
            let keys = keystore::for_this_launch();
            let options = WindowOptions {
                window_min_size: Some(size(px(960.), px(600.))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Workspace::new(backend, store, keys, &preferences, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
