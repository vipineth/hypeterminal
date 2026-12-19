use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{Hsla, TestAppContext, rgba};

use super::{Color, DARK, LIGHT, RADIUS_FACTOR, css};

const GLOBALS: &str = include_str!("../../../../../../packages/ui/src/globals.css");
const TERMINAL: &str = include_str!("../../../../../terminal/src/styles.css");

fn hsla(color: Color) -> Hsla {
    rgba(color.0).into()
}

fn web() -> css::Tokens {
    css::parse_layered(&[GLOBALS, TERMINAL]).unwrap()
}

fn get(set: &[(String, u32)], name: &str) -> Option<u32> {
    set.iter().find(|(n, _)| n == name).map(|(_, c)| *c)
}

#[test]
fn reads_every_semantic_token_from_both_blocks() {
    let semantic = GLOBALS
        .lines()
        .map(str::trim)
        .filter(|line| {
            ["--bg-", "--text-", "--fill-", "--stroke-", "--icon-"]
                .iter()
                .any(|prefix| line.starts_with(prefix))
                && line
                    .split_once(':')
                    .is_some_and(|(_, v)| v.trim().starts_with('#'))
        })
        .count();
    let tokens = css::parse(GLOBALS).unwrap();
    assert_eq!(semantic % 2, 0);
    assert_eq!(tokens.light.len(), semantic / 2);
    assert_eq!(tokens.dark.len(), semantic / 2);
}

#[test]
fn terminal_overrides_win_and_adds_trading_tokens() {
    let base = css::parse(GLOBALS).unwrap();
    let tokens = web();
    for (name, _) in &base.light {
        assert!(get(&tokens.light, name).is_some(), "lost {name}");
    }
    assert_eq!(get(&tokens.dark, "bg-sunken"), Some(0x000000ff));
    assert_eq!(get(&tokens.light, "fill-overlay"), Some(0x000d4daa));
    assert_eq!(
        get(&tokens.dark, "market-up"),
        get(&tokens.dark, "text-success")
    );
    assert_eq!(get(&tokens.light, "scope-perp"), Some(0x2563ebff));
    assert_eq!(get(&tokens.light, "sel"), Some(0x2563eb26));
    assert_eq!(tokens.light.len(), base.light.len() + 7);
}

#[test]
fn spot_values_match_the_css() {
    let tokens = web();
    assert_eq!(get(&tokens.light, "bg-base"), Some(0xffffffff));
    assert_eq!(get(&tokens.light, "text-strong"), Some(0x000626e5));
    assert_eq!(get(&tokens.light, "stroke-brand-strong"), Some(0x4c64d9cc));
    assert_eq!(get(&tokens.dark, "bg-base"), Some(0x12131aff));
    assert_eq!(get(&tokens.dark, "fill-overlay"), Some(0x000626a8));
    assert_eq!(get(&tokens.light, "fill-overlay"), Some(0x000d4daa));
    assert_eq!(get(&tokens.dark, "icon-inverse-strong"), Some(0x000626e5));
    assert_eq!(tokens.radius_factor, 0.5);
}

#[test]
fn generated_consts_match_the_css() {
    let tokens = web();
    let generated = |set: [(&str, Color); _]| -> Vec<(String, u32)> {
        set.iter().map(|(n, c)| (n.to_string(), c.0)).collect()
    };
    assert_eq!(generated(LIGHT.entries()), tokens.light);
    assert_eq!(generated(DARK.entries()), tokens.dark);
    assert_eq!(RADIUS_FACTOR, tokens.radius_factor);
}

#[test]
fn parser_fails_loudly() {
    let css = |light: &str, dark: &str| {
        format!("@theme {{ --radius-factor: 1; }} :root {{ {light} }} .dark {{ {dark} }}")
    };
    let err = css::parse(&css("--bg-a: #fff; --bg-b: #000;", "--bg-a: #fff;"))
        .err()
        .unwrap();
    assert!(err.contains("bg-b"), "{err}");
    let err = css::parse(&css("--bg-a: red;", "--bg-a: #fff;"))
        .err()
        .unwrap();
    assert!(err.contains("--bg-a") && err.contains("red"), "{err}");
    let err = css::parse(&css("--bg-a: var(--nope);", "--bg-a: #fff;"))
        .err()
        .unwrap();
    assert!(err.contains("nope"), "{err}");

    let ok = css::parse(&css(
        "--bg-a: #abc; --bg-b: var(--bg-a);",
        "--bg-b: #0000; --bg-a: #11223344;",
    ))
    .unwrap();
    assert_eq!(
        ok.light,
        [("bg-a".into(), 0xaabbccff), ("bg-b".into(), 0xaabbccff)]
    );
    assert_eq!(
        ok.dark,
        [("bg-a".into(), 0x11223344), ("bg-b".into(), 0x00000000)]
    );
}

#[gpui_kit::test]
fn kit_roles_follow_the_tokens_across_mode_changes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(super::init);
    let roles = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            let theme = cx.theme();
            (
                theme.mode,
                theme.background,
                theme.border,
                theme.primary,
                theme.danger,
                theme.radius,
            )
        })
    };
    let expect = |mode, t: &super::Tokens| {
        (
            mode,
            hsla(t.bg_base),
            hsla(t.stroke_weak),
            hsla(t.text_brand),
            hsla(t.text_error),
            gpui_kit::px(8. * RADIUS_FACTOR),
        )
    };

    assert_eq!(roles(cx), expect(ThemeMode::Dark, &DARK));
    cx.update(|cx| Theme::change(ThemeMode::Light, None, cx));
    assert_eq!(roles(cx), expect(ThemeMode::Light, &LIGHT));
    cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));
    assert_eq!(roles(cx), expect(ThemeMode::Dark, &DARK));
}
