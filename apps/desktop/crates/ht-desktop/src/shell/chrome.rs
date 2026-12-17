use std::time::Duration;

use chrono::{Local, Timelike};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::market::Market;

use super::{Shell, connection_status};
use crate::markets::{Load, Markets, pair_name};
use crate::selector::{Scope, SelectorMode};
use crate::{format, icons, theme};

fn divider(height: f32, cx: &App) -> Div {
    div()
        .w(px(1.))
        .h(px(height))
        .flex_none()
        .bg(cx.theme().border)
}

fn scope_color(scope: Scope, cx: &App) -> Hsla {
    let tokens = theme::tokens(cx);
    match scope {
        Scope::All => cx.theme().foreground,
        Scope::Perp => tokens.scope_perp.hsla(),
        Scope::Spot => tokens.scope_spot.hsla(),
        Scope::BuildersPerp => tokens.scope_builders.hsla(),
    }
}

fn target<'a>(scope: Scope, last: Option<&str>, markets: &'a Markets) -> Option<&'a str> {
    let default = match scope {
        Scope::All | Scope::Perp => "BTC",
        Scope::Spot => "@107",
        Scope::BuildersPerp => "xyz:SILVER",
    };
    let accepts = |market: &&Market| scope.includes(market.kind()) && !market.is_delisted();
    last.and_then(|name| markets.market(name))
        .filter(accepts)
        .or_else(|| markets.market(default).filter(accepts))
        .or_else(|| markets.tradable().find(accepts))
        .map(Market::name)
}

impl Shell {
    fn selector_button(&self, index: usize, button: Button) -> Div {
        let bounds = self.selector_buttons[index].clone();
        div()
            .flex_none()
            .on_children_prepainted(move |children, _, _| {
                if let Some(&button) = children.first() {
                    bounds.set(button);
                }
            })
            .child(button)
    }

    fn switch_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        self.close_selector(window, cx);
        if self.scope == scope {
            return;
        }
        let Some(name) = target(
            scope,
            self.last_markets[scope as usize].as_deref(),
            self.markets.read(cx),
        )
        .map(str::to_owned) else {
            return;
        };
        self.last_markets[self.scope as usize] = Some(self.selected.read(cx).name().clone());
        self.scope = scope;
        self.selected
            .update(cx, |selected, cx| selected.select(&name, cx));
        cx.notify();
    }

    pub(super) fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let color = scope_color(self.scope, cx);
        let stroke = if self.scope == Scope::All {
            theme.border
        } else {
            color.opacity(0.45)
        };
        let status = match self.markets.read(cx).load() {
            Load::Failed(_) => Some("Markets unavailable · retrying"),
            Load::Loading => Some("Loading markets…"),
            Load::Ready => None,
        };
        h_flex()
            .id("header")
            .flex_none()
            .h(px(44.))
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(stroke)
            .child(
                h_flex()
                    .gap_1p5()
                    .text_color(theme.primary)
                    .child(
                        h_flex()
                            .size(px(20.))
                            .justify_center()
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(theme.primary.opacity(0.28))
                            .bg(theme.primary.opacity(0.10))
                            .child(icons::terminal(12., theme.primary)),
                    )
                    .child(
                        h_flex()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .child("HYPE")
                            .child(div().text_color(theme.foreground).child("TERMINAL")),
                    ),
            )
            .child(divider(12., cx))
            .child(h_flex().children(Scope::ALL.map(|scope| {
                let active = self.scope == scope;
                let (id, title) = scope.id_and_label();
                let label = if scope == Scope::BuildersPerp {
                    "Builders"
                } else {
                    title
                };
                let ink = scope_color(scope, cx);
                Button::new(SharedString::from(format!("nav-{id}")))
                    .ghost()
                    .small()
                    .px_2p5()
                    .accessibility_label(label)
                    .aria_selected(active)
                    .when(active, |button| {
                        button.bg(if scope == Scope::All {
                            theme.accent
                        } else {
                            ink.opacity(0.1)
                        })
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(if active { ink } else { theme.muted_foreground })
                            .when(active, |s| s.font_weight(FontWeight::MEDIUM))
                            .child(label),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.switch_scope(scope, window, cx)
                        }),
                    )
            })))
            .child(div().flex_1())
            .children(status.map(|status| {
                div()
                    .id("markets-status")
                    .aria_label(status)
                    .test_support()
                    .text_color(theme.muted_foreground)
                    .child(status)
            }))
            .children(self.account.clone())
            .child(self.controls.clone())
    }

    pub(super) fn market_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let name = self.selected.read(cx).name();
        let market = self.markets.read(cx).market(name);
        let title: SharedString = market.map_or(name.as_str(), pair_name).to_owned().into();
        let badge = match market {
            Some(Market::Spot(_)) => Some("SPOT".to_owned()),
            Some(Market::Perp(_)) => Some("PERP".to_owned()),
            Some(Market::BuilderPerp(m)) => Some(m.dex.name.to_uppercase()),
            _ => None,
        };
        h_flex()
            .h(px(41.))
            .px_2()
            .gap_2p5()
            .flex_none()
            .border_b_1()
            .border_color(theme.border.opacity(0.35))
            .child(
                self.selector_button(
                    0,
                    Button::new("market-button")
                        .ghost()
                        .small()
                        .flex_none()
                        .h(px(28.))
                        .px_1p5()
                        .border_1()
                        .border_color(theme.border.opacity(0.65))
                        .bg(theme::tokens(cx).fill_weaker.hsla())
                        .accessibility_label(title.clone())
                        .aria_expanded(
                            self.selector
                                .as_ref()
                                .is_some_and(|(selector, _)| !selector.read(cx).is_quick()),
                        )
                        .tooltip("Select market")
                        .child(
                            h_flex()
                                .gap_1()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .child(icons::coin(market, 14.))
                                .child(title)
                                .children(badge.map(|badge| {
                                    h_flex()
                                        .h(px(14.))
                                        .px_1()
                                        .text_size(px(10.))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(theme.border.opacity(0.6))
                                        .bg(theme.muted)
                                        .text_color(theme.muted_foreground)
                                        .child(badge)
                                }))
                                .child(icons::caret_down(12., theme.muted_foreground)),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_selector(SelectorMode::Table(this.scope), window, cx)
                        })),
                ),
            )
            .child(divider(20., cx))
            .child(self.favorites_strip.clone())
    }

    pub(super) fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let markets = self.markets.read(cx);
        let name = self.selected.read(cx).name();
        let market = markets.market(name);
        let ctx = markets.ctx(name);
        let decimals = market.map_or(2, Market::price_decimals);
        let price = format::price(ctx.and_then(|c| c.mark_px.as_deref()), decimals);
        let change = ctx.and_then(|c| c.change_24h());
        let volume = ctx.and_then(|c| c.day_ntl_vlm.as_deref()?.parse().ok());
        let funding = ctx.and_then(|c| c.funding.as_deref());
        let stat = |id: &'static str, label: &'static str, value: String| {
            h_flex()
                .id(id)
                .aria_label(value.clone())
                .test_support()
                .gap_1p5()
                .child(divider(12., cx).opacity(0.35))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground.opacity(0.85))
                        .child(label),
                )
                .child(div().child(value))
        };
        let mut bar = h_flex()
            .id("market-overview")
            .flex_none()
            .h(px(33.))
            .px_2()
            .gap_1p5()
            .overflow_x_scroll()
            .whitespace_nowrap()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("market-price")
                    .aria_label(price.clone())
                    .test_support()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(price),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .child("24H"),
            )
            .child(
                div()
                    .id("market-change")
                    .aria_label(format::change(change))
                    .test_support()
                    .text_color(theme::direction(change, cx))
                    .child(format::change(change)),
            );
        if !matches!(market, Some(Market::Spot(_))) {
            bar = bar.child(stat(
                "market-oracle",
                "ORACLE",
                format::price(ctx.and_then(|c| c.oracle_px.as_deref()), decimals),
            ));
        }
        bar = bar.child(stat(
            "market-volume",
            "24H VOL",
            format::usd_compact(volume),
        ));
        if let Some(Market::Spot(m)) = market {
            let token = &m.base.token_id;
            if let Some(hex) = token.strip_prefix("0x")
                && hex.len() >= 8
                && hex.bytes().all(|b| b.is_ascii_hexdigit())
            {
                let domain = if self.testnet {
                    "testnet.app.hyperliquid.xyz"
                } else {
                    "app.hyperliquid.xyz"
                };
                let url = format!("https://{domain}/explorer/token/{token}");
                let short = format!("0x{}…{}", &hex[..4], &hex[hex.len() - 4..]);
                let tooltip = token.clone();
                bar = bar.child(
                    stat("market-token", "TOKEN", short)
                        .cursor_pointer()
                        .child(icons::arrow_square_out(11., theme.muted_foreground))
                        .hover(|style| style.text_color(theme.primary))
                        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        } else {
            let color = theme::direction(funding.and_then(|rate| rate.parse().ok()), cx);
            let text = format::funding(funding);
            bar = bar
                .child(stat(
                    "market-oi",
                    "OPEN INT",
                    format::usd_compact(ctx.and_then(|c| c.oi_usd())),
                ))
                .child(divider(12., cx).opacity(0.35))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground.opacity(0.85))
                        .child("FUNDING"),
                )
                .child(
                    h_flex()
                        .id("market-funding")
                        .aria_label(text.clone())
                        .test_support()
                        .gap_0p5()
                        .text_color(color)
                        .child(icons::fire(11., color))
                        .child(div().underline().child(text))
                        .tooltip(|window, cx| {
                            Tooltip::new("Hourly funding rate").build(window, cx)
                        }),
                );
        }
        bar
    }

    pub(super) fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (connection, color) = connection_status(self.connection.read(cx).state(), cx);
        let status = if connection == "Live" {
            "CONNECTED".to_owned()
        } else {
            connection.to_uppercase()
        };
        h_flex()
            .h(px(32.))
            .px_4()
            .flex_none()
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(10.))
            .child(
                h_flex().flex_1().child(
                    h_flex()
                        .id("connection-status")
                        .aria_label(connection)
                        .test_support()
                        .text_color(color)
                        .gap_1p5()
                        .child(icons::wifi_high(12., color))
                        .child(status),
                ),
            )
            .child(
                self.selector_button(
                    1,
                    Button::new("footer-search")
                        .ghost()
                        .xsmall()
                        .tooltip(if cfg!(target_os = "macos") {
                            "Search markets (⌘K)"
                        } else {
                            "Search markets (Ctrl K)"
                        })
                        .accessibility_label("Select market")
                        .child(
                            div()
                                .px_1()
                                .text_size(px(10.))
                                .rounded(px(2.))
                                .bg(theme::tokens(cx).bg_sunken.hsla())
                                .child(if cfg!(target_os = "macos") {
                                    "⌘K"
                                } else {
                                    "Ctrl K"
                                }),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_selector(SelectorMode::Quick, window, cx)
                        })),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("github")
                            .ghost()
                            .xsmall()
                            .tooltip("GitHub")
                            .accessibility_label("GitHub")
                            .child(icons::github_logo(12., theme.muted_foreground))
                            .on_click(|_, _, cx| {
                                cx.open_url("https://github.com/vipineth/hypeterminal/")
                            }),
                    )
                    .child(divider(8., cx))
                    .child(self.clock.clone())
                    .child(divider(8., cx))
                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
            )
    }
}

pub(super) struct Clock;

impl Clock {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                let wait = 60 - u64::from(Local::now().second());
                cx.background_executor()
                    .timer(Duration::from_secs(wait))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self
    }
}

impl Render for Clock {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Local::now().format("%-I:%M %p").to_string()
    }
}
