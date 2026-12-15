//! `atob`, after `fromBase64Url` pads its input: the WHATWG forgiving-base64 decode, whose bytes
//! become one Latin-1 char each (not UTF-8), as JS strings hold them.

/// `atob(value.padEnd(…, "="))`. Padding counts UTF-16 units before whitespace is dropped, as JS does.
pub fn atob(value: &str) -> Option<String> {
    let units = value.encode_utf16().count();
    let padded = format!("{value}{}", "=".repeat((4 - units % 4) % 4));
    forgiving_decode(&padded).map(|bytes| bytes.into_iter().map(char::from).collect())
}

fn forgiving_decode(input: &str) -> Option<Vec<u8>> {
    let mut data: Vec<u8> = Vec::with_capacity(input.len());
    for c in input.chars() {
        if matches!(c, '\t' | '\n' | '\u{c}' | '\r' | ' ') {
            continue;
        }
        data.push(u8::try_from(c).ok().filter(u8::is_ascii)?);
    }
    if data.len().is_multiple_of(4) {
        let pad = if data.ends_with(b"==") {
            2
        } else {
            usize::from(data.ends_with(b"="))
        };
        data.truncate(data.len() - pad);
    }
    if data.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in data {
        buffer = (buffer << 6) | sextet(byte)?;
        bits += 6;
        if bits == 24 {
            out.extend_from_slice(&buffer.to_be_bytes()[1..]);
            (buffer, bits) = (0, 0);
        }
    }
    match bits {
        12 => out.push((buffer >> 4) as u8),
        18 => out.extend_from_slice(&((buffer >> 2) as u16).to_be_bytes()),
        _ => {}
    }
    Some(out)
}

fn sextet(byte: u8) -> Option<u32> {
    let value = match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    };
    Some(u32::from(value))
}

#[cfg(test)]
mod tests {
    use super::atob;

    #[test]
    fn decodes_like_the_browser() {
        assert_eq!(atob("QQ").as_deref(), Some("A"));
        assert_eq!(atob("QR==").as_deref(), Some("A"), "loose trailing bits");
        assert_eq!(atob("QUJD").as_deref(), Some("ABC"));
        assert_eq!(
            atob("6f8").as_deref(),
            Some("\u{e9}\u{ff}"),
            "one char per byte"
        );
        assert_eq!(atob("Q"), None);
        assert_eq!(atob("QQ=="), Some("A".into()));
        assert_eq!(atob("QQ==="), None);
        assert_eq!(atob("Q*=="), None);
    }
}
