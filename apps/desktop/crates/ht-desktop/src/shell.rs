//! The window: a header with the selected market and connection.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use ht_hl::ws::ConnectionState;

use crate::format;
use crate::hl::Connection;
use crate::markets::{Load, Markets, pair_name};
use crate::store::{DEFAULT_MARKET, SelectedMarket};
use crate::theme;

pub struct Shell {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    connection: Entity<Connection>,
    _observers: Vec<Subscription>,
}

impl Shell {
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        connection: Entity<Connection>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observers = vec![
            cx.observe(&markets, |this, markets, cx| {
                this.fall_back_from_a_missing_market(&markets, cx);
                cx.notify();
            }),
            cx.observe(&selected, |_, _, cx| cx.notify()),
            cx.observe(&connection, |_, _, cx| cx.notify()),
        ];
        let shell = Self {
            markets,
            selected,
            connection,
            _observers: observers,
        };
        shell.fall_back_from_a_missing_market(&shell.markets, cx);
        shell
    }

    /// A saved market that is gone once markets load (delisted, other network) reverts to the default.
    fn fall_back_from_a_missing_market(&self, markets: &Entity<Markets>, cx: &mut Context<Self>) {
        let markets = markets.read(cx);
        let name = self.selected.read(cx).name();
        if *markets.load() == Load::Ready && markets.market(name).is_none() {
            self.selected
                .update(cx, |selected, cx| selected.select(DEFAULT_MARKET, cx));
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        let markets = self.markets.read(cx);
        let name = self.selected.read(cx).name().clone();
        let market = markets.market(&name);
        let title: SharedString = market
            .map_or(name.to_string(), |market| pair_name(market).to_owned())
            .into();
        let ctx = markets.ctx(&name);
        let price: SharedString = ctx
            .and_then(|ctx| ctx.price())
            .unwrap_or(format::EMPTY)
            .to_owned()
            .into();
        let change = ctx.and_then(|ctx| ctx.change_24h());
        let change_color = match change {
            Some(points) if points < 0.0 => tokens.market_down.hsla(),
            Some(_) => tokens.market_up.hsla(),
            None => theme.muted_foreground,
        };
        let change: SharedString = format::change(change).into();
        let volume = ctx.and_then(|ctx| ctx.day_ntl_vlm.as_deref()?.parse().ok());
        let stats = [
            ("market-volume", "24h Volume", format::usd_compact(volume)),
            (
                "market-oi",
                "Open Interest",
                format::usd_compact(ctx.and_then(|ctx| ctx.oi_usd())),
            ),
            (
                "market-funding",
                "Funding",
                format::funding(ctx.and_then(|ctx| ctx.funding.as_deref())),
            ),
        ];
        let status = match markets.load() {
            Load::Failed(error) => Some(SharedString::from(format!("Markets failed: {error}"))),
            Load::Loading => Some("Loading markets".into()),
            Load::Ready => None,
        };
        let (connection, connection_color) =
            connection_status(self.connection.read(cx).state(), cx);

        h_flex()
            .id("header")
            .h(px(44.))
            .px_3()
            .gap_4()
            .flex_none()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ht_core::APP_NAME),
            )
            .child(
                Button::new("market-button")
                    .outline()
                    .small()
                    .dropdown_caret(true)
                    .label(title.clone())
                    .accessibility_label(title),
            )
            .child(
                div()
                    .id("market-price")
                    .aria_label(price.clone())
                    .test_support()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(price),
            )
            .child(
                div()
                    .id("market-change")
                    .aria_label(change.clone())
                    .test_support()
                    .text_sm()
                    .text_color(change_color)
                    .child(change),
            )
            .children(stats.map(|(id, label, value)| {
                v_flex()
                    .id(id)
                    .aria_label(value.clone())
                    .test_support()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(label),
                    )
                    .child(div().text_xs().child(value))
            }))
            .child(div().flex_1())
            .children(status.map(|status| {
                div()
                    .id("markets-status")
                    .aria_label(status.clone())
                    .test_support()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(status)
            }))
            .child(
                h_flex()
                    .id("connection-status")
                    .aria_label(connection.clone())
                    .test_support()
                    .gap_1p5()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(div().size(px(8.)).rounded_full().bg(connection_color))
                    .child(connection),
            )
    }
}

fn connection_status(state: ConnectionState, cx: &App) -> (SharedString, Hsla) {
    let theme = cx.theme();
    match state {
        ConnectionState::Open => ("Live".into(), theme.success),
        ConnectionState::Connecting => ("Connecting".into(), theme.warning),
        ConnectionState::Backoff { .. } => ("Reconnecting".into(), theme.warning),
        ConnectionState::Cooldown { .. } => ("Offline".into(), theme.danger),
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.header(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::base::Root;
    use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
    use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, Window, px, size};
    use ht_hl::ws::ConnectionState;
    use tokio::sync::{mpsc, watch};

    use super::Shell;
    use crate::hl::Connection;
    use crate::markets::tests::{ctx, fake_model};
    use crate::markets::{Markets, MarketsUpdate};
    use crate::store::{SelectedMarket, Settings, Store};
    use crate::theme;

    const WAIT: Duration = Duration::from_secs(2);

    /// The real shell over a fake market list; no network.
    fn open_shell(cx: &mut TestAppContext, name: &str) -> AnyWindowHandle {
        open_shell_with(cx, name, None)
    }

    fn open_shell_with(
        cx: &mut TestAppContext,
        name: &str,
        saved: Option<&str>,
    ) -> AnyWindowHandle {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx);
        });
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(MarketsUpdate::Model(fake_model())).unwrap();
        tx.send(MarketsUpdate::Ctxs(vec![
            ("BTC".into(), ctx("100000", "95000", "900")),
            ("ETH".into(), ctx("3000", "3100", "500")),
            ("SOL".into(), ctx("150", "150", "700")),
            ("xyz:ETHX".into(), ctx("10", "8", "50")),
            ("@1".into(), ctx("2999", "3000", "20")),
        ]))
        .unwrap();
        let markets = cx.new(|cx| Markets::new(rx, cx));
        let dir =
            std::env::temp_dir().join(format!("ht-desktop-shell-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        if let Some(saved) = saved {
            Store::in_dir(&dir).save(&Settings {
                selected_market: Some(saved.into()),
                ..Settings::default()
            });
        }
        let selected = cx.new(|_| SelectedMarket::new(Store::in_dir(&dir)));
        let (_, state) = watch::channel(ConnectionState::Open);
        let connection = cx.new(|cx| Connection::new(state, cx));
        cx.run_until_parked();
        let window = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
            let shell = cx.new(|cx| Shell::new(markets, selected, connection, window, cx));
            Root::new(shell, window, cx)
        });
        window.into()
    }

    fn header(window: &Window) -> String {
        window.find("market-button").label().unwrap().to_owned()
    }

    #[gpui_kit::test]
    async fn the_header_shows_the_market_and_connection(cx: &mut TestAppContext) {
        let window = open_shell(cx, "header");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(header(window), "BTC-USDC");
            assert_eq!(window.find("market-price").label(), Some("100000"));
            assert_eq!(window.find("market-change").label(), Some("+5.26%"));
            assert_eq!(window.find("market-oi").label(), Some("$1.00M"));
            assert_eq!(window.find("market-volume").label(), Some("$900.00"));
            assert_eq!(window.find("market-funding").label(), Some("+0.0013%"));
            assert_eq!(window.find("connection-status").label(), Some("Live"));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn a_saved_market_is_restored(cx: &mut TestAppContext) {
        let window = open_shell_with(cx, "saved", Some("SOL"));
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(header(window), "SOL-USDC");
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn a_missing_saved_market_falls_back_to_btc(cx: &mut TestAppContext) {
        let window = open_shell_with(cx, "missing", Some("DELISTED"));
        cx.wait_for(window, WAIT, |window, _| header(window) == "BTC-USDC")
            .await;
    }
}
