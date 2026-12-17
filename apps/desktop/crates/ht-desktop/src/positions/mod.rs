//! The account panels under the chart: balances, positions, open orders, TWAP, trade history,
//! funding history and order history, like the web's bottom panel
//! (`components/trade/positions/*`), plus the account summary under order entry
//! (`tradebox/account-panel.tsx`). Positions close, reverse and take TP/SL, and orders and TWAPs
//! cancel, through [`Trading`] on the connected account only.

mod format;
mod rows;
mod summary;
mod table;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dock::{BasePanel, DockLayout, Panel, PanelEvent, panel_handle};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use ht_core::signing::Address;

use crate::account::short_address;
use crate::markets::Markets;
use crate::store::SelectedMarket;
use crate::trade::{Trading, actions};
use crate::user::{AccountData, Viewing};
pub use rows::Tab;
use rows::{Body, Caption, SelectAll, TabView, Writes, count, view};
pub use summary::AccountSummary;
pub use table::RowAction;
use table::{OnAction, Row};

/// Every account tab in one dock group, in the web's order, opened on Positions like the web.
pub fn tabs(
    data: &Entity<AccountData>,
    markets: &Entity<Markets>,
    selected: &Entity<SelectedMarket>,
    trading: Option<&Entity<Trading>>,
    window: &mut Window,
    cx: &mut App,
) -> DockLayout {
    Tab::ALL
        .iter()
        .fold(DockLayout::tabs(), |tabs, tab| {
            let panel = cx.new(|cx| {
                AccountPanel::new(
                    *tab,
                    data.clone(),
                    markets.clone(),
                    selected.clone(),
                    trading.cloned(),
                    window,
                    cx,
                )
            });
            tabs.panel_view(panel_handle(panel), cx)
        })
        .active_index(
            Tab::ALL
                .iter()
                .position(|tab| *tab == Tab::Positions)
                .unwrap_or(0),
        )
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

pub fn summary(
    data: &Entity<AccountData>,
    markets: &Entity<Markets>,
    selected: &Entity<SelectedMarket>,
    cx: &mut App,
) -> Entity<AccountSummary> {
    cx.new(|cx| AccountSummary::new(data.clone(), markets.clone(), selected.clone(), cx))
}

pub struct AccountPanel {
    tab: Tab,
    data: Entity<AccountData>,
    markets: Entity<Markets>,
    /// The market every panel shows; a click on a row's asset picks it.
    selected: Entity<SelectedMarket>,
    /// Where row actions go. None in views with no account (tests of the read-only tables).
    trading: Option<Entity<Trading>>,
    /// The web's `hideSmallBalances`, on by default. Balances only.
    hide_small: bool,
    /// Ticked open orders, by oid. Open Orders only.
    selected_orders: Vec<u64>,
    watch: Entity<InputState>,
    watch_error: Option<SharedString>,
    /// The rows of the last render, read by the virtual list.
    rows: Rc<Vec<Row>>,
    focus: FocusHandle,
    _observers: Vec<Subscription>,
}

impl AccountPanel {
    pub fn new(
        tab: Tab,
        data: Entity<AccountData>,
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        trading: Option<Entity<Trading>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Watch a wallet address (read-only)")
        });
        let mut observers = vec![
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.observe(&markets, |_, _, cx| cx.notify()),
            cx.subscribe_in(&watch, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_watch(window, cx);
                }
            }),
        ];
        if let Some(trading) = &trading {
            observers.push(cx.observe(trading, |_, _, cx| cx.notify()));
        }
        if tab == Tab::Twap {
            Self::tick_elapsed(cx);
        }
        Self {
            tab,
            data,
            markets,
            selected,
            trading,
            hide_small: true,
            selected_orders: Vec::new(),
            watch,
            watch_error: None,
            rows: Rc::default(),
            focus: cx.focus_handle(),
            _observers: observers,
        }
    }

    /// The TWAP tab's `Time` column counts up each second, like the web's `TimeTicker`, while any
    /// TWAP runs.
    fn tick_elapsed(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let running = this.update(cx, |this, cx| {
                    if this
                        .data
                        .read(cx)
                        .twap_states()
                        .is_some_and(|s| !s.is_empty())
                    {
                        cx.notify();
                    }
                });
                if running.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn id(&self, suffix: &str) -> SharedString {
        format!("{}-{suffix}", self.tab.id()).into()
    }

    fn submit_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.watch.read(cx).value().trim().to_owned();
        match Address::parse(&text) {
            Ok(address) => {
                self.watch_error = None;
                self.watch
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.data.update(cx, |data, cx| data.watch(address, cx));
            }
            Err(_) => {
                self.watch_error = Some("Enter an address: 0x and 40 hex digits.".into());
                cx.notify();
            }
        }
    }

    fn view(&self, cx: &App) -> TabView {
        view(
            self.tab,
            self.data.read(cx),
            self.markets.read(cx),
            self.hide_small,
            &self.writes(cx),
            now_ms(),
        )
    }

    /// Writes only on the connected account's own rows: a watched account is read-only.
    fn writes(&self, cx: &App) -> Writes {
        let Some(trading) = &self.trading else {
            return Writes::default();
        };
        let trading = trading.read(cx);
        Writes {
            enabled: self.data.read(cx).connected_address().is_some(),
            busy_assets: trading.busy_assets(),
            cancelling: trading.cancelling_oids(),
            cancelling_twap: trading.is_cancelling_twap(),
            selected: self.selected_orders.clone(),
        }
    }

    /// Selection stays in the panel; writes go to [`actions::run`].
    fn on_action(&self, cx: &Context<Self>) -> OnAction {
        let (trading, data, markets) = (
            self.trading.clone(),
            self.data.clone(),
            self.markets.clone(),
        );
        let this = cx.entity().downgrade();
        let selected = self.selected.clone();
        Rc::new(move |action, window, cx| match action {
            // Read-only too: watching an account still moves the chart and book.
            RowAction::SelectMarket(coin) => {
                selected.update(cx, |selected, cx| selected.select(coin, cx));
            }
            RowAction::OpenExplorer { hash } => cx.open_url(&rows::explorer_tx_url(hash)),
            RowAction::ToggleOrder(_) | RowAction::ToggleAllOrders | RowAction::CancelSelected => {
                this.update(cx, |this, cx| this.on_selection(action, cx))
                    .ok();
            }
            _ => {
                if let Some(trading) = &trading {
                    actions::run(action, trading, &data, &markets, window, cx);
                }
            }
        })
    }

    /// `handleToggleOrder`, `handleToggleAll` and `handleCancelSelected` in `orders-tab.tsx`.
    fn on_selection(&mut self, action: &RowAction, cx: &mut Context<Self>) {
        let open: Vec<(String, u64)> = self
            .data
            .read(cx)
            .open_orders()
            .unwrap_or_default()
            .iter()
            .map(|order| (order.coin.clone(), order.oid))
            .collect();
        self.selected_orders
            .retain(|oid| open.iter().any(|(_, open)| open == oid));
        match action {
            RowAction::ToggleOrder(oid) => match self.selected_orders.iter().position(|o| o == oid)
            {
                Some(index) => {
                    self.selected_orders.remove(index);
                }
                None => self.selected_orders.push(*oid),
            },
            RowAction::ToggleAllOrders => {
                self.selected_orders = if self.selected_orders.len() == open.len() {
                    Vec::new()
                } else {
                    open.iter().map(|(_, oid)| *oid).collect()
                };
            }
            RowAction::CancelSelected => {
                let Some(trading) = self.trading.clone() else {
                    return;
                };
                // The web's `fresh`: in table order, skipping any cancel already going.
                let cancelling = trading.read(cx).cancelling_oids();
                let fresh: Vec<(&str, u64)> = open
                    .iter()
                    .filter(|(_, oid)| self.selected_orders.contains(oid))
                    .filter(|(_, oid)| !cancelling.contains(oid))
                    .map(|(coin, oid)| (coin.as_str(), *oid))
                    .collect();
                if self.data.read(cx).connected_address().is_none() {
                    return;
                }
                if let Some(submission) = actions::cancel(&fresh, self.markets.read(cx)) {
                    trading.update(cx, |trading, cx| trading.submit(submission, cx));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let columns = self.tab.columns();
        let height = px(self.tab.row_height());
        let name = self.id("row");
        let on_action = self.on_action(cx);
        range
            .filter_map(|index| {
                let row = self.rows.get(index)?;
                Some(table::row(
                    (name.clone(), index),
                    index,
                    row,
                    columns,
                    height,
                    &on_action,
                    cx,
                ))
            })
            .collect()
    }

    fn caption(&self, view: &TabView, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let viewing = match self.data.read(cx).viewing() {
            Viewing::Watching(address) => Some(address),
            _ => None,
        };
        let label: SharedString = view
            .caption
            .iter()
            .filter_map(|item| match item {
                Caption::Text(part) => Some(part.text.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" | ")
            .into();
        h_flex()
            .id(self.id("caption"))
            .aria_label(label)
            .test_support()
            .flex_none()
            .h(px(if viewing.is_none() && view.caption.is_empty() {
                20.
            } else {
                28.
            }))
            .px_2p5()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .children(viewing.map(|address| {
                let text: SharedString =
                    format!("Watching {} · read-only", short_address(&address)).into();
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .id(self.id("viewing"))
                            .aria_label(text.clone())
                            .test_support()
                            .text_color(theme.muted_foreground)
                            .child(text),
                    )
                    .child(
                        Button::new(self.id("watch-stop"))
                            .ghost()
                            .xsmall()
                            .label("Stop")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.update(cx, |data, cx| data.stop_watching(cx));
                            })),
                    )
            }))
            .child(div().flex_1())
            .children(view.caption.iter().enumerate().map(|(i, item)| {
                match item {
                    Caption::Text(part) => div()
                        .text_color(part.tone.color(cx))
                        .child(part.text.clone())
                        .into_any_element(),
                    Caption::Action(label, action) => {
                        let id: ElementId = match action {
                            Some(action) => action.id().into(),
                            None => (self.id("caption-action"), i).into(),
                        };
                        let button = Button::new(id)
                            .link()
                            .xsmall()
                            .label(*label)
                            .disabled(action.is_none());
                        match action.clone() {
                            Some(action) => {
                                let on_action = self.on_action(cx);
                                button
                                    .on_click(move |_, window, cx| on_action(&action, window, cx))
                                    .into_any_element()
                            }
                            None => button.into_any_element(),
                        }
                    }
                    Caption::HideSmall(checked) => Checkbox::new(self.id("hide-small"))
                        .label("Hide small")
                        .checked(*checked)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.hide_small = *checked;
                            cx.notify();
                        }))
                        .into_any_element(),
                }
            }))
    }

    fn select_all(&self, all: SelectAll, cx: &Context<Self>) -> AnyElement {
        let on_action = self.on_action(cx);
        Checkbox::new(RowAction::ToggleAllOrders.id())
            .accessibility_label("Select all orders")
            .checked(all.checked)
            .indeterminate(all.indeterminate)
            .disabled(!all.enabled)
            .on_click(move |_, window, cx| on_action(&RowAction::ToggleAllOrders, window, cx))
            .into_any_element()
    }

    fn nobody(&self, text: &'static str, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .id(self.id("message"))
                    .aria_label(text)
                    .test_support()
                    .text_color(theme.muted_foreground)
                    .child(text),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .max_w(px(344.))
                    .w_full()
                    .px_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.watch)
                                .id(self.id("watch-address"))
                                .small()
                                .text_xs()
                                .h(px(28.))
                                .prefix(crate::icons::eye(14., theme.muted_foreground)),
                        ),
                    )
                    .child(
                        Button::new(self.id("watch-submit"))
                            .outline()
                            .small()
                            .h(px(28.))
                            .accessibility_label("View")
                            .child(div().text_xs().child("View"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.submit_watch(window, cx)),
                            ),
                    ),
            )
            .children(self.watch_error.clone().map(|error| {
                div()
                    .id(self.id("watch-error"))
                    .aria_label(error.clone())
                    .test_support()
                    .text_color(theme.danger)
                    .child(error)
            }))
    }
}

impl Render for AccountPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.view(cx);
        let theme = cx.theme().clone();
        let body = match view.body.clone() {
            Body::Nobody(text) => {
                self.rows = Rc::default();
                self.nobody(text, cx).into_any_element()
            }
            Body::Message(text) => {
                self.rows = Rc::default();
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .id(self.id("message"))
                            .aria_label(text)
                            .test_support()
                            .child(text),
                    )
                    .into_any_element()
            }
            Body::Rows(rows) => {
                let count = rows.len();
                self.rows = Rc::new(rows);
                // Scroll the header and the virtual list together. Giving the
                // list a horizontal scrollbar of its own misaligns prices.
                let mut list = uniform_list(
                    self.id("rows"),
                    count,
                    cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
                )
                .flex_1();
                // A sideways swipe belongs to the surrounding table, even
                // when it starts on a virtualized row.
                list.style().restrict_scroll_to_axis = Some(true);
                let table = v_flex()
                    .h_full()
                    .min_w(px(self.tab.table_width()))
                    .child(table::header(
                        self.tab.columns(),
                        view.select_all.map(|all| self.select_all(all, cx)),
                        cx,
                    ))
                    .child(list);
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(table)
                    .overflow_x_scrollbar()
                    .into_any_element()
            }
        };
        v_flex()
            .id(self.tab.id())
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .bg(crate::theme::surface(cx))
            .child(self.caption(&view, cx))
            .child(body)
    }
}

impl BasePanel for AccountPanel {
    fn panel_name(&self) -> &'static str {
        self.tab.id()
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for AccountPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = count(
            self.tab,
            self.data.read(cx),
            self.markets.read(cx),
            self.hide_small,
        );
        let title: SharedString = match count {
            Some(count) => format!("{} ({count})", self.tab.title()),
            None => self.tab.title().to_owned(),
        }
        .into();
        div()
            .id(SharedString::from(format!("tab-{}", self.tab.id())))
            .aria_label(title.clone())
            .test_support()
            .child(title)
    }
}

impl EventEmitter<PanelEvent> for AccountPanel {}

impl Focusable for AccountPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
