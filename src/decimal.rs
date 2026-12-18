//! A decimal number as .NET's `System.Decimal` holds it (a 96-bit integer and a scale of 0 to 28), made from text
//! the way .NET makes one: `decimal.TryParse` for strings and `JsonElement.TryGetDecimal` for JSON numbers, with the
//! same rounding of digits past the 28th and the same trailing zeros ("1.50" stays 1.50).

use std::cmp::Ordering;
use std::fmt;

/// A decimal number: an integer of up to 96 bits and a scale (the digits after the point), as .NET's `decimal`.
/// It keeps the zeros written after the point: "1.50" is 150 with scale 2 and prints as `1.50`; it equals 1.5.
#[derive(Clone, Copy, Debug)]
pub struct Decimal {
    mantissa: u128,
    scale: u8,
    negative: bool,
}

/// The digits that are kept, as .NET's number buffer for decimals keeps them (29 + 1 for rounding).
const MAX_DIGITS: usize = 30;
const MAX_MANTISSA: u128 = (1u128 << 96) - 1;

impl Decimal {
    /// The number `mantissa / 10^scale`, negative when `negative` (and not 0); None when the mantissa needs more
    /// than 96 bits or the scale is over 28.
    pub fn new(mantissa: u128, scale: u8, negative: bool) -> Option<Decimal> {
        (mantissa <= MAX_MANTISSA && scale <= 28).then_some(Decimal {
            mantissa,
            scale,
            negative,
        })
    }

    /// The integer without the point: 150 for 1.50.
    pub fn mantissa(&self) -> u128 {
        self.mantissa
    }

    /// The number of digits after the point: 2 for 1.50.
    pub fn scale(&self) -> u32 {
        self.scale as u32
    }

    /// Whether the number is below zero.
    pub fn is_negative(&self) -> bool {
        self.negative && self.mantissa != 0
    }

    /// The nearest `f64`.
    pub fn to_f64(&self) -> f64 {
        // the text is exact, and Rust reads it to the nearest f64
        self.to_string().parse().unwrap_or(0.0)
    }

    /// `decimal.TryParse(text, NumberStyles.AllowLeadingSign | NumberStyles.AllowDecimalPoint,
    /// CultureInfo.InvariantCulture)`.
    pub(crate) fn parse_invariant(text: &str) -> Option<Decimal> {
        let b = text.as_bytes();
        let mut i = 0;
        let mut n = NumberBuffer::default();
        match b.first() {
            Some(b'-') => {
                n.negative = true;
                i += 1;
            }
            Some(b'+') => i += 1,
            _ => {}
        }
        let mut any = false;
        let mut point = false;
        let mut nonzero = false;
        while i < b.len() {
            let c = b[i];
            if c.is_ascii_digit() {
                any = true;
                if c != b'0' || nonzero {
                    if n.digits.len() < MAX_DIGITS {
                        n.digits.push(c);
                    } else if c != b'0' {
                        n.nonzero_tail = true;
                    }
                    if !point {
                        n.scale += 1;
                    }
                    nonzero = true;
                } else if point {
                    n.scale -= 1;
                }
            } else if c == b'.' && !point {
                point = true;
            } else {
                return None;
            }
            i += 1;
        }
        if !any {
            return None;
        }
        n.to_decimal()
    }

    /// `JsonElement.TryGetDecimal` on the text of a JSON number (`Utf8Parser.TryParse` with an exponent allowed).
    pub(crate) fn parse_json(text: &str) -> Option<Decimal> {
        let s = text.as_bytes();
        let mut n = NumberBuffer::default();
        let mut i = 0;
        if s.first() == Some(&b'-') {
            n.negative = true;
            i += 1;
        }
        while i < s.len() && s[i] == b'0' {
            i += 1;
        }
        let mut digit_count = 0usize;
        let mut tail = 0u8;
        let nonleading_start = i;
        while i < s.len() && s[i].is_ascii_digit() {
            digit_count += 1;
            if digit_count >= MAX_DIGITS {
                tail |= s[i] - b'0';
            }
            i += 1;
        }
        let before = i - nonleading_start;
        n.digits
            .extend_from_slice(&s[nonleading_start..nonleading_start + before.min(MAX_DIGITS)]);
        n.scale = before as i64;
        if s.get(i) == Some(&b'.') {
            i += 1;
            let start = i;
            while i < s.len() && s[i].is_ascii_digit() {
                digit_count += 1;
                if digit_count >= MAX_DIGITS {
                    tail |= s[i] - b'0';
                }
                i += 1;
            }
            let mut copy_from = start;
            if n.digits.is_empty() {
                while copy_from < i && s[copy_from] == b'0' {
                    n.scale -= 1;
                    copy_from += 1;
                }
            }
            let count = (i - copy_from).min(MAX_DIGITS - n.digits.len());
            n.digits.extend_from_slice(&s[copy_from..copy_from + count]);
        }
        n.nonzero_tail = tail != 0;
        if matches!(s.get(i), Some(b'e' | b'E')) {
            i += 1;
            let negative = match s.get(i) {
                Some(b'-') => {
                    i += 1;
                    true
                }
                Some(b'+') => {
                    i += 1;
                    false
                }
                _ => false,
            };
            let mut exponent: u64 = 0;
            while i < s.len() && s[i].is_ascii_digit() {
                exponent = (exponent * 10 + (s[i] - b'0') as u64).min(u32::MAX as u64);
                i += 1;
            }
            let e = exponent as i64;
            n.scale = if negative {
                (n.scale - e).max(i32::MIN as i64)
            } else {
                (n.scale + e).min(i32::MAX as i64)
            };
        }
        n.to_decimal()
    }
}

#[derive(Default)]
struct NumberBuffer {
    digits: Vec<u8>, // ASCII digits without leading zeros, at most MAX_DIGITS
    scale: i64,      // where the point is, counted from the first digit
    negative: bool,
    nonzero_tail: bool, // a digit other than 0 past the kept ones
}

impl NumberBuffer {
    /// Number.TryNumberToDecimal of .NET.
    fn to_decimal(&self) -> Option<Decimal> {
        let d = &self.digits;
        let at = |p: usize| d.get(p).copied().unwrap_or(0);
        let mut p = 0;
        let mut e = self.scale;
        let mut c = at(0);
        if c == 0 {
            return Some(Decimal {
                mantissa: 0,
                scale: (-e).clamp(0, 28) as u8,
                negative: self.negative,
            });
        }
        if e > 29 {
            return None;
        }

        let mut low64: u64 = 0;
        while e > -28 {
            e -= 1;
            low64 = low64 * 10 + (c - b'0') as u64;
            p += 1;
            c = at(p);
            if low64 >= u64::MAX / 10 {
                break;
            }
            if c == 0 {
                while e > 0 {
                    e -= 1;
                    low64 *= 10;
                    if low64 >= u64::MAX / 10 {
                        break;
                    }
                }
                break;
            }
        }

        let mut high: u32 = 0;
        while (e > 0 || (c != 0 && e > -28))
            && (high < u32::MAX / 10
                || (high == u32::MAX / 10
                    && (low64 < 0x9999_9999_9999_9999
                        || (low64 == 0x9999_9999_9999_9999 && c <= b'5'))))
        {
            // times 10
            let tmp_low = (low64 as u32 as u64) * 10;
            let tmp64 = (low64 >> 32) * 10 + (tmp_low >> 32);
            low64 = (tmp_low as u32 as u64) + (tmp64 << 32);
            high = ((tmp64 >> 32) as u32).wrapping_add(high.wrapping_mul(10));
            if c != 0 {
                let digit = (c - b'0') as u64;
                low64 = low64.wrapping_add(digit);
                if low64 < digit {
                    high = high.wrapping_add(1);
                }
                p += 1;
                c = at(p);
            }
            e -= 1;
        }

        if c >= b'5' {
            let mut round = true;
            if c == b'5' && low64 & 1 == 0 {
                p += 1;
                c = at(p);
                let mut zero_tail = !self.nonzero_tail;
                while c != 0 && zero_tail {
                    zero_tail &= c == b'0';
                    p += 1;
                    c = at(p);
                }
                round = !zero_tail;
            }
            if round {
                low64 = low64.wrapping_add(1);
                if low64 == 0 {
                    high = high.wrapping_add(1);
                    if high == 0 {
                        low64 = 0x9999_9999_9999_999A;
                        high = u32::MAX / 10;
                        e += 1;
                    }
                }
            }
        }

        if e > 0 {
            return None;
        }
        if e <= -29 {
            return Some(Decimal {
                mantissa: 0,
                scale: 28,
                negative: self.negative,
            });
        }
        Some(Decimal {
            mantissa: (high as u128) << 64 | low64 as u128,
            scale: (-e) as u8,
            negative: self.negative,
        })
    }
}

/// As .NET writes it with the invariant culture: the zeros after the point kept, no exponent, no sign for 0.
impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.mantissa.to_string();
        let scale = self.scale as usize;
        let mut out = String::with_capacity(digits.len() + scale + 3);
        if self.is_negative() {
            out.push('-');
        }
        if scale == 0 {
            out.push_str(&digits);
        } else if digits.len() > scale {
            out.push_str(&digits[..digits.len() - scale]);
            out.push('.');
            out.push_str(&digits[digits.len() - scale..]);
        } else {
            out.push_str("0.");
            out.extend(std::iter::repeat('0').take(scale - digits.len()));
            out.push_str(&digits);
        }
        f.write_str(&out)
    }
}

impl Decimal {
    /// The mantissa at scale 28: the numbers are compared by value.
    fn cmp_value(&self, other: &Decimal) -> Ordering {
        let sign = |d: &Decimal| {
            if d.is_negative() {
                -1
            } else if d.mantissa == 0 {
                0
            } else {
                1
            }
        };
        let (a, b) = (sign(self), sign(other));
        if a != b || a == 0 {
            return a.cmp(&b);
        }
        // both mantissas fit in 96 bits; widen to the larger scale with u128 checked math, else compare by digits
        let (x, y) = (self.mantissa, other.mantissa);
        let (sx, sy) = (self.scale as u32, other.scale as u32);
        let ordering = if sx >= sy {
            match 10u128.checked_pow(sx - sy).and_then(|m| y.checked_mul(m)) {
                Some(y2) => x.cmp(&y2),
                None => Ordering::Less, // y scaled up is beyond any 96-bit x
            }
        } else {
            match 10u128.checked_pow(sy - sx).and_then(|m| x.checked_mul(m)) {
                Some(x2) => x2.cmp(&y),
                None => Ordering::Greater,
            }
        };
        if a < 0 {
            ordering.reverse()
        } else {
            ordering
        }
    }
}

/// Equal by value: 1.50 == 1.5, as .NET compares decimals.
impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.cmp_value(other) == Ordering::Equal
    }
}

impl Eq for Decimal {}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cmp_value(other)
    }
}

impl From<i64> for Decimal {
    fn from(v: i64) -> Decimal {
        Decimal {
            mantissa: v.unsigned_abs() as u128,
            scale: 0,
            negative: v < 0,
        }
    }
}
