//! big.js 7 (`apps/terminal` pins it) as a value type: the same digits, the same signs of zero,
//! the same rounding, so every amount the web app computes comes out here byte for byte.
//! Each algorithm is a line-by-line port of `node_modules/big.js/big.mjs` with the default
//! configuration (`DP = 20`, `RM = 1`, `NE = -7`, `PE = 21`, not strict). Every big.js
//! calculation in the crate runs through this one type.

use std::cmp::Ordering;
use std::fmt;

use crate::js;

/// `Big.DP`: decimal places of a quotient.
const DP: i64 = 20;
/// `Big.NE` and `Big.PE`: exponents at which `toString` switches to exponential notation.
const NE: i64 = -7;
const PE: i64 = 21;
/// Exponents past this many digits only come from absurd strings; clamping keeps them finite.
const MAX_EXPONENT: i64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    Down,
    HalfUp,
    HalfEven,
    Up,
}

/// `[big.js] Invalid number`, or a JS number that is NaN or infinite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidNumber;

impl fmt::Display for InvalidNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[big.js] Invalid number")
    }
}

impl std::error::Error for InvalidNumber {}

/// `s * 0.c[0]c[1]... * 10^(e + 1)`; zero is `c == [0]`, `e == 0`, with either sign.
/// Equality and order are by value, like `eq` and `cmp`: minus zero equals zero.
#[derive(Debug, Clone)]
pub struct Big {
    s: i8,
    e: i64,
    c: Vec<u8>,
}

impl Big {
    pub fn zero() -> Self {
        Self {
            s: 1,
            e: 0,
            c: vec![0],
        }
    }

    pub fn from_int(n: i64) -> Self {
        Self::parse(&n.to_string()).expect("an integer is numeric")
    }

    /// `new Big(string)`: the `NUMERIC` grammar, untrimmed.
    pub fn parse(text: &str) -> Result<Self, InvalidNumber> {
        if !is_numeric(text) {
            return Err(InvalidNumber);
        }
        let (s, n) = match text.strip_prefix('-') {
            Some(rest) => (-1, rest),
            None => (1, text),
        };
        let mut digits: Vec<u8> = Vec::with_capacity(n.len());
        let mut point = None;
        let mut exponent = None;
        for (at, b) in n.bytes().enumerate() {
            match b {
                b'.' => point = Some(digits.len() as i64),
                b'e' | b'E' => {
                    exponent = Some(&n[at + 1..]);
                    break;
                }
                _ => digits.push(b - b'0'),
            }
        }
        let mut e = point.unwrap_or(digits.len() as i64);
        if let Some(exponent) = exponent {
            let value = exponent
                .parse::<i64>()
                .unwrap_or(if exponent.starts_with('-') {
                    -MAX_EXPONENT
                } else {
                    MAX_EXPONENT
                });
            e += value.clamp(-MAX_EXPONENT, MAX_EXPONENT);
        }
        let leading = digits.iter().take_while(|&&d| d == 0).count();
        if leading == digits.len() {
            return Ok(Self {
                s,
                e: 0,
                c: vec![0],
            });
        }
        let trailing = digits.iter().rev().take_while(|&&d| d == 0).count();
        Ok(Self {
            s,
            e: e - leading as i64 - 1,
            c: digits[leading..digits.len() - trailing].to_vec(),
        })
    }

    /// `new Big(number)`: `String(n)`, keeping minus zero.
    pub fn from_f64(n: f64) -> Result<Self, InvalidNumber> {
        if !n.is_finite() {
            return Err(InvalidNumber);
        }
        if n == 0.0 {
            return Self::parse(if n.is_sign_negative() { "-0" } else { "0" });
        }
        // Shortest round-trip digits, the same ones `String(n)` prints.
        Self::parse(&format!("{n:e}"))
    }

    /// `toBig` from `lib/trade/numbers.ts`: trimmed, empty or invalid is `None`.
    pub fn to_big(text: &str) -> Option<Self> {
        let trimmed = js::trim(text);
        if trimmed.is_empty() {
            return None;
        }
        Self::parse(trimmed).ok()
    }

    /// `toSafeBig`: [`Big::to_big`], or zero.
    pub fn safe(text: &str) -> Self {
        Self::to_big(text).unwrap_or_else(Self::zero)
    }

    /// `toSafeBig` of an optional string.
    pub fn safe_opt(text: Option<&str>) -> Self {
        text.map_or_else(Self::zero, Self::safe)
    }

    fn is_nonzero(&self) -> bool {
        self.c[0] != 0
    }

    pub fn is_zero(&self) -> bool {
        !self.is_nonzero()
    }

    /// big.js `x.e`: the power of ten of the leading digit, 0 for zero.
    pub fn exponent(&self) -> i64 {
        self.e
    }

    pub fn abs(&self) -> Self {
        Self {
            s: 1,
            ..self.clone()
        }
    }

    pub fn plus(&self, y: &Self) -> Self {
        let x = self;
        let mut y = y.clone();
        if x.s != y.s {
            y.s = -y.s;
            return x.minus(&y);
        }
        if x.c[0] == 0 || y.c[0] == 0 {
            if y.c[0] == 0 {
                if x.c[0] != 0 {
                    y = x.clone();
                } else {
                    y.s = x.s;
                }
            }
            return y;
        }
        let mut xc = x.c.clone();
        let mut yc = std::mem::take(&mut y.c);
        let mut ye = y.e;
        let e = x.e - y.e;
        if e > 0 {
            ye = x.e;
            prepend_zeros(&mut yc, e);
        } else if e < 0 {
            prepend_zeros(&mut xc, -e);
        }
        if xc.len() < yc.len() {
            std::mem::swap(&mut xc, &mut yc);
        }
        let mut carry = 0;
        for i in (0..yc.len()).rev() {
            let sum = xc[i] + yc[i] + carry;
            carry = sum / 10;
            xc[i] = sum % 10;
        }
        if carry > 0 {
            xc.insert(0, carry);
            ye += 1;
        }
        trim_trailing_zeros(&mut xc);
        y.c = xc;
        y.e = ye;
        y
    }

    pub fn minus(&self, y: &Self) -> Self {
        let x = self;
        let mut y = y.clone();
        let (a, b) = (x.s, y.s);
        if a != b {
            y.s = -b;
            return x.plus(&y);
        }
        let mut xc = x.c.clone();
        let mut yc = y.c.clone();
        let mut ye = y.e;
        if xc[0] == 0 || yc[0] == 0 {
            if yc[0] != 0 {
                y.s = -b;
            } else if xc[0] != 0 {
                y = x.clone();
            } else {
                y.s = 1;
            }
            return y;
        }
        let mut shift = x.e - ye;
        let xlty;
        if shift != 0 {
            xlty = shift < 0;
            if xlty {
                shift = -shift;
                prepend_zeros(&mut xc, shift);
            } else {
                ye = x.e;
                prepend_zeros(&mut yc, shift);
            }
        } else {
            let mut less = xc.len() < yc.len();
            for (p, q) in xc.iter().zip(&yc) {
                if p != q {
                    less = p < q;
                    break;
                }
            }
            xlty = less;
            shift = 0;
        }
        if xlty {
            std::mem::swap(&mut xc, &mut yc);
            y.s = -y.s;
        }
        if yc.len() > xc.len() {
            xc.resize(yc.len(), 0);
        }
        let start = usize::try_from(shift).unwrap_or(usize::MAX);
        for j in (start..yc.len()).rev() {
            if xc[j] < yc[j] {
                let mut i = j;
                while i > 0 {
                    i -= 1;
                    if xc[i] != 0 {
                        break;
                    }
                    xc[i] = 9;
                }
                xc[i] -= 1;
                xc[j] += 10;
            }
            xc[j] -= yc[j];
        }
        trim_trailing_zeros(&mut xc);
        let leading = xc.iter().take_while(|&&d| d == 0).count();
        xc.drain(..leading);
        ye -= leading as i64;
        if xc.is_empty() {
            y.s = 1;
            xc = vec![0];
            ye = 0;
        }
        y.c = xc;
        y.e = ye;
        y
    }

    pub fn times(&self, y: &Self) -> Self {
        let s = if self.s == y.s { 1 } else { -1 };
        if self.c[0] == 0 || y.c[0] == 0 {
            return Self {
                s,
                e: 0,
                c: vec![0],
            };
        }
        let (mut xc, mut yc) = (&self.c, &y.c);
        if xc.len() < yc.len() {
            std::mem::swap(&mut xc, &mut yc);
        }
        let (a, b) = (xc.len(), yc.len());
        let mut e = self.e + y.e;
        let mut c = vec![0u32; a + b];
        let mut carry = 0;
        for i in (0..b).rev() {
            carry = 0;
            let mut j = a + i;
            while j > i {
                let sum = c[j] + u32::from(yc[i]) * u32::from(xc[j - i - 1]) + carry;
                c[j] = sum % 10;
                carry = sum / 10;
                j -= 1;
            }
            c[j] = carry;
        }
        if carry > 0 {
            e += 1;
        } else {
            c.remove(0);
        }
        let mut c: Vec<u8> = c.into_iter().map(|d| d as u8).collect();
        trim_trailing_zeros(&mut c);
        Self { s, e, c }
    }

    /// `x.div(y)` to [`DP`] decimal places, half up. `None` for a zero divisor, where big.js throws.
    pub fn div(&self, y: &Self) -> Option<Self> {
        self.div_rm(y, Rounding::HalfUp)
    }

    /// `x.div(y)` under a constructor whose `RM` is `rm`.
    pub fn div_rm(&self, y: &Self, rm: Rounding) -> Option<Self> {
        let a = &self.c;
        let b = &y.c;
        let k_sign = if self.s == y.s { 1 } else { -1 };
        if b[0] == 0 {
            return None;
        }
        if a[0] == 0 {
            return Some(Self {
                s: k_sign,
                e: 0,
                c: vec![0],
            });
        }
        let bl = b.len();
        let al = a.len();
        let bz: Vec<u8> = std::iter::once(0).chain(b.iter().copied()).collect();
        let mut ai = bl;
        // `None` is JS `undefined`: the dividend ran out.
        let mut r: Vec<Option<i32>> = a[..bl.min(al)]
            .iter()
            .map(|&d| Some(i32::from(d)))
            .collect();
        while r.len() < bl {
            r.push(Some(0));
        }
        let mut qc: Vec<u8> = Vec::new();
        let mut e = self.e - y.e;
        let mut p = DP + e + 1;
        let mut k = p.max(0);
        let digit = |v: Option<i32>| v.unwrap_or(0);
        loop {
            let mut n = 0;
            let mut cmp = 0;
            while n < 10 {
                let rl = r.len();
                cmp = if bl != rl {
                    if bl > rl { 1 } else { -1 }
                } else {
                    let mut c = 0;
                    for ri in 0..bl {
                        let rv = digit(r[ri]);
                        if i32::from(b[ri]) != rv {
                            c = if i32::from(b[ri]) > rv { 1 } else { -1 };
                            break;
                        }
                    }
                    c
                };
                if cmp >= 0 {
                    break;
                }
                let bt: &[u8] = if rl == bl { b } else { &bz };
                let mut rl = rl;
                while rl > 0 {
                    rl -= 1;
                    if digit(r[rl]) < i32::from(bt[rl]) {
                        let mut ri = rl;
                        while ri > 0 {
                            ri -= 1;
                            if digit(r[ri]) != 0 {
                                break;
                            }
                            r[ri] = Some(9);
                        }
                        r[ri] = Some(digit(r[ri]) - 1);
                        r[rl] = Some(digit(r[rl]) + 10);
                    }
                    r[rl] = Some(digit(r[rl]) - i32::from(bt[rl]));
                }
                while !r.is_empty() && digit(r[0]) == 0 {
                    r.remove(0);
                }
                n += 1;
            }
            qc.push(if cmp != 0 { n } else { n + 1 } as u8);
            let next = a.get(ai).map(|&d| i32::from(d));
            if r.first().is_some_and(|&v| digit(v) != 0) && cmp != 0 {
                r.push(Some(next.unwrap_or(0)));
            } else {
                r = vec![next];
            }
            let more_dividend = ai < al;
            ai += 1;
            if !(more_dividend || r.first().is_some_and(Option::is_some)) {
                break;
            }
            if k == 0 {
                break;
            }
            k -= 1;
        }
        let qi = qc.len() as i64;
        if qc[0] == 0 && qi != 1 {
            qc.remove(0);
            e -= 1;
            p -= 1;
        }
        let mut q = Self {
            s: k_sign,
            e,
            c: qc,
        };
        if qi > p {
            round(&mut q, p, rm, r.first().is_some_and(Option::is_some));
        }
        Some(q)
    }

    /// `x.round(dp, rm)`.
    pub fn round(&self, dp: i64, rm: Rounding) -> Self {
        let mut x = self.clone();
        round(&mut x, dp + self.e + 1, rm, false);
        x
    }

    /// `x.prec(sd, rm)`: to `sd` significant digits.
    pub fn prec(&self, sd: i64, rm: Rounding) -> Self {
        let mut x = self.clone();
        round(&mut x, sd, rm, false);
        x
    }

    /// `x.toFixed()`: plain notation, every digit.
    pub fn to_fixed(&self) -> String {
        stringify(self, false, self.is_nonzero())
    }

    /// `x.toFixed(dp)`, half up. The sign comes from the value before rounding, so
    /// `Big("-0.001").toFixed(2)` is `"-0.00"`.
    pub fn to_fixed_dp(&self, dp: u32) -> String {
        self.to_fixed_dp_rm(dp, Rounding::HalfUp)
    }

    pub fn to_fixed_dp_rm(&self, dp: u32, rm: Rounding) -> String {
        let nonzero = self.is_nonzero();
        let mut x = self.clone();
        let sd = i64::from(dp) + x.e + 1;
        round(&mut x, sd, rm, false);
        let len = i64::from(dp) + x.e + 1;
        while (x.c.len() as i64) < len {
            x.c.push(0);
        }
        stringify(&x, false, nonzero)
    }

    /// `x.toString()`: exponential below `1e-7` and from `1e21`, like a JS number.
    pub fn to_js_string(&self) -> String {
        stringify(self, self.e <= NE || self.e >= PE, self.is_nonzero())
    }

    /// `x.toNumber()`.
    pub fn to_number(&self) -> f64 {
        stringify(self, true, true).parse().unwrap_or(f64::NAN)
    }
}

impl Ord for Big {
    fn cmp(&self, y: &Self) -> Ordering {
        let (xc, yc) = (&self.c, &y.c);
        let (i, j) = (self.s, y.s);
        if xc[0] == 0 || yc[0] == 0 {
            let sign = if xc[0] == 0 {
                if yc[0] == 0 { 0 } else { -j }
            } else {
                i
            };
            return sign.cmp(&0);
        }
        if i != j {
            return i.cmp(&0);
        }
        let isneg = i < 0;
        let flip = |greater: bool| {
            if greater ^ isneg {
                Ordering::Greater
            } else {
                Ordering::Less
            }
        };
        if self.e != y.e {
            return flip(self.e > y.e);
        }
        for (a, b) in xc.iter().zip(yc) {
            if a != b {
                return flip(a > b);
            }
        }
        if xc.len() == yc.len() {
            Ordering::Equal
        } else {
            flip(xc.len() > yc.len())
        }
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Big {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Big {}

impl fmt::Display for Big {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_js_string())
    }
}

/// `/^-?(\d+(\.\d*)?|\.\d+)(e[+-]?\d+)?$/i`.
fn is_numeric(text: &str) -> bool {
    let text = text.strip_prefix('-').unwrap_or(text);
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let all_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = match mantissa.split_once('.') {
        Some((int, frac)) => {
            all_digits(int) && all_digits(frac) && !(int.is_empty() && frac.is_empty())
        }
        None => !mantissa.is_empty() && all_digits(mantissa),
    };
    let exponent_ok = exponent.is_none_or(|exponent| {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        !digits.is_empty() && all_digits(digits)
    });
    mantissa_ok && exponent_ok
}

fn prepend_zeros(digits: &mut Vec<u8>, count: i64) {
    let count = usize::try_from(count).unwrap_or(0);
    digits.splice(0..0, std::iter::repeat_n(0, count));
}

fn trim_trailing_zeros(digits: &mut Vec<u8>) {
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }
}

/// big.js `round(x, sd, rm, more)`: to `sd` significant digits.
fn round(x: &mut Big, sd: i64, rm: Rounding, more: bool) {
    let xc = &mut x.c;
    if sd < 1 {
        let first = xc[0];
        let second = xc.get(1);
        let up = (rm == Rounding::Up && (more || first != 0))
            || (sd == 0
                && ((rm == Rounding::HalfUp && first >= 5)
                    || (rm == Rounding::HalfEven
                        && (first > 5 || (first == 5 && (more || second.is_some()))))));
        xc.truncate(1);
        if up {
            x.e = x.e - sd + 1;
            xc[0] = 1;
        } else {
            xc[0] = 0;
            x.e = 0;
        }
    } else if (sd as usize) < xc.len() {
        let sd = sd as usize;
        let next = xc[sd];
        let up = match rm {
            Rounding::Down => false,
            Rounding::HalfUp => next >= 5,
            Rounding::HalfEven => {
                next > 5 || (next == 5 && (more || xc.get(sd + 1).is_some() || xc[sd - 1] & 1 == 1))
            }
            Rounding::Up => more || xc[0] != 0,
        };
        xc.truncate(sd);
        if up {
            let mut at = sd;
            loop {
                at -= 1;
                xc[at] += 1;
                if xc[at] <= 9 {
                    break;
                }
                xc[at] = 0;
                if at == 0 {
                    x.e += 1;
                    xc.insert(0, 1);
                    break;
                }
            }
        }
        while xc.len() > 1 && xc.last() == Some(&0) {
            xc.pop();
        }
    }
}

/// big.js `stringify(x, doExponential, isNonzero)`.
fn stringify(x: &Big, exponential: bool, nonzero: bool) -> String {
    let digits: String = x.c.iter().map(|&d| char::from(b'0' + d)).collect();
    let n = digits.len() as i64;
    let e = x.e;
    let body = if exponential {
        let mut s = digits[..1].to_owned();
        if n > 1 {
            s.push('.');
            s.push_str(&digits[1..]);
        }
        s.push_str(if e < 0 { "e" } else { "e+" });
        s.push_str(&e.to_string());
        s
    } else if e < 0 {
        format!("0.{}{digits}", "0".repeat((-e - 1) as usize))
    } else if e + 1 > n {
        format!("{digits}{}", "0".repeat((e + 1 - n) as usize))
    } else if e + 1 < n {
        let at = (e + 1) as usize;
        format!("{}.{}", &digits[..at], &digits[at..])
    } else {
        digits
    };
    if x.s < 0 && nonzero {
        format!("-{body}")
    } else {
        body
    }
}

/// `Number.prototype.toString()` for a finite number.
pub fn js_number_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    Big::from_f64(n).map_or_else(
        |_| "NaN".into(),
        |big| {
            if big.is_zero() {
                "0".into()
            } else {
                big.to_js_string()
            }
        },
    )
}

/// `Number.prototype.toFixed(digits)`: the exact binary value rounded half away from zero,
/// or `String(n)` from `1e21` up.
pub fn js_number_to_fixed(n: f64, digits: u32) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return js_number_string(n);
    }
    // 1100 places print every binary fraction digit exactly.
    let exact = Big::parse(&format!("{:.1100}", n.abs())).expect("finite number");
    let fixed = exact.to_fixed_dp(digits);
    if n < 0.0 { format!("-{fixed}") } else { fixed }
}

/// `Math.round`: half toward positive infinity.
pub fn js_math_round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 { floor + 1.0 } else { floor }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn big(text: &str) -> Big {
        Big::parse(text).unwrap()
    }

    #[test]
    fn keeps_the_sign_of_rounded_away_values() {
        assert_eq!(big("-0.001").to_fixed_dp(2), "-0.00");
        assert_eq!(big("-0").to_fixed(), "0");
        assert_eq!(big("1").minus(&big("1")).to_fixed(), "0");
    }

    #[test]
    fn parses_and_prints_like_big_js() {
        for (input, fixed) in [
            ("4.2e3", "4200"),
            ("4.2E-3", "0.0042"),
            (".5", "0.5"),
            ("5.", "5"),
            ("-000123.4500", "-123.45"),
            ("-0", "0"),
            ("1e-7", "0.0000001"),
        ] {
            assert_eq!(big(input).to_fixed(), fixed, "{input}");
        }
        for invalid in ["", " 1", "+5", "1e", "e5", "0x10", "NaN", "1.2.3", "."] {
            assert_eq!(Big::parse(invalid), Err(InvalidNumber), "{invalid:?}");
        }
        assert_eq!(big("1.5").to_fixed_dp(2), "1.50");
        assert_eq!(big("-0.5").to_fixed_dp(2), "-0.50");
        assert_eq!(Big::zero().to_fixed_dp(2), "0.00");
        assert_eq!(Big::from_int(-42).to_fixed(), "-42");
    }

    #[test]
    fn divides_to_twenty_places() {
        assert_eq!(
            big("1").div(&big("3")).unwrap().to_fixed(),
            "0.33333333333333333333"
        );
        assert_eq!(
            big("2").div(&big("3")).unwrap().to_fixed(),
            "0.66666666666666666667"
        );
        let down = big("2").div_rm(&big("3"), Rounding::Down).unwrap();
        assert_eq!(down.to_fixed(), "0.66666666666666666666");
        let up = big("-1").div_rm(&big("3"), Rounding::Up).unwrap();
        assert_eq!(up.to_fixed(), "-0.33333333333333333334");
        assert_eq!(big("1").div(&big("0")), None);
    }

    #[test]
    fn rounds_in_each_mode() {
        assert_eq!(big("2.5").round(0, Rounding::HalfUp).to_fixed(), "3");
        assert_eq!(big("-2.5").round(0, Rounding::HalfUp).to_fixed(), "-3");
        assert_eq!(big("-2.5").round(0, Rounding::Down).to_fixed(), "-2");
        assert_eq!(big("2.01").round(1, Rounding::Up).to_fixed(), "2.1");
        assert_eq!(big("123456.7").prec(5, Rounding::Up).to_fixed(), "123460");
        assert_eq!(big("9.99999").prec(5, Rounding::Up).to_fixed(), "10");
    }

    #[test]
    fn converts_numbers_like_js() {
        assert_eq!(Big::from_f64(25.5).unwrap().to_fixed(), "25.5");
        assert_eq!(Big::from_f64(0.1).unwrap().to_fixed(), "0.1");
        assert_eq!(
            Big::from_f64(1e21).unwrap().to_fixed(),
            "1".to_owned() + &"0".repeat(21)
        );
        assert!(Big::from_f64(f64::NAN).is_err());
        assert_eq!(big("0.1").to_number(), 0.1);
    }

    #[test]
    fn clamps_absurd_exponents() {
        assert_eq!(big("1e99999999999999999999").exponent(), MAX_EXPONENT);
        assert_eq!(
            big("1e-99999999999999999999")
                .round(3, Rounding::Up)
                .to_fixed(),
            "0.001"
        );
    }
}
