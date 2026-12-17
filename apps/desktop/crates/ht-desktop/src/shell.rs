//! The window: a header with the selected market and connection, over the trading panels.

mod chrome;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::dock::{BasePanel, DockArea, DockLayout, Panel, PanelEvent, panel_handle};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_hl::Network;
use ht_hl::ws::ConnectionState;
use std::cell::Cell;
use std::rc::Rc;

use crate::account::{AccountButton, AccountGlobal};
use crate::book;
use crate::chart::Chart;
use crate::favorites::{Favorites, FavoritesStrip};
use crate::feeds::{Feeds, HlFeeds};
use crate::hl::Connection;
use crate::markets::{Load, Markets};
use crate::positions;
use crate::selector::{self, MarketSelector, Scope, SelectorEvent, SelectorMode};
use crate::settings::{self, HeaderControls, OpenSettings};
use crate::store::{DEFAULT_MARKET, SelectedMarket};
use crate::theme;
use crate::trade::panel::OrderEntryPanel;
use crate::trade::{TradeOverlay, Trading};
use crate::user::AccountData;
use crate::workspace::TradingSizes;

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
    selector_buttons: [Rc<Cell<Bounds<Pixels>>>; 2],
    scope: Scope,
    last_markets: [Option<SharedString>; 4],
    clock: Entity<chrome::Clock>,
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
        let mut observers = vec![
            cx.observe(&markets, |this, markets, cx| {
                this.fall_back_from_a_missing_market(&markets, cx);
                cx.notify();
            }),
            cx.observe(&selected, |this, selected, cx| {
                let markets = this.markets.read(cx);
                let name = selected.read(cx).name().clone();
                if let Some(market) = markets.market(&name)
                    && !this.scope.includes(market.kind())
                {
                    this.scope = Scope::All;
                }
                this.last_markets[this.scope as usize] = Some(name);
                cx.notify();
            }),
            cx.observe(&connection, |_, _, cx| cx.notify()),
        ];
        let testnet = cx
            .try_global::<AccountGlobal>()
            .is_some_and(|account| account.0.read(cx).network() == Network::Testnet);
        let mut sizes = TradingSizes::new(window.viewport_size(), testnet);
        let dock = trading_layout(&markets, &selected, &sizes, window, cx);
        observers.push(cx.observe_window_bounds(window, move |this, window, cx| {
            sizes.resize(&this.dock, window, cx);
        }));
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
            selector_buttons: Default::default(),
            scope: Scope::All,
            last_markets: Default::default(),
            clock: cx.new(chrome::Clock::new),
            favorites,
            favorites_strip,
            account: AccountButton::for_header(cx),
            trade_overlay: Trading::for_app(cx)
                .map(|trading| cx.new(|cx| TradeOverlay::new(trading, cx))),
            testnet,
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

    fn open_selector(&mut self, mode: SelectorMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.selector.is_some() {
            return;
        }
        let (markets, selected) = (self.markets.clone(), self.selected.clone());
        let favorites = self.favorites.clone();
        let selector =
            cx.new(|cx| MarketSelector::new(markets, selected, favorites, mode, window, cx));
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

    fn toggle_selector(&mut self, mode: SelectorMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.selector.is_some() {
            self.close_selector(window, cx);
        } else {
            self.open_selector(mode, window, cx);
        }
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
                this.toggle_selector(SelectorMode::Quick, window, cx)
            }))
            .size_full()
            .relative()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_xs()
            .font_weight(FontWeight::NORMAL)
            .font_features(theme::numbers())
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
            .child(self.market_strip(cx))
            .child(self.overview(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(theme::surface(cx))
                    .child(self.dock.clone()),
            )
            .child(self.footer(cx))
            .when_some(selector, |shell, selector| {
                if selector.read(cx).is_quick() {
                    return shell.child(deferred(
                        div()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .bg(cx.theme().overlay)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.close_selector(window, cx);
                                            cx.stop_propagation();
                                        }),
                                    ),
                            )
                            .child(selector),
                    ));
                }
                shell.child(deferred(
                    div()
                        .absolute()
                        .top(px(if self.testnet { 110. } else { 82. }))
                        .left(px(8.))
                        .occlude()
                        .on_mouse_down_out(cx.listener(
                            |this, event: &MouseDownEvent, window, cx| {
                                // The button's click toggles on mouse-up. Closing it here
                                // on mouse-down would immediately reopen the picker.
                                if !this
                                    .selector_buttons
                                    .iter()
                                    .any(|button| button.get().contains(&event.position))
                                {
                                    this.close_selector(window, cx);
                                }
                            },
                        ))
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
    sizes: &TradingSizes,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DockArea> {
    let area = crate::workspace::dock(window, cx);
    let draft = cx.new(|_| book::OrderEntryDraft::default());
    let (book, trades) = book::panels(markets, selected, &draft, cx);
    let (book, trades) = (panel_handle(book), panel_handle(trades));
    let account = AccountData::for_app(cx);
    let chart = panel_handle(
        cx.new(|cx| Chart::new(markets.clone(), selected.clone(), account.clone(), cx)),
    );
    let trading = Trading::for_app(cx);
    let account_tabs = positions::tabs(&account, markets, selected, trading.as_ref(), window, cx);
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
    let [
        [analysis, ticket],
        [trading_height, tables],
        [chart_width, depth],
    ] = sizes.splits();
    let layout = DockLayout::h_split()
        .child(
            DockLayout::v_split()
                .child(
                    DockLayout::h_split()
                        .child(DockLayout::tabs().panel_view(chart, cx), Some(chart_width))
                        .child(
                            DockLayout::tabs()
                                .panel_view(book, cx)
                                .panel_view(trades, cx),
                            Some(depth),
                        ),
                    Some(trading_height),
                )
                .child(account_tabs, Some(tables)),
            Some(analysis),
        )
        .child(DockLayout::tabs().panel_view(order_entry, cx), Some(ticket));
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
    async fn header_navigation_remembers_markets_and_respects_the_scope(cx: &mut TestAppContext) {
        let shell = open_shell(cx, "nav");
        cx.update_window(shell, |_, window, cx| {
            window.render_frame(cx);
            window.click("nav-scope-perp", cx);
            window.click(("favorite-chip", 1usize), cx);
            window.render_frame(cx);
            assert_eq!(header(window), "ETH-USDC");
            window.click("nav-scope-spot", cx);
            window.render_frame(cx);
            assert!(header(window).ends_with("/USDC"));
            assert!(window.try_find("market-funding").is_none());
            window.click("market-button", cx);
            window.render_frame(cx);
            assert_eq!(row_labels(window), ["UETH/USDC", "PURR/USDC"]);
            window.click("market-button", cx);
            window.render_frame(cx);
            assert!(
                window.try_find("market-selector").is_none(),
                "repeat click closes"
            );
            window.click("nav-scope-builders-perp", cx);
            window.render_frame(cx);
            assert_eq!(header(window), "ETHX-USDC");
            window.click("nav-scope-perp", cx);
            window.render_frame(cx);
            assert_eq!(header(window), "ETH-USDC", "return to the previous perp");
            window.click("nav-scope-spot", cx);
            window.render_frame(cx);
            window.click(("favorite-chip", 0usize), cx);
        })
        .unwrap();
        cx.wait_for(shell, WAIT, |window, _| {
            header(window) == "BTC-USDC" && window.find("nav-scope-all").selected() == Some(true)
        })
        .await;
    }

    #[gpui_kit::test]
    async fn quick_search_reaches_markets_outside_the_current_section(cx: &mut TestAppContext) {
        let window = open_shell(cx, "quick-global");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("nav-scope-spot", cx);
            window.render_frame(cx);
            window.press("cmd-k", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("quick-search").is_some()
        })
        .await;
        cx.update_window(window, |_, window, cx| {
            assert!(window.try_find("scope-perp").is_none());
            window.input("btc", cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| row_labels(window) == ["BTC-USDC"])
            .await;
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            header(window) == "BTC-USDC" && window.try_find("market-selector").is_none()
        })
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
