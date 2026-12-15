//! What [`Trading`] shows over the whole window: the order toasts in the corner, like the web's
//! `OrderToast` and sonner toasts, and the once-per-session mainnet confirmation.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::order_result::{OrderOutcome, OrderResult, outcome_label};

use super::{OrderLabel, Toast, ToastBody, Trading};
use crate::theme;

pub struct TradeOverlay {
    trading: Entity<Trading>,
    _observe: Subscription,
}

impl TradeOverlay {
    pub fn new(trading: Entity<Trading>, cx: &mut Context<Self>) -> Self {
        Self {
            _observe: cx.observe(&trading, |_, _, cx| cx.notify()),
            trading,
        }
    }
}

/// The toast's text in one line, as its accessible label.
pub fn toast_label(toast: &Toast) -> String {
    match &toast.body {
        ToastBody::Order { label, result } => {
            let mut parts = vec![order_heading(label)];
            parts.push(match result {
                None => "Sending".into(),
                Some(OrderResult::Placed { outcome, .. }) => outcome_label(*outcome).into(),
                Some(OrderResult::Failed(_)) => "Failed".into(),
                Some(OrderResult::Canceled(_)) => "Canceled".into(),
                Some(OrderResult::Unknown(_)) => "Unknown".into(),
                Some(OrderResult::NotSent(_)) => "Not sent".into(),
            });
            parts.push(order_detail(label));
            if let Some(text) = result.as_ref().and_then(result_text) {
                parts.push(text);
            }
            parts.join(" · ")
        }
        ToastBody::Message {
            title, description, ..
        } => match description {
            Some(description) => format!("{title} · {description}"),
            None => title.clone(),
        },
    }
}

fn order_heading(label: &OrderLabel) -> String {
    let side = if label.is_buy { "BUY" } else { "SELL" };
    let market = if label.market.is_empty() {
        "Unconfirmed order"
    } else {
        &label.market
    };
    match label.order_type.label() {
        Some(kind) => format!("{} {side} {market}", kind.to_uppercase()),
        None => format!("{side} {market}"),
    }
}

fn order_detail(label: &OrderLabel) -> String {
    let mut text = format!("Size: {}", label.size);
    if let Some(price) = &label.price {
        text.push_str(&format!(" @ {price}"));
    }
    if let Some(tp) = &label.tp_price {
        text.push_str(&format!(" TP: {tp}"));
    }
    if let Some(sl) = &label.sl_price {
        text.push_str(&format!(" SL: {sl}"));
    }
    text
}

/// The detail or error line under a settled order.
fn result_text(result: &OrderResult) -> Option<String> {
    match result {
        OrderResult::Placed { detail, .. } => detail.clone(),
        OrderResult::Failed(error)
        | OrderResult::Canceled(error)
        | OrderResult::Unknown(error)
        | OrderResult::NotSent(error) => Some(error.clone()),
    }
}

impl TradeOverlay {
    fn toast(&self, toast: &Toast, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let tokens = theme::tokens(cx);
        let (ring, heading, lines): (Hsla, Vec<AnyElement>, Vec<AnyElement>) = match &toast.body {
            ToastBody::Order { label, result } => {
                let ring = match result {
                    None => theme.primary,
                    Some(OrderResult::Placed { .. }) => theme.success,
                    Some(OrderResult::Failed(_)) => theme.danger,
                    Some(OrderResult::Unknown(_)) => theme.warning,
                    Some(OrderResult::Canceled(_) | OrderResult::NotSent(_)) => theme.border,
                };
                let side = if label.is_buy {
                    tokens.market_up.hsla()
                } else {
                    tokens.market_down.hsla()
                };
                let outcome = match result {
                    None => Some(("Sending…".to_owned(), theme.muted_foreground)),
                    Some(OrderResult::Placed { outcome, .. }) => Some((
                        outcome_label(*outcome).to_owned(),
                        if *outcome == OrderOutcome::Filled {
                            theme.success
                        } else {
                            theme.muted_foreground
                        },
                    )),
                    _ => None,
                };
                let heading = h_flex()
                    .gap_2()
                    .children(label.order_type.label().map(|kind| {
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.muted_foreground)
                            .child(kind.to_uppercase())
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(side)
                            .child(if label.is_buy { "BUY" } else { "SELL" }),
                    )
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).child(
                        if label.market.is_empty() {
                            "Unconfirmed order".to_owned()
                        } else {
                            label.market.clone()
                        },
                    ))
                    .children(
                        outcome.map(|(text, color)| div().text_xs().text_color(color).child(text)),
                    )
                    .into_any_element();
                let mut lines = vec![
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(order_detail(label))
                        .into_any_element(),
                ];
                if let Some(text) = result.as_ref().and_then(result_text) {
                    let color = match result {
                        Some(OrderResult::Failed(_)) => theme.danger,
                        Some(OrderResult::Unknown(_)) => theme.warning,
                        _ => theme.muted_foreground,
                    };
                    lines.push(
                        div()
                            .text_xs()
                            .text_color(color)
                            .child(text)
                            .into_any_element(),
                    );
                }
                (ring, vec![heading], lines)
            }
            ToastBody::Message {
                success,
                title,
                description,
            } => {
                let color = if *success {
                    theme.success
                } else {
                    theme.danger
                };
                (
                    color,
                    vec![
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if *success { theme.foreground } else { color })
                            .child(title.clone())
                            .into_any_element(),
                    ],
                    description
                        .iter()
                        .map(|text| {
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(text.clone())
                                .into_any_element()
                        })
                        .collect(),
                )
            }
        };
        let id = toast.id;
        let closable = !toast.is_success();
        h_flex()
            .id(SharedString::from(format!("order-toast-{id}")))
            .aria_label(SharedString::from(toast_label(toast)))
            .test_support()
            .w(px(340.))
            .items_start()
            .gap_2()
            .px_3()
            .py_2p5()
            .rounded(px(8.))
            .border_1()
            .border_color(ring)
            .bg(theme.popover)
            .shadow_lg()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .children(heading)
                    .children(lines),
            )
            .when(closable, |toast| {
                toast.child(
                    Button::new(SharedString::from(format!("order-toast-{id}-dismiss")))
                        .ghost()
                        .xsmall()
                        .label("Dismiss")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.trading
                                .update(cx, |trading, cx| trading.dismiss(id, cx));
                        })),
                )
            })
            .into_any_element()
    }

    fn confirm(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(0.5))
            .occlude()
            .child(
                v_flex()
                    .id("mainnet-confirm")
                    .aria_label("Send to mainnet with real funds?")
                    .test_support()
                    .w(px(420.))
                    .gap_3()
                    .p_4()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme.warning)
                    .bg(theme.popover)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Trade with real funds?"),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        "The app is on Hyperliquid mainnet. This and every later order in this \
                         session spends real funds. Nothing is sent until you confirm.",
                    ))
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("mainnet-confirm-cancel")
                                    .outline()
                                    .small()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.trading
                                            .update(cx, |trading, cx| trading.cancel_mainnet(cx));
                                    })),
                            )
                            .child(
                                Button::new("mainnet-confirm-send")
                                    .warning()
                                    .small()
                                    .label("Send with real funds")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.trading
                                            .update(cx, |trading, cx| trading.confirm_mainnet(cx));
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for TradeOverlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trading = self.trading.read(cx);
        let toasts: Vec<Toast> = trading.toasts().to_vec();
        let awaiting = trading.awaiting_mainnet().is_some();
        let cards: Vec<AnyElement> = toasts.iter().map(|toast| self.toast(toast, cx)).collect();
        div()
            .absolute()
            .inset_0()
            .when(awaiting, |overlay| overlay.child(self.confirm(cx)))
            .child(
                v_flex()
                    .absolute()
                    .bottom(px(44.))
                    .right(px(16.))
                    .gap_2()
                    .children(cards),
            )
    }
}
