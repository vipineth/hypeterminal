//! Decimal digits of an `f64`, rounded the way ICU rounds for `Intl.NumberFormat`.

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
