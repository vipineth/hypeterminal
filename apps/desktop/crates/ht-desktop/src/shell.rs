//! The window: a header with the selected market and connection, over the trading panels.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dock::{
    BasePanel, DockArea, DockLayout, DockSkin, Panel, PanelEvent, panel_handle,
};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::market::Market;
use ht_hl::Network;
use ht_hl::ws::ConnectionState;

use crate::account::{AccountButton, AccountGlobal};
use crate::book;
use crate::chart::Chart;
use crate::favorites::{Favorites, FavoritesStrip};
use crate::feeds::{Feeds, HlFeeds};
use crate::format;
use crate::hl::Connection;
use crate::markets::{Load, Markets, pair_name};
use crate::positions;
use crate::selector::{self, MarketSelector, SelectorEvent};
use crate::settings::{self, HeaderControls, OpenSettings};
use crate::store::{DEFAULT_MARKET, SelectedMarket};
use crate::theme;
use crate::trade::panel::OrderEntryPanel;
use crate::trade::{TradeOverlay, Trading};
use crate::user::AccountData;

actions!(shell, [ToggleMarketSelector, Quit]);

pub fn bind_keys(cx: &mut App) {
    let (toggle, quit) = if cfg!(target_os = "macos") {
        ("cmd-k", "cmd-q")
    } else {
        ("ctrl-k", "ctrl-q")
    };
    cx.bind_keys([
        KeyBinding::new(toggle, ToggleMarketSelector, None),
        KeyBinding::new(quit, Quit, None),
    ]);
    selector::bind_keys(cx);
    crate::chart::bind_keys(cx);
}

/// The app menu, and quitting from it, from its shortcut, or by closing the last window.
pub fn install_app_menu(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.set_menus([Menu {
        name: ht_core::APP_NAME.into(),
        items: vec![
            MenuItem::action(settings::MENU_LABEL, OpenSettings),
            MenuItem::separator(),
            MenuItem::action(format!("Quit {}", ht_core::APP_NAME), Quit),
        ],
        disabled: false,
    }]);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

pub struct Shell {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    connection: Entity<Connection>,
    dock: Entity<DockArea>,
    focus: FocusHandle,
    selector: Option<(Entity<MarketSelector>, Subscription)>,
    favorites: Entity<Favorites>,
    favorites_strip: Entity<FavoritesStrip>,
    account: Option<Entity<AccountButton>>,
    /// Order toasts and the mainnet confirmation, over everything.
    trade_overlay: Option<Entity<TradeOverlay>>,
    /// The web's `TestnetBanner`: shown on testnet, so no one mistakes it for real funds.
    testnet: bool,
    controls: Entity<HeaderControls>,
    _observers: Vec<Subscription>,
}

impl Shell {
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        connection: Entity<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        if let Some(feeds) = HlFeeds::from_app(cx) {
            let feeds = std::rc::Rc::new(feeds) as std::rc::Rc<dyn Feeds>;
            markets.update(cx, |markets, cx| {
                markets.follow(selected.clone(), feeds, cx)
            });
        }
        let observers = vec![
            cx.observe(&markets, |this, markets, cx| {
                this.fall_back_from_a_missing_market(&markets, cx);
                cx.notify();
            }),
            cx.observe(&selected, |_, _, cx| cx.notify()),
            cx.observe(&connection, |_, _, cx| cx.notify()),
        ];
        let dock = trading_layout(&markets, &selected, window, cx);
        let store = selected.read(cx).store().clone();
        let favorites = cx.new(|_| Favorites::new(store));
        let favorites_strip = cx.new(|cx| {
            FavoritesStrip::new(favorites.clone(), markets.clone(), selected.clone(), cx)
        });
        let shell = Self {
            markets,
            selected,
            connection,
            dock,
            focus,
            selector: None,
            favorites,
            favorites_strip,
            account: AccountButton::for_header(cx),
            trade_overlay: Trading::for_app(cx)
                .map(|trading| cx.new(|cx| TradeOverlay::new(trading, cx))),
            testnet: cx
                .try_global::<AccountGlobal>()
                .is_some_and(|account| account.0.read(cx).network() == Network::Testnet),
            controls: cx.new(HeaderControls::new),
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

    pub fn open_selector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selector.is_some() {
            return;
        }
        let (markets, selected) = (self.markets.clone(), self.selected.clone());
        let favorites = self.favorites.clone();
        let selector = cx.new(|cx| MarketSelector::new(markets, selected, favorites, window, cx));
        let dismissed = cx.subscribe_in(
            &selector,
            window,
            |this, _, event, window, cx| match event {
                SelectorEvent::Dismissed => this.close_selector(window, cx),
            },
        );
        self.selector = Some((selector, dismissed));
        cx.notify();
    }

    fn close_selector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selector.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_selector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selector.is_some() {
            self.close_selector(window, cx);
        } else {
            self.open_selector(window, cx);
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
        let price: SharedString = format::price(
            ctx.and_then(|ctx| ctx.mark_px.as_deref()),
            market.map_or(2, Market::price_decimals),
        )
        .into();
        let change = ctx.and_then(|ctx| ctx.change_24h());
        let change_color = match change {
            Some(points) if points < 0.0 => tokens.market_down.hsla(),
            Some(_) => tokens.market_up.hsla(),
            None => theme.muted_foreground,
        };
        let change: SharedString = format::change(change).into();
        let volume = ctx.and_then(|ctx| ctx.day_ntl_vlm.as_deref()?.parse().ok());
        let oracle = format::price(
            ctx.and_then(|ctx| ctx.oracle_px.as_deref()),
            market.map_or(2, Market::price_decimals),
        );
        let stats = [
            ("market-oracle", "Oracle", oracle),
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
                    .accessibility_label(title)
                    .tooltip("Markets (⌘K)")
                    .on_click(cx.listener(|this, _, window, cx| this.open_selector(window, cx))),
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
            .child(self.controls.clone())
            .children(self.account.clone())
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
        let selector = self.selector.as_ref().map(|(selector, _)| selector.clone());
        v_flex()
            .id("shell")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ToggleMarketSelector, window, cx| {
                this.toggle_selector(window, cx)
            }))
            .size_full()
            .relative()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(self.testnet, |shell| {
                shell.child(
                    div()
                        .id("testnet-banner")
                        .aria_label("You are on Testnet")
                        .test_support()
                        .flex_none()
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(cx.theme().warning)
                        .text_color(cx.theme().warning_foreground)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .child("You are on Testnet"),
                )
            })
            .child(self.header(cx))
            .child(self.favorites_strip.clone())
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
            .when_some(selector, |shell, selector| {
                shell.child(deferred(
                    div()
                        .absolute()
                        .top(px(40.))
                        .left(px(120.))
                        .occlude()
                        .on_mouse_down_out(
                            cx.listener(|this, _, window, cx| this.close_selector(window, cx)),
                        )
                        .child(selector),
                ))
            })
            .children(self.trade_overlay.clone())
    }
}

/// The web terminal's desktop layout: chart beside the book and trades, account tables under
/// them, order entry on the right.
fn trading_layout(
    markets: &Entity<Markets>,
    selected: &Entity<SelectedMarket>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DockArea> {
    let (area, _) = DockSkin::dock_area("trading", None, window, cx);
    let draft = cx.new(|_| book::OrderEntryDraft::default());
    let (book, trades) = book::panels(markets, selected, &draft, cx);
    let (book, trades) = (panel_handle(book), panel_handle(trades));
    let account = AccountData::for_app(cx);
    let chart = panel_handle(
        cx.new(|cx| Chart::new(markets.clone(), selected.clone(), account.clone(), cx)),
    );
    let trading = Trading::for_app(cx);
    let account_tabs = positions::tabs(&account, markets, selected, trading.as_ref(), window, cx);
    let summary = panel_handle(positions::summary(&account, markets, selected, cx));
    let order_entry = match trading {
        Some(trading) => panel_handle(cx.new(|cx| {
            OrderEntryPanel::for_app(
                markets.clone(),
                selected.clone(),
                account.clone(),
                trading,
                draft.clone(),
                window,
                cx,
            )
        })),
        None => panel_handle(cx.new(|cx| Placeholder::new("order-entry", "Order entry", cx))),
    };
    let layout = DockLayout::h_split()
        .child(
            DockLayout::v_split()
                .child(
                    DockLayout::h_split()
                        .child(DockLayout::tabs().panel_view(chart, cx), None)
                        .child(
                            DockLayout::tabs()
                                .panel_view(book, cx)
                                .panel_view(trades, cx),
                            Some(px(300.)),
                        ),
                    None,
                )
                .child(account_tabs, Some(px(240.))),
            None,
        )
        .child(
            DockLayout::v_split()
                .child(DockLayout::tabs().panel_view(order_entry, cx), None)
                .child(DockLayout::tabs().panel_view(summary, cx), Some(px(330.))),
            Some(px(320.)),
        );
    area.update(cx, |area, cx| area.set_center(layout, window, cx));
    area
}

/// A labeled stand-in until each panel's module lands.
struct Placeholder {
    id: &'static str,
    title: &'static str,
    focus: FocusHandle,
}

impl Placeholder {
    fn new(id: &'static str, title: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            id,
            title,
            focus: cx.focus_handle(),
        }
    }
}

impl BasePanel for Placeholder {
    fn panel_name(&self) -> &'static str {
        self.id
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for Placeholder {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.title
    }
}

impl EventEmitter<PanelEvent> for Placeholder {}

impl Focusable for Placeholder {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(self.id)
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(self.title)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use gpui_kit::base::Root;
    use gpui_kit::test::{TestAppContextExt as _, TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, Window, px, size};
    use ht_hl::ws::ConnectionState;
    use tokio::sync::{mpsc, watch};

    use std::rc::Rc;

    use super::{Shell, bind_keys};
    use crate::feeds::fake::FakeFeeds;
    use crate::feeds::{CtxCoin, Feeds};
    use crate::hl::Connection;
    use crate::markets::tests::{ctx, fake_model};
    use crate::markets::{Markets, MarketsUpdate};
    use crate::store::{SelectedMarket, Settings, Store};
    use crate::theme;

    pub(crate) const WAIT: Duration = Duration::from_secs(2);

    /// The real shell over a fake market list; no network.
    fn open_shell(cx: &mut TestAppContext, name: &str) -> AnyWindowHandle {
        open_shell_with(cx, name, None).window
    }

    pub(crate) struct Opened {
        pub window: AnyWindowHandle,
        /// The market list and every market's context.
        pub feed: mpsc::UnboundedSender<MarketsUpdate>,
        /// The selected market's context stream.
        pub feeds: Rc<FakeFeeds>,
    }

    pub(crate) fn open_shell_with(
        cx: &mut TestAppContext,
        name: &str,
        saved: Option<&str>,
    ) -> Opened {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            bind_keys(cx);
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
        let feeds = Rc::new(FakeFeeds::default());
        markets.update(cx, |markets, cx| {
            markets.follow(selected.clone(), feeds.clone() as Rc<dyn Feeds>, cx)
        });
        let (_, state) = watch::channel(ConnectionState::Open);
        let connection = cx.new(|cx| Connection::new(state, cx));
        cx.run_until_parked();
        let window = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
            let shell = cx.new(|cx| Shell::new(markets, selected, connection, window, cx));
            Root::new(shell, window, cx)
        });
        Opened {
            window: window.into(),
            feed: tx,
            feeds,
        }
    }

    pub(crate) fn header(window: &Window) -> String {
        window.find("market-button").label().unwrap().to_owned()
    }

    pub(crate) fn row_labels(window: &Window) -> Vec<String> {
        window
            .elements()
            .into_iter()
            .filter(|element| {
                element
                    .path()
                    .last()
                    .is_some_and(|id| id.to_string().starts_with("market-row-"))
            })
            .map(|element| element.label().unwrap().to_owned())
            .collect()
    }

    #[gpui_kit::test]
    async fn the_header_shows_the_market_and_connection(cx: &mut TestAppContext) {
        let window = open_shell(cx, "header");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(header(window), "BTC-USDC");
            assert_eq!(window.find("market-price").label(), Some("$100,000"));
            assert_eq!(window.find("market-change").label(), Some("+5.26%"));
            assert_eq!(window.find("market-oi").label(), Some("$1.00M"));
            assert_eq!(window.find("market-volume").label(), Some("$900.00"));
            assert_eq!(window.find("market-funding").label(), Some("+0.0013%"));
            assert_eq!(window.find("connection-status").label(), Some("Live"));
        })
        .unwrap();
    }

    fn price(cx: &mut TestAppContext, window: AnyWindowHandle) -> String {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("market-price").label().unwrap().to_owned()
        })
        .unwrap()
    }

    #[gpui_kit::test]
    async fn a_live_context_frame_updates_the_header_within_one_frame(cx: &mut TestAppContext) {
        let Opened { window, feeds, .. } = open_shell_with(cx, "live", None);
        let live = |feeds: &FakeFeeds, mark: &str| {
            let ctxs = feeds.ctxs.borrow();
            let (coin, sub) = ctxs.last().unwrap();
            assert_eq!(*coin, CtxCoin::Perp("BTC".into()));
            sub.data.send(ctx(mark, "95000", "1000")).unwrap();
        };

        live(&feeds, "101000");
        cx.run_until_parked();
        assert_eq!(
            price(cx, window),
            "$101,000",
            "the first frame shows at once"
        );
        cx.update_window(window, |_, window, _| {
            assert_eq!(window.find("market-oracle").label(), Some("$101,000"));
            assert_eq!(window.find("market-change").label(), Some("+6.32%"));
            assert_eq!(window.find("market-volume").label(), Some("$1.00K"));
        })
        .unwrap();

        live(&feeds, "101001");
        live(&feeds, "101002");
        cx.run_until_parked();
        assert_eq!(
            price(cx, window),
            "$101,000",
            "later frames wait for the next frame"
        );
        cx.executor().advance_clock(crate::markets::FRAME);
        cx.run_until_parked();
        assert_eq!(
            price(cx, window),
            "$101,002",
            "and then only the newest shows"
        );
    }

    #[gpui_kit::test]
    async fn the_live_context_follows_the_selected_market(cx: &mut TestAppContext) {
        let Opened { window, feeds, .. } = open_shell_with(cx, "follow", None);
        cx.update_window(window, |_, window, cx| window.press("cmd-k", cx))
            .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-search").is_some()
        })
        .await;
        cx.update_window(window, |_, window, cx| window.input("purr", cx))
            .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            row_labels(window).first().map(String::as_str) == Some("PURR/USDC")
        })
        .await;
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.wait_for(window, WAIT, |window, _| header(window) == "PURR/USDC")
            .await;
        cx.run_until_parked();
        {
            let ctxs = feeds.ctxs.borrow();
            let coins: Vec<_> = ctxs.iter().map(|(coin, _)| coin.clone()).collect();
            assert_eq!(
                coins,
                [
                    CtxCoin::Perp("BTC".into()),
                    CtxCoin::Spot("PURR/USDC".into())
                ],
                "a spot pair streams by its API name; the server refuses `@0`"
            );
            assert!(ctxs[0].1.is_closed(), "switching away unsubscribes");
            ctxs[1].1.data.send(ctx("3333", "3000", "1")).unwrap();
        }
        cx.run_until_parked();
        assert_eq!(price(cx, window), "$3,333");
    }

    #[gpui_kit::test]
    async fn search_then_enter_selects_a_market(cx: &mut TestAppContext) {
        let window = open_shell(cx, "search");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(header(window), "BTC-USDC");
            window.press("cmd-k", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-search").is_some()
        })
        .await;
        cx.update_window(window, |_, window, cx| {
            assert_eq!(
                row_labels(window).len(),
                6,
                "every tradable market, outcomes excluded"
            );
            window.input("eth", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| row_labels(window).len() == 3)
            .await;
        cx.update_window(window, |_, window, cx| {
            assert_eq!(row_labels(window), ["ETH-USDC", "ETHX-USDC", "UETH/USDC"]);
            window.press("enter", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-selector").is_none() && header(window) == "ETH-USDC"
        })
        .await;
    }

    #[gpui_kit::test]
    async fn arrows_move_the_highlight_and_escape_closes(cx: &mut TestAppContext) {
        let window = open_shell(cx, "escape");
        cx.update_window(window, |_, window, cx| {
            window.click("market-button", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-search").is_some()
        })
        .await;
        cx.update_window(window, |_, window, cx| {
            window.press("down", cx);
            window.press("escape", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-selector").is_none()
        })
        .await;
        cx.update_window(window, |_, window, cx| {
            assert_eq!(header(window), "BTC-USDC", "escape selects nothing");
            window.press("cmd-k", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-search").is_some()
        })
        .await;
        cx.update_window(window, |_, window, cx| {
            window.press("down", cx);
            window.press("enter", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| header(window) == "ETH-USDC")
            .await;
    }

    #[gpui_kit::test]
    async fn the_highlight_follows_its_market_through_live_resorts(cx: &mut TestAppContext) {
        let Opened { window, feed, .. } = open_shell_with(cx, "resort", None);
        cx.update_window(window, |_, window, cx| {
            window.press("cmd-k", cx);
            window.press("down", cx);
        })
        .unwrap();
        // ETH (the second favourite by volume) is highlighted; a volume spike moves it to the top.
        feed.send(MarketsUpdate::Ctxs(vec![(
            "ETH".into(),
            ctx("3000", "3100", "5000"),
        )]))
        .unwrap();
        cx.executor().advance_clock(crate::markets::FRAME);
        cx.wait_for(window, WAIT, |window, _| {
            row_labels(window).first().map(String::as_str) == Some("ETH-USDC")
        })
        .await;
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.wait_for(window, WAIT, |window, _| header(window) == "ETH-USDC")
            .await;
    }

    #[gpui_kit::test]
    async fn scope_tabs_filter_by_kind(cx: &mut TestAppContext) {
        let window = open_shell(cx, "tabs");
        cx.update_window(window, |_, window, cx| window.click("market-button", cx))
            .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("scope-spot").is_some()
        })
        .await;
        cx.update_window(window, |_, window, cx| {
            window.click("scope-spot", cx);
            window.render_frame(cx);
            assert_eq!(row_labels(window), ["UETH/USDC", "PURR/USDC"]);
            window.click("scope-builders-perp", cx);
            window.render_frame(cx);
            assert_eq!(row_labels(window), ["ETHX-USDC"]);
            window.click("scope-perp", cx);
            window.render_frame(cx);
            assert_eq!(
                row_labels(window),
                ["BTC-USDC", "ETH-USDC", "SOL-USDC"],
                "the default favourites BTC and ETH pin first"
            );
            assert_eq!(window.find("scope-perp").selected(), Some(true));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn the_dock_shows_every_panel(cx: &mut TestAppContext) {
        let window = open_shell(cx, "dock");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            for panel in ["chart", "order-book", "order-entry", "positions"] {
                assert!(window.find(panel).visible(), "{panel}");
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn a_saved_market_is_restored(cx: &mut TestAppContext) {
        let window = open_shell_with(cx, "saved", Some("SOL")).window;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(header(window), "SOL-USDC");
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn a_missing_saved_market_falls_back_to_btc(cx: &mut TestAppContext) {
        let window = open_shell_with(cx, "missing", Some("DELISTED")).window;
        cx.wait_for(window, WAIT, |window, _| header(window) == "BTC-USDC")
            .await;
    }
}
