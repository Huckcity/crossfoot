//! Exact arbitrary-precision decimals (`xs:decimal` value space) with XBRL rounding.

use num_bigint::{BigInt, Sign};
use num_integer::Integer;
use num_traits::{Signed, ToPrimitive, Zero};
use std::cmp::Ordering;
use std::fmt;

/// value = mantissa × 10^(-scale); normalized so the mantissa has no trailing zeros when
/// scale > 0 (scale may be negative for large round numbers only via `normalize`).
#[derive(Clone, Debug)]
pub struct Decimal {
    pub mantissa: BigInt,
    pub scale: i64,
}

impl Decimal {
    pub fn zero() -> Decimal {
        Decimal {
            mantissa: BigInt::zero(),
            scale: 0,
        }
    }
    pub fn from_i64(v: i64) -> Decimal {
        Decimal {
            mantissa: BigInt::from(v),
            scale: 0,
        }
    }
    pub fn from_f64(f: f64) -> Option<Decimal> {
        if !f.is_finite() {
            return None;
        }
        // shortest round-trip representation
        Decimal::parse_sci(&format!("{:e}", f))
    }

    /// Parse the `xs:decimal` lexical space: optional sign, digits, optional fraction.
    pub fn parse(s: &str) -> Option<Decimal> {
        let s = s.trim();
        let (neg, body) = match s.as_bytes().first()? {
            b'-' => (true, &s[1..]),
            b'+' => (false, &s[1..]),
            _ => (false, s),
        };
        if body.is_empty() {
            return None;
        }
        let (int, frac) = match body.find('.') {
            Some(i) => (&body[..i], &body[i + 1..]),
            None => (body, ""),
        };
        if int.is_empty() && frac.is_empty() {
            return None;
        }
        if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits = format!("{}{}", int, frac);
        let mut m: BigInt = if digits.is_empty() {
            BigInt::zero()
        } else {
            digits.parse().ok()?
        };
        if neg {
            m = -m;
        }
        Some(
            Decimal {
                mantissa: m,
                scale: frac.len() as i64,
            }
            .normalize(),
        )
    }

    /// Parse decimal or scientific (`1.5E3`) notation (xs:float/xs:double lexical without INF/NaN).
    pub fn parse_sci(s: &str) -> Option<Decimal> {
        let s = s.trim();
        match s.find(['e', 'E']) {
            Some(i) => {
                let base = Decimal::parse(&s[..i])?;
                let exp: i64 = s[i + 1..].trim_start_matches('+').parse().ok()?;
                Some(
                    Decimal {
                        mantissa: base.mantissa,
                        scale: base.scale - exp,
                    }
                    .normalize(),
                )
            }
            None => Decimal::parse(s),
        }
    }

    fn normalize(mut self) -> Decimal {
        if self.mantissa.is_zero() {
            self.scale = 0;
            return self;
        }
        let ten = BigInt::from(10);
        while self.scale > 0 {
            let (q, r) = self.mantissa.div_rem(&ten);
            if !r.is_zero() {
                break;
            }
            self.mantissa = q;
            self.scale -= 1;
        }
        if self.scale < 0 {
            self.mantissa *= BigInt::from(10).pow((-self.scale) as u32);
            self.scale = 0;
        }
        self
    }

    pub fn is_zero(&self) -> bool {
        self.mantissa.is_zero()
    }
    pub fn is_negative(&self) -> bool {
        self.mantissa.sign() == Sign::Minus
    }
    pub fn abs(&self) -> Decimal {
        Decimal {
            mantissa: self.mantissa.abs(),
            scale: self.scale,
        }
    }
    pub fn neg(&self) -> Decimal {
        Decimal {
            mantissa: -self.mantissa.clone(),
            scale: self.scale,
        }
    }
    fn align(a: &Decimal, b: &Decimal) -> (BigInt, BigInt, i64) {
        let s = a.scale.max(b.scale);
        let am = &a.mantissa * BigInt::from(10).pow((s - a.scale) as u32);
        let bm = &b.mantissa * BigInt::from(10).pow((s - b.scale) as u32);
        (am, bm, s)
    }
    pub fn add(&self, o: &Decimal) -> Decimal {
        let (a, b, s) = Decimal::align(self, o);
        Decimal {
            mantissa: a + b,
            scale: s,
        }
        .normalize()
    }
    pub fn sub(&self, o: &Decimal) -> Decimal {
        let (a, b, s) = Decimal::align(self, o);
        Decimal {
            mantissa: a - b,
            scale: s,
        }
        .normalize()
    }
    pub fn mul(&self, o: &Decimal) -> Decimal {
        Decimal {
            mantissa: &self.mantissa * &o.mantissa,
            scale: self.scale + o.scale,
        }
        .normalize()
    }
    /// Division to `digits` fractional digits (round half even).
    pub fn div(&self, o: &Decimal, digits: i64) -> Option<Decimal> {
        if o.is_zero() {
            return None;
        }
        // self/o = (ma/10^sa)/(mb/10^sb) = ma*10^(sb-sa)/mb
        let shift = digits + o.scale - self.scale + 1;
        let num = if shift >= 0 {
            &self.mantissa * BigInt::from(10).pow(shift as u32)
        } else {
            &self.mantissa / BigInt::from(10).pow((-shift) as u32)
        };
        let q = num / &o.mantissa;
        Some(
            Decimal {
                mantissa: q,
                scale: digits + 1,
            }
            .round_half_even(digits),
        )
    }
    /// Multiply by 10^n.
    pub fn scale_pow10(&self, n: i64) -> Decimal {
        Decimal {
            mantissa: self.mantissa.clone(),
            scale: self.scale - n,
        }
        .normalize()
    }

    /// Round to `decimals` fractional digits (negative = tens, hundreds...), half to even.
    pub fn round_half_even(&self, decimals: i64) -> Decimal {
        self.round_with(decimals, true)
    }
    /// Round half away from zero (XBRL 2.1 inferred precision rounding).
    pub fn round_half_up(&self, decimals: i64) -> Decimal {
        self.round_with(decimals, false)
    }
    fn round_with(&self, decimals: i64, even: bool) -> Decimal {
        if self.scale <= decimals {
            return self.clone();
        }
        let drop = (self.scale - decimals) as u32;
        let p = BigInt::from(10).pow(drop);
        let (q, r) = self.mantissa.abs().div_rem(&p);
        let twice: BigInt = &r * BigInt::from(2);
        let mut q = q;
        match twice.cmp(&p) {
            Ordering::Greater => q += 1,
            Ordering::Equal => {
                if !even || q.is_odd() {
                    q += 1
                }
            }
            Ordering::Less => {}
        }
        if self.is_negative() {
            q = -q;
        }
        Decimal {
            mantissa: q,
            scale: decimals,
        }
        .normalize()
    }
    /// Truncate toward zero to `decimals` digits.
    pub fn truncate(&self, decimals: i64) -> Decimal {
        if self.scale <= decimals {
            return self.clone();
        }
        let p = BigInt::from(10).pow((self.scale - decimals) as u32);
        let q = &self.mantissa / p; // BigInt division truncates toward zero
        Decimal {
            mantissa: q,
            scale: decimals,
        }
        .normalize()
    }

    /// Canonical `xs:decimal` text (no exponent, no trailing zeros, "0" for zero).
    pub fn canonical(&self) -> String {
        let neg = self.is_negative();
        let digits = self.mantissa.abs().to_string();
        let s = if self.scale <= 0 {
            let mut d = digits;
            if !self.mantissa.is_zero() {
                for _ in 0..(-self.scale) {
                    d.push('0');
                }
            }
            d
        } else {
            let sc = self.scale as usize;
            if digits.len() > sc {
                format!(
                    "{}.{}",
                    &digits[..digits.len() - sc],
                    &digits[digits.len() - sc..]
                )
            } else {
                format!("0.{}{}", "0".repeat(sc - digits.len()), digits)
            }
        };
        if neg && !self.mantissa.is_zero() {
            format!("-{}", s)
        } else {
            s
        }
    }

    pub fn to_f64(&self) -> f64 {
        self.canonical().parse().unwrap_or(f64::NAN)
    }
    pub fn to_i64(&self) -> Option<i64> {
        if self.scale > 0 {
            return None;
        }
        self.mantissa.to_i64()
    }
    /// Exponent of the most significant digit: floor(log10(|v|)); None for zero.
    pub fn magnitude(&self) -> Option<i64> {
        if self.is_zero() {
            return None;
        }
        Some(self.mantissa.abs().to_string().len() as i64 - 1 - self.scale)
    }
}

impl PartialEq for Decimal {
    fn eq(&self, o: &Decimal) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Decimal {}
impl PartialOrd for Decimal {
    fn partial_cmp(&self, o: &Decimal) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Decimal {
    fn cmp(&self, o: &Decimal) -> Ordering {
        let (a, b, _) = Decimal::align(self, o);
        a.cmp(&b)
    }
}
impl std::hash::Hash for Decimal {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.clone().normalize().canonical().hash(h)
    }
}
impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.canonical())
    }
}
impl serde::Serialize for Decimal {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.canonical())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn basics() {
        assert_eq!(Decimal::parse("001.2300").unwrap().canonical(), "1.23");
        assert_eq!(Decimal::parse("-0.0").unwrap().canonical(), "0");
        assert_eq!(Decimal::parse(".5").unwrap().canonical(), "0.5");
        assert_eq!(Decimal::parse("5.").unwrap().canonical(), "5");
        assert!(Decimal::parse("1e3").is_none());
        assert_eq!(Decimal::parse_sci("1.5E3").unwrap().canonical(), "1500");
        assert_eq!(
            Decimal::parse("2.5")
                .unwrap()
                .round_half_even(0)
                .canonical(),
            "2"
        );
        assert_eq!(
            Decimal::parse("2.5").unwrap().round_half_up(0).canonical(),
            "3"
        );
        assert_eq!(
            Decimal::parse("-2.5").unwrap().round_half_up(0).canonical(),
            "-3"
        );
        assert_eq!(
            Decimal::parse("12345")
                .unwrap()
                .round_half_even(-2)
                .canonical(),
            "12300"
        );
        assert_eq!(
            Decimal::parse("1")
                .unwrap()
                .div(&Decimal::parse("3").unwrap(), 4)
                .unwrap()
                .canonical(),
            "0.3333"
        );
        assert_eq!(Decimal::parse("123.4").unwrap().magnitude(), Some(2));
        assert_eq!(Decimal::parse("0.00123").unwrap().magnitude(), Some(-3));
        assert_eq!(
            Decimal::parse("-7.9").unwrap().truncate(0).canonical(),
            "-7"
        );
    }
}
