//! Reads the semantic color tokens out of the web's `globals.css`.
//! Shared by `build.rs` (codegen) and the unit tests, so it stays std-only.

use std::collections::BTreeMap;

pub struct Tokens {
    pub light: Vec<(String, u32)>,
    pub dark: Vec<(String, u32)>,
    pub radius_factor: f32,
}

pub fn parse(css: &str) -> Result<Tokens, String> {
    let css = strip_comments(css);
    let light = block(&css, ":root")?;
    let dark = block(&css, ".dark")?;

    let light_names: Vec<&str> = light.iter().map(|(name, _)| name.as_str()).collect();
    let dark_names: Vec<&str> = dark.iter().map(|(name, _)| name.as_str()).collect();
    let only_light: Vec<_> = light_names
        .iter()
        .filter(|n| !dark_names.contains(n))
        .collect();
    let only_dark: Vec<_> = dark_names
        .iter()
        .filter(|n| !light_names.contains(n))
        .collect();
    if !only_light.is_empty() || !only_dark.is_empty() {
        return Err(format!(
            "light and dark token sets differ. only in :root: {only_light:?}. only in .dark: {only_dark:?}"
        ));
    }

    let dark = light
        .iter()
        .map(|(name, _)| {
            dark.iter()
                .find(|(n, _)| n == name)
                .cloned()
                .expect("same set")
        })
        .collect();
    Ok(Tokens {
        light,
        dark,
        radius_factor: radius_factor(&css)?,
    })
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .find("*/")
            .map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

/// The declarations of the one rule whose selector is exactly `selector`.
fn block(css: &str, selector: &str) -> Result<Vec<(String, u32)>, String> {
    let mut bodies = Vec::new();
    for (open, _) in css.match_indices('{') {
        let head = &css[..open];
        let start = head.rfind(['{', '}', ';']).map_or(0, |i| i + 1);
        if head[start..].trim() != selector {
            continue;
        }
        let body = &css[open + 1..];
        let close = body
            .find('}')
            .ok_or_else(|| format!("unclosed `{selector}` block"))?;
        if body[..close].contains('{') {
            return Err(format!("`{selector}` block has a nested rule"));
        }
        bodies.push(&body[..close]);
    }
    let [body] = bodies[..] else {
        return Err(format!(
            "expected exactly one `{selector}` block, found {}",
            bodies.len()
        ));
    };

    let mut raw = Vec::new();
    for decl in body.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        let Some(decl) = decl.strip_prefix("--") else {
            continue;
        };
        let (name, value) = decl
            .split_once(':')
            .ok_or_else(|| format!("`{selector}`: malformed declaration `--{decl}`"))?;
        let name = name.trim();
        let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid {
            return Err(format!(
                "`{selector}`: token name `--{name}` is not [a-z0-9-]"
            ));
        }
        raw.push((name, value.trim()));
    }

    let lookup: BTreeMap<&str, &str> = raw.iter().copied().collect();
    if lookup.len() != raw.len() {
        return Err(format!("`{selector}` declares a token twice"));
    }
    raw.iter()
        .map(|&(name, value)| {
            resolve(value, &lookup, 0)
                .map(|color| (name.to_string(), color))
                .map_err(|e| format!("`{selector}` --{name}: {e}"))
        })
        .collect()
}

/// A hex color, or a `var()` to another token in the same block.
fn resolve(value: &str, block: &BTreeMap<&str, &str>, depth: usize) -> Result<u32, String> {
    if let Some(hex) = value.strip_prefix('#') {
        return parse_hex(hex)
            .ok_or_else(|| format!("`{value}` is not #rgb, #rgba, #rrggbb or #rrggbbaa"));
    }
    if let Some(target) = value
        .strip_prefix("var(--")
        .and_then(|v| v.strip_suffix(')'))
    {
        if depth > 16 {
            return Err(format!("`{value}`: var() chain too deep"));
        }
        let next = block
            .get(target.trim())
            .ok_or_else(|| format!("`{value}` names no token in the same block"))?;
        return resolve(next, block, depth + 1);
    }
    Err(format!("`{value}` is not a hex color or var() to one"))
}

fn parse_hex(hex: &str) -> Option<u32> {
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let full = match hex.len() {
        3 | 4 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 | 8 => hex.to_string(),
        _ => return None,
    };
    let rgba = if full.len() == 6 { full + "ff" } else { full };
    u32::from_str_radix(&rgba, 16).ok()
}

fn radius_factor(css: &str) -> Result<f32, String> {
    let mut found = css.match_indices("--radius-factor:").map(|(i, decl)| {
        let value = &css[i + decl.len()..];
        value[..value.find(';').unwrap_or(value.len())].trim()
    });
    match (found.next(), found.next()) {
        (Some(value), None) => value
            .parse()
            .map_err(|_| format!("--radius-factor `{value}` is not a number")),
        _ => Err("expected exactly one --radius-factor declaration".into()),
    }
}
