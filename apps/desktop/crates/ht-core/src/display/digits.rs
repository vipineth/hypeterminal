//! Decimal digit strings for `f64`, with the JavaScript semantics the web app's display code
//! relies on: `String(number)`, `Number.prototype.toFixed`, and the big.js string grammar.

/// A finite non-negative number as decimal digits: `0.d1 d2 d3 ... × 10^point`, no leading or
/// trailing zeros. Zero has no digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Digits {
    pub digits: Vec<u8>,
    pub point: i64,
}

impl Digits {
    /// The shortest digits that round-trip to `value` (what JS and ICU start from).
    pub fn shortest(value: f64) -> Self {
        let text = format!("{:e}", value.abs());
        let (mantissa, exponent) = text.split_once('e').expect("LowerExp has an exponent");
        let exponent: i64 = exponent.parse().expect("LowerExp exponent is an integer");
        let digits: Vec<u8> = mantissa
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| b - b'0')
            .collect();
        Self::normalized(digits, exponent + 1)
    }

    fn normalized(mut digits: Vec<u8>, mut point: i64) -> Self {
        while digits.last() == Some(&0) {
            digits.pop();
        }
        let leading = digits.iter().take_while(|&&d| d == 0).count();
        digits.drain(..leading);
        point -= leading as i64;
        if digits.is_empty() {
            point = 0;
        }
        Self { digits, point }
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// ICU's magnitude: the power of ten of the leading digit.
    pub fn magnitude(&self) -> i64 {
        self.point - 1
    }

    /// Multiplies by `10^shift`.
    pub fn shift(&mut self, shift: i64) {
        if !self.is_zero() {
            self.point += shift;
        }
    }

    /// Rounds to `fraction` digits after the point, ties away from zero.
    pub fn round_half_expand(&mut self, fraction: i64) {
        let keep = self.point + fraction;
        if keep >= self.digits.len() as i64 {
            return;
        }
        if keep < 0 {
            *self = Self::normalized(Vec::new(), 0);
            return;
        }
        let keep = keep as usize;
        let up = self.digits[keep] >= 5;
        self.digits.truncate(keep);
        let mut point = self.point;
        if up {
            let mut i = keep;
            loop {
                if i == 0 {
                    self.digits.insert(0, 1);
                    point += 1;
                    break;
                }
                i -= 1;
                if self.digits[i] == 9 {
                    self.digits[i] = 0;
                } else {
                    self.digits[i] += 1;
                    break;
                }
            }
        }
        *self = Self::normalized(std::mem::take(&mut self.digits), point);
    }

    /// Integer digits, then fraction digits padded to at least `min_fraction`.
    pub fn split(&self, min_fraction: usize) -> (String, String) {
        let digit = |i: i64| -> char {
            if i >= 0 && (i as usize) < self.digits.len() {
                char::from(b'0' + self.digits[i as usize])
            } else {
                '0'
            }
        };
        let integer: String = if self.point <= 0 {
            "0".into()
        } else {
            (0..self.point).map(digit).collect()
        };
        let fraction_len = (self.digits.len() as i64 - self.point).max(min_fraction as i64);
        let fraction = (self.point..self.point + fraction_len).map(digit).collect();
        (integer, fraction)
    }
}

/// `String(number)`.
pub fn js_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if value == 0.0 {
        return "0".into();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let Digits { digits, point: n } = Digits::shortest(value);
    let k = digits.len() as i64;
    let text: String = digits.iter().map(|d| char::from(b'0' + d)).collect();
    let body = if k <= n && n <= 21 {
        format!("{text}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &text[..n as usize], &text[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{text}", "0".repeat((-n) as usize))
    } else {
        let exponent = n - 1;
        let sign = if exponent < 0 { '-' } else { '+' };
        let mantissa = if k == 1 {
            text
        } else {
            format!("{}.{}", &text[..1], &text[1..])
        };
        format!("{mantissa}e{sign}{}", exponent.abs())
    };
    format!("{sign}{body}")
}

/// `Number.prototype.toFixed(fraction)` for `fraction <= 100`: exact binary value, ties up.
pub fn js_to_fixed(value: f64, fraction: usize) -> String {
    if !value.is_finite() || value.abs() >= 1e21 {
        return js_string(value);
    }
    let exact = format!("{:.1074}", value.abs());
    let (integer, decimals) = exact.split_once('.').expect("fixed precision has a point");
    let mut digits: Vec<u8> = integer
        .bytes()
        .chain(decimals.bytes().take(fraction))
        .map(|b| b - b'0')
        .collect();
    if decimals.as_bytes()[fraction] >= b'5' {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, 1);
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let text: String = digits.iter().map(|d| char::from(b'0' + d)).collect();
    let split = text.len() - fraction;
    let body = if fraction == 0 {
        text
    } else {
        format!("{}.{}", &text[..split], &text[split..])
    };
    if value < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// big.js accepts `-?(\d+(\.\d*)?|\.\d+)(e[+-]?\d+)?`, case-insensitive `e`.
pub fn is_big_numeric(text: &str) -> bool {
    let text = text.strip_prefix('-').unwrap_or(text);
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let (integer, fraction) = match mantissa.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (mantissa, None),
    };
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = all_digits(integer)
        && fraction.is_none_or(all_digits)
        && (!integer.is_empty() || fraction.is_some_and(|f| !f.is_empty()));
    let exponent_ok = exponent.is_none_or(|e| {
        let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
        !digits.is_empty() && all_digits(digits)
    });
    mantissa_ok && exponent_ok
}

/// `toNumber` in `apps/terminal/src/lib/trade/numbers.ts`: a trimmed big.js number that is
/// finite as an `f64`.
pub fn big_to_number(text: &str) -> Option<f64> {
    let text = crate::js::trim(text);
    if text.is_empty() || !is_big_numeric(text) {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    value.is_finite().then_some(value)
}
