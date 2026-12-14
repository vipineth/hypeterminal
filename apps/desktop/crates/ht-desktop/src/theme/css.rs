//! Reads the semantic color tokens out of the web's `globals.css`.
//! Shared by `build.rs` (codegen) and the unit tests, so it stays std-only.

use std::collections::BTreeMap;

pub struct Tokens {
    pub light: Vec<(String, u32)>,
    pub dark: Vec<(String, u32)>,
    pub radius_factor: f32,
}

#[allow(dead_code)] // build.rs only layers; tests read one file on its own.
pub fn parse(css: &str) -> Result<Tokens, String> {
    parse_layered(&[css])
}

/// Reads `:root` and `.dark` from each source in cascade order; a later source's value wins.
/// `var()` resolves against the merged block, so an override may point at a base token.
pub fn parse_layered(sources: &[&str]) -> Result<Tokens, String> {
    let sources: Vec<String> = sources.iter().map(|css| strip_comments(css)).collect();
    let light = merged(&sources, ":root")?;
    let dark = merged(&sources, ".dark")?;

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
        radius_factor: radius_factor(&sources[0])?,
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

fn merged(sources: &[String], selector: &str) -> Result<Vec<(String, u32)>, String> {
    let mut raw: Vec<(&str, &str)> = Vec::new();
    for css in sources {
        for (name, value) in block(css, selector)? {
            match raw.iter_mut().find(|(n, _)| *n == name) {
                Some(slot) => slot.1 = value,
                None => raw.push((name, value)),
            }
        }
    }
    let lookup: BTreeMap<&str, &str> = raw.iter().copied().collect();
    raw.iter()
        .map(|&(name, value)| {
            resolve(value, &lookup, 0)
                .map(|color| (name.to_string(), color))
                .map_err(|e| format!("`{selector}` --{name}: {e}"))
        })
        .collect()
}

/// The raw declarations of the one rule whose selector is exactly `selector`.
fn block<'a>(css: &'a str, selector: &str) -> Result<Vec<(&'a str, &'a str)>, String> {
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
    if bodies.is_empty() {
        return Err(format!("no `{selector}` block"));
    }

    let mut raw = Vec::new();
    let decls = bodies.iter().flat_map(|body| body.split(';'));
    for decl in decls.map(str::trim).filter(|d| !d.is_empty()) {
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
        let value = value.trim();
        // Layout values such as `--sat: env(safe-area-inset-top)` share the block; not colors.
        if value.starts_with("env(") {
            continue;
        }
        raw.push((name, value));
    }

    let unique: BTreeMap<&str, &str> = raw.iter().copied().collect();
    if unique.len() != raw.len() {
        return Err(format!("`{selector}` declares a token twice"));
    }
    Ok(raw)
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
    if let Some(args) = value
        .strip_prefix("rgba(")
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_rgba(args).ok_or_else(|| format!("`{value}` is not rgba(r, g, b, a)"));
    }
    Err(format!(
        "`{value}` is not a hex color, rgba() or var() to one"
    ))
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

fn parse_rgba(args: &str) -> Option<u32> {
    let parts: Vec<&str> = args.split(',').map(str::trim).collect();
    let [r, g, b, a] = parts[..] else {
        return None;
    };
    let channel = |v: &str| v.parse::<u8>().ok().map(u32::from);
    let alpha: f32 = a.parse().ok().filter(|a| (0.0..=1.0).contains(a))?;
    let alpha = (alpha * 255.0).round() as u32;
    Some(channel(r)? << 24 | channel(g)? << 16 | channel(b)? << 8 | alpha)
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
