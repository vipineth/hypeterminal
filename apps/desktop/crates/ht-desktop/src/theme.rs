//! The app theme: the web's design tokens applied to gpui-kit's theme.

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeConfigColors, ThemeMode};
use gpui_kit::{App, Hsla, SharedString, rgba};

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
        (&mut c.input, t.stroke_strong),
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
        (&mut c.link, t.text_brand),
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
