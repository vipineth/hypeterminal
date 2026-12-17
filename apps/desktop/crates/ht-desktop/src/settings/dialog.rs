//! The settings dialog: the web's Trading, Display and Network groups, with a theme row added.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use ht_hl::Network;

use super::{Preferences, slippage_from_input};
use crate::store::{MAX_SLIPPAGE_PERCENT, MIN_SLIPPAGE_PERCENT, Theme};
use crate::theme;

pub struct SettingsDialog {
    preferences: Entity<Preferences>,
    slippage: Entity<InputState>,
    slider: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
}

/// A finite number typed in the slippage field.
fn typed(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|percent| percent.is_finite())
}

/// `2.5`, as the web's `String(percent)` writes it.
fn percent_text(percent: f64) -> String {
    format!("{percent}")
}

impl SettingsDialog {
    pub fn new(
        preferences: Entity<Preferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let percent = preferences.read(cx).settings().slippage_percent();
        let slippage =
            cx.new(|cx| InputState::new(window, cx).default_value(percent_text(percent)));
        let slider = cx.new(|_| {
            SliderState::new()
                .min(MIN_SLIPPAGE_PERCENT as f32)
                .max(MAX_SLIPPAGE_PERCENT as f32)
                .step(0.1)
                .default_value(percent as f32)
        });
        let subscriptions = vec![
            cx.observe_in(&preferences, window, |this, _, window, cx| {
                this.show_slippage(window, cx);
                cx.notify();
            }),
            // Typing writes every parsable value, as the web's input does; an empty field waits.
            cx.subscribe_in(
                &slippage,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        if let Some(percent) = typed(&input.read(cx).value()) {
                            this.preferences.update(cx, |preferences, cx| {
                                preferences.set_slippage_percent(percent, cx)
                            });
                        }
                        cx.notify();
                    }
                    InputEvent::Blur | InputEvent::PressEnter { .. } => {
                        let saved = percent_text(this.percent(cx));
                        if input.read(cx).value().as_str() != saved {
                            input.update(cx, |input, cx| input.set_value(saved, window, cx));
                        }
                    }
                    InputEvent::Focus => {}
                },
            ),
            cx.subscribe(&slider, |this, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let percent = f64::from(value.start());
                this.preferences.update(cx, |preferences, cx| {
                    preferences.set_slippage_percent(percent, cx)
                });
            }),
        ];
        Self {
            preferences,
            slippage,
            slider,
            _subscriptions: subscriptions,
        }
    }

    fn percent(&self, cx: &App) -> f64 {
        self.preferences.read(cx).settings().slippage_percent()
    }

    /// The slider always follows the saved value. The field keeps what was typed while it means
    /// the saved value (`9` reads as the 5% cap, `1.` as 1%), and shows the saved value otherwise.
    fn show_slippage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let percent = self.percent(cx);
        if self.slider.read(cx).value().start() != percent as f32 {
            self.slider.update(cx, |slider, cx| {
                slider.set_value(percent as f32, window, cx)
            });
        }
        if typed(&self.slippage.read(cx).value()).map(slippage_from_input) != Some(percent) {
            self.slippage.update(cx, |input, cx| {
                input.set_value(percent_text(percent), window, cx)
            });
        }
    }
}

impl Render for SettingsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.preferences.read(cx).settings().clone();
        let theme = settings.theme();
        let network = settings.network();
        let quote = settings.orderbook_in_quote();
        let muted = cx.theme().muted_foreground;

        let saved = self.percent(cx);
        let adjusted = typed(&self.slippage.read(cx).value()) != Some(saved);
        let theme_choice = |id, label, value: Theme| {
            theme::segment(id, label, theme == value, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.preferences
                        .update(cx, |preferences, cx| preferences.set_theme(value, cx))
                },
            ))
        };
        let network_choice = |id, label, value: Network| {
            theme::segment(id, label, network == value, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.preferences
                        .update(cx, |preferences, cx| preferences.set_network(value, cx))
                },
            ))
        };

        v_flex()
            .id("settings-dialog")
            .test_support()
            .pt_2()
            .gap_5()
            .child(group(
                "Trading",
                muted,
                v_flex()
                    .gap_1()
                    .child(row(
                        "Slippage tolerance",
                        None,
                        muted,
                        h_flex()
                            .gap_1()
                            .child(
                                div().w(px(64.)).child(
                                    Input::new(&self.slippage)
                                        .id("settings-slippage")
                                        .xsmall()
                                        .text_xs()
                                        .text_right()
                                        .min_h(px(25.)),
                                ),
                            )
                            .child(div().text_xs().text_color(muted).child("%")),
                    ))
                    .child(
                        div().id("settings-slippage-slider").test_support().child(
                            Slider::new(&self.slider).accessibility_label("Slippage tolerance"),
                        ),
                    )
                    .child(
                        h_flex()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(format!("{MIN_SLIPPAGE_PERCENT}%"))
                            .children(adjusted.then(|| {
                                div()
                                    .id("settings-effective-slippage")
                                    .test_support()
                                    .text_color(cx.theme().warning)
                                    .child(format!("Using {saved}%"))
                            }))
                            .child(format!("{MAX_SLIPPAGE_PERCENT}%")),
                    ),
            ))
            .child(group(
                "Display",
                muted,
                v_flex()
                    .gap_2()
                    .child(row(
                        "Order book in quote asset",
                        None,
                        muted,
                        Switch::new("settings-book-quote")
                            .small()
                            .checked(quote)
                            .accessibility_label("Order book in quote asset")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                let checked = *checked;
                                this.preferences.update(cx, |preferences, cx| {
                                    preferences.set_orderbook_in_quote(checked, cx)
                                })
                            })),
                    ))
                    .child(row(
                        "Theme",
                        None,
                        muted,
                        theme::segments(cx)
                            .child(theme_choice("settings-theme-dark", "Dark", Theme::Dark))
                            .child(theme_choice("settings-theme-light", "Light", Theme::Light)),
                    ))
                    .child(row(
                        "Display language",
                        None,
                        muted,
                        fixed("settings-language", "English"),
                    ))
                    .child(row(
                        "Number format",
                        None,
                        muted,
                        fixed("settings-number-format", "English (US)"),
                    )),
            ))
            .child(group(
                "Network",
                muted,
                row(
                    "Environment",
                    Some("Changing networks reconnects the app."),
                    muted,
                    theme::segments(cx)
                        .child(network_choice(
                            "settings-network-mainnet",
                            "Mainnet",
                            Network::Mainnet,
                        ))
                        .child(network_choice(
                            "settings-network-testnet",
                            "Testnet",
                            Network::Testnet,
                        )),
                ),
            ))
    }
}

/// The web's `SettingsGroup`: an uppercase caption over its rows.
fn group(label: &'static str, muted: Hsla, body: impl IntoElement) -> Div {
    v_flex()
        .gap_2()
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child(label.to_uppercase()),
        )
        .child(body)
}

/// The web's `SettingRow`: label left, control right, optional hint below.
fn row(
    label: &'static str,
    hint: Option<&'static str>,
    muted: Hsla,
    control: impl IntoElement,
) -> Div {
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .gap_3()
                .min_h(px(28.))
                .child(div().text_xs().child(label))
                .child(div().flex_none().child(control)),
        )
        .children(hint.map(|hint| div().text_size(px(11.)).text_color(muted).child(hint)))
}

/// A setting with one choice today, shown as text.
fn fixed(id: &'static str, value: &'static str) -> impl IntoElement {
    div()
        .id(id)
        .aria_label(value)
        .test_support()
        .text_xs()
        .child(value)
}
