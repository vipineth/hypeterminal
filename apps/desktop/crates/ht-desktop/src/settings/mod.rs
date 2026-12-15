//! The web's global settings (`global-settings-modal.tsx`, `theme-toggle.tsx`): slippage, order
//! book unit, theme and network. They live in `settings.json` next to the other saved fields.

mod dialog;
mod session;
#[cfg(test)]
mod tests;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_hl::Network;

pub use session::{HlBackend, Workspace};

use crate::store::{Settings, Store, Theme, clamp_slippage};
use crate::theme;

actions!(settings, [OpenSettings]);

/// The menu item's label.
pub const MENU_LABEL: &str = "Settings…";

/// Cmd-, (Ctrl-, elsewhere) and the menu item open settings in the active window.
pub fn init(cx: &mut App) {
    let shortcut = if cfg!(target_os = "macos") {
        "cmd-,"
    } else {
        "ctrl-,"
    };
    cx.bind_keys([KeyBinding::new(shortcut, OpenSettings, None)]);
    // The window's root handles it; this catches the menu item while nothing in a window has
    // focus. The window is busy dispatching, so the dialog opens right after.
    cx.on_action(|_: &OpenSettings, cx| {
        let Some(window) = cx.active_window() else {
            return;
        };
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| open(window, cx)).ok();
        });
    });
}

/// Opens the settings dialog. A second press shows one dialog, not two.
pub fn open(window: &mut Window, cx: &mut App) {
    let Some(preferences) = Preferences::global(cx) else {
        return;
    };
    window.close_all_dialogs(cx);
    let dialog = cx.new(|cx| dialog::SettingsDialog::new(preferences, window, cx));
    window.open_dialog(cx, move |modal, _, _| {
        modal.title("Settings").w(px(400.)).child(dialog.clone())
    });
}

/// The settings every part of the app reads. Setters write through to `settings.json`.
pub struct Preferences {
    /// `None` in tests that do not persist.
    store: Option<Store>,
    settings: Settings,
}

pub struct PreferencesGlobal(pub Entity<Preferences>);

impl Global for PreferencesGlobal {}

impl Preferences {
    pub fn new(store: Store) -> Self {
        Self {
            settings: store.load(),
            store: Some(store),
        }
    }

    /// Defaults, kept in memory only.
    pub fn unsaved() -> Self {
        Self {
            store: None,
            settings: Settings::default(),
        }
    }

    /// Makes `preferences` the app's and shows its theme.
    pub fn install(preferences: Entity<Self>, cx: &mut App) {
        theme::switch(preferences.read(cx).settings.theme(), cx);
        cx.set_global(PreferencesGlobal(preferences));
    }

    pub fn global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<PreferencesGlobal>()
            .map(|global| global.0.clone())
    }

    /// The app's, or unsaved defaults where the app installed none (panel tests).
    pub fn for_app(cx: &mut App) -> Entity<Self> {
        Self::global(cx).unwrap_or_else(|| cx.new(|_| Self::unsaved()))
    }

    /// Typed getters: `slippage_bps()`, `orderbook_in_quote()`, `theme()`, `network()`.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn set_slippage_percent(&mut self, percent: f64, cx: &mut Context<Self>) {
        let percent = slippage_from_input(percent);
        if percent == self.settings.slippage_percent() {
            return;
        }
        self.write(cx, |settings| {
            settings.market_order_slippage_percent = Some(percent)
        });
    }

    pub fn set_orderbook_in_quote(&mut self, quote: bool, cx: &mut Context<Self>) {
        if quote == self.settings.orderbook_in_quote() {
            return;
        }
        self.write(cx, |settings| {
            settings.show_orderbook_in_quote = Some(quote)
        });
    }

    pub fn toggle_orderbook_in_quote(&mut self, cx: &mut Context<Self>) {
        let quote = !self.settings.orderbook_in_quote();
        self.set_orderbook_in_quote(quote, cx);
    }

    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        if theme == self.settings.theme() {
            return;
        }
        self.write(cx, |settings| settings.theme = Some(theme));
        theme::switch(theme, cx);
    }

    /// The `Workspace` sees the change and rebuilds the data layer on the new network.
    pub fn set_network(&mut self, network: Network, cx: &mut Context<Self>) {
        if network == self.settings.network() {
            return;
        }
        let name = match network {
            Network::Mainnet => "mainnet",
            Network::Testnet => "testnet",
        };
        self.write(cx, |settings| settings.network = Some(name.into()));
    }

    /// Edits the file as it is on disk, so fields other parts of the app saved stay.
    fn write(&mut self, cx: &mut Context<Self>, edit: impl Fn(&mut Settings)) {
        edit(&mut self.settings);
        if let Some(store) = &self.store {
            let mut saved = store.load();
            edit(&mut saved);
            store.save(&saved);
        }
        cx.notify();
    }
}

/// Rounded to the web input's two decimals, then clamped to its range.
fn slippage_from_input(percent: f64) -> f64 {
    clamp_slippage((percent * 100.).round() / 100.)
}

/// The network the data layer runs on now. The header's badge reads it.
pub struct RunningNetwork(pub Network);

impl Global for RunningNetwork {}

/// The header's network badge, theme toggle and settings button.
pub struct HeaderControls {
    preferences: Entity<Preferences>,
    _observe: Subscription,
}

impl HeaderControls {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let preferences = Preferences::for_app(cx);
        Self {
            _observe: cx.observe(&preferences, |_, _, cx| cx.notify()),
            preferences,
        }
    }
}

impl Render for HeaderControls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.preferences.read(cx).settings().theme() == Theme::Dark;
        let (icon, label, next) = if dark {
            (IconName::Sun, "Switch to light mode", Theme::Light)
        } else {
            (IconName::Moon, "Switch to dark mode", Theme::Dark)
        };
        let testnet = cx
            .try_global::<RunningNetwork>()
            .is_some_and(|running| running.0 == Network::Testnet);
        let theme = cx.theme();
        let preferences = self.preferences.clone();
        h_flex()
            .gap_1()
            .when(testnet, |row| {
                row.child(
                    div()
                        .id("network-badge")
                        .aria_label("Testnet")
                        .test_support()
                        .px_1p5()
                        .rounded(theme.radius)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.warning)
                        .border_1()
                        .border_color(theme.warning)
                        .child("Testnet"),
                )
            })
            .child(
                Button::new("theme-toggle")
                    .ghost()
                    .small()
                    .icon(icon)
                    .accessibility_label(label)
                    .tooltip(label)
                    .on_click(move |_, _, cx| {
                        preferences.update(cx, |preferences, cx| preferences.set_theme(next, cx))
                    }),
            )
            .child(
                Button::new("settings-button")
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .accessibility_label("Settings")
                    .tooltip("Settings (⌘,)")
                    .on_click(|_, window, cx| open(window, cx)),
            )
    }
}
