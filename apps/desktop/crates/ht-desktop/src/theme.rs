//! The app theme: the web's design tokens applied to gpui-kit's theme.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, Theme, ThemeConfig, ThemeConfigColors,
    ThemeMode, h_flex,
};
use gpui_kit::{
    App, Div, FontFeatures, FontWeight, Hsla, ParentElement as _, SharedString, Styled as _, div,
    px, rgba,
};

#[cfg(test)]
mod css;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    fn hex(self) -> SharedString {
        format!("#{:08x}", self.0).into()
    }
}

include!(concat!(env!("OUT_DIR"), "/tokens.rs"));

const FONT: &str = "Inter";

pub fn numbers() -> FontFeatures {
    static FEATURES: std::sync::LazyLock<FontFeatures> =
        std::sync::LazyLock::new(|| FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));
    FEATURES.clone()
}

pub fn surface(cx: &App) -> Hsla {
    tokens(cx).bg_raised.hsla()
}

pub fn dialog_title(text: &'static str, cx: &App) -> Div {
    div()
        .mx(px(-16.))
        .px_4()
        .pb_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_base()
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

pub fn segments(cx: &App) -> Div {
    h_flex()
        .gap_px()
        .p_px()
        .bg(cx.theme().muted)
        .border_1()
        .border_color(cx.theme().border)
        .rounded(px(5.))
}

pub fn segment(id: &'static str, label: &'static str, selected: bool, cx: &App) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .h(px(22.))
        .px_2()
        .selected(selected)
        .aria_selected(selected)
        .accessibility_label(label)
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::NORMAL)
                .text_color(if selected {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                })
                .child(label),
        )
}

pub fn direction(value: Option<f64>, cx: &App) -> Hsla {
    let tokens = tokens(cx);
    match value {
        Some(v) if v < 0. => tokens.market_down.hsla(),
        Some(v) if v > 0. => tokens.market_up.hsla(),
        _ => tokens.text_weak.hsla(),
    }
}

impl Color {
    pub fn hsla(self) -> Hsla {
        rgba(self.0).into()
    }
}

/// The web tokens for the theme on screen, for roles the kit theme has no slot for (market-up, ...).
pub fn tokens(cx: &App) -> &'static Tokens {
    if Theme::global(cx).mode.is_dark() {
        &DARK
    } else {
        &LIGHT
    }
}

/// Installs both themes and shows dark, the web terminal's default. [`switch`] (and the driver's
/// `appearance`) moves between them.
pub fn init(cx: &mut App) {
    let font = cx
        .text_system()
        .all_font_names()
        .iter()
        .any(|name| name == FONT)
        .then(|| SharedString::from(FONT));
    let theme = Theme::global_mut(cx);
    theme.light_theme = Rc::new(config(ThemeMode::Light, &LIGHT, font.clone()));
    theme.dark_theme = Rc::new(config(ThemeMode::Dark, &DARK, font));
    Theme::change(ThemeMode::Dark, None, cx);
}

fn config(mode: ThemeMode, tokens: &Tokens, font: Option<SharedString>) -> ThemeConfig {
    let mut config = ThemeConfig::default();
    config.name = format!("HypeTerminal {}", mode.name()).into();
    config.mode = mode;
    config.font_family = font;
    config.radius = Some(radius(8.));
    config.radius_lg = Some(radius(12.));
    config.colors = colors(tokens);
    config
}

/// The web's `rounded-<n>` is `n * --radius-factor` px.
fn radius(web: f32) -> usize {
    (web * RADIUS_FACTOR).round() as usize
}

/// Kit role → web token, as the web components use them (`packages/ui/src`).
/// Roles left out fall back to the kit's derivation from these.
fn colors(t: &Tokens) -> ThemeConfigColors {
    let mut c = ThemeConfigColors::default();
    let roles = [
        (&mut c.background, t.bg_base),
        (&mut c.foreground, t.text_strong),
        (&mut c.border, t.stroke_weak),
        (&mut c.input, t.stroke_weak),
        (&mut c.ring, t.stroke_focus),
        (&mut c.primary, t.text_brand),
        (&mut c.primary_foreground, t.text_inverse_strong),
        (&mut c.secondary, t.fill_weak),
        (&mut c.secondary_foreground, t.text_strong),
        (&mut c.secondary_hover, t.fill_hover),
        (&mut c.secondary_active, t.fill_press),
        (&mut c.muted, t.fill_weak),
        (&mut c.muted_foreground, t.text_weak),
        (&mut c.accent, t.fill_hover),
        (&mut c.accent_foreground, t.text_strong),
        (&mut c.danger, t.text_error),
        (&mut c.danger_foreground, t.text_inverse_strong),
        (&mut c.success, t.text_success),
        (&mut c.success_foreground, t.text_inverse_strong),
        (&mut c.warning, t.text_warning),
        (&mut c.warning_foreground, t.text_inverse_strong),
        (&mut c.info, t.text_info),
        (&mut c.info_foreground, t.text_inverse_strong),
        (&mut c.popover, t.bg_overlay),
        (&mut c.popover_foreground, t.text_strong),
        (&mut c.overlay, t.fill_overlay),
        // A scrollbar floats above the values in the ticket and tables.
        // Leave the track clear so the last digits stay visible on scroll.
        (&mut c.scrollbar, Color(0)),
        (&mut c.scrollbar_thumb, t.fill_press),
        (&mut c.scrollbar_thumb_hover, t.stroke_focus),
        (&mut c.link, t.text_brand),
        (&mut c.slider_bar, t.bg_brand),
        (&mut c.slider_thumb, t.bg_inverse),
        (&mut c.switch, t.fill_press),
        (&mut c.switch_thumb, t.text_weak),
        (&mut c.list_hover, t.fill_hover),
        (&mut c.list_even, t.bg_alternate),
        (&mut c.table_hover, t.fill_hover),
        (&mut c.table_even, t.bg_alternate),
        (&mut c.chart_bullish, t.text_success),
        (&mut c.chart_bearish, t.text_error),
    ];
    for (slot, color) in roles {
        *slot = Some(color.hex());
    }
    c
}

/// Shows the saved theme. Settings call it; it does not save.
pub fn switch(theme: crate::store::Theme, cx: &mut App) {
    let mode = match theme {
        crate::store::Theme::Dark => ThemeMode::Dark,
        crate::store::Theme::Light => ThemeMode::Light,
    };
    Theme::change(mode, None, cx);
}
