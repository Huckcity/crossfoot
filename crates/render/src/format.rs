//! Display formatting: periods, accounting numbers, text values.

use crossfoot_core::datetime::XDateTime;
use crossfoot_core::{Decimals, Period};

use crate::statement::parse_decimal;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A date for display; `end` dates at midnight show the day before (XBRL end-of-day rule).
pub fn date_label(d: &XDateTime, end: bool) -> String {
    let (y, m, dd, h, mi, s) = d.parts();
    let midnight = h == 0 && mi == 0 && s == 0;
    let (y, m, dd) = if end && midnight {
        let prev = XDateTime {
            secs: d.secs - 86400,
            nanos: 0,
            date_only: false,
            has_tz: false,
        };
        let (y, m, dd, _, _, _) = prev.parts();
        (y, m, dd)
    } else {
        (y, m, dd)
    };
    let mut out = format!("{} {} {}", dd, MONTHS[(m as usize).clamp(1, 12) - 1], y);
    if !midnight {
        out.push_str(&format!(" {:02}:{:02}", h, mi));
    }
    out
}

pub fn period_label(p: &Period) -> String {
    match p {
        Period::Instant(i) => date_label(i, true),
        Period::Duration { start, end } => {
            format!("{} – {}", date_label(start, false), date_label(end, true))
        }
        Period::Forever => "Forever".into(),
    }
}

fn group(int: &str) -> String {
    let b = int.as_bytes();
    let mut out = String::with_capacity(int.len() + int.len() / 3);
    for (i, c) in b.iter().enumerate() {
        if i > 0 && (b.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*c as char);
    }
    out
}

/// Accounting display of a number: digit grouping, `decimals` places shown when positive,
/// negatives in brackets. `negate` applies a negated label. Returns (text, negative).
pub fn number(v: &str, decimals: Option<Decimals>, negate: bool) -> (String, bool) {
    let Some(mut d) = parse_decimal(v) else {
        return (v.trim().to_string(), false);
    };
    if negate {
        d = d.neg();
    }
    let places = match decimals {
        Some(Decimals::N(n)) if n > 0 => Some(n.min(12) as i64),
        Some(Decimals::N(_)) => Some(0),
        _ => None,
    };
    let d = match places {
        Some(p) => d.round_half_up(p),
        None => d,
    };
    let neg = d.is_negative() && !d.is_zero();
    let c = d.abs().canonical();
    let (int, frac) = match c.split_once('.') {
        Some((i, f)) => (i.to_string(), f.to_string()),
        None => (c.clone(), String::new()),
    };
    let frac = match places {
        Some(p) if p > 0 => format!("{:0<width$}", frac, width = p as usize),
        Some(_) => String::new(),
        None => frac,
    };
    let body = if frac.is_empty() {
        group(&int)
    } else {
        format!("{}.{}", group(&int), frac)
    };
    if neg {
        (format!("({})", body), true)
    } else {
        (body, false)
    }
}

/// Plain text of a (possibly escaped XHTML) value, whitespace collapsed.
pub fn text(v: &str) -> String {
    let mut s = String::with_capacity(v.len());
    if v.contains('<') && v.contains('>') {
        let mut in_tag = false;
        for ch in v.chars() {
            match ch {
                '<' => {
                    in_tag = true;
                    s.push(' ');
                }
                '>' if in_tag => in_tag = false,
                _ if !in_tag => s.push(ch),
                _ => {}
            }
        }
        s = s
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&nbsp;", " ")
            .replace("&#160;", " ")
            .replace("&amp;", "&");
    } else {
        s.push_str(v);
    }
    s.split(|c: char| c.is_whitespace() || c == '\u{a0}')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(
            number("1234567", Some(Decimals::N(0)), false),
            ("1,234,567".into(), false)
        );
        assert_eq!(
            number("-1234", Some(Decimals::N(0)), false),
            ("(1,234)".into(), true)
        );
        assert_eq!(
            number("1234", Some(Decimals::N(0)), true),
            ("(1,234)".into(), true)
        );
        assert_eq!(
            number("12.5", Some(Decimals::N(2)), false),
            ("12.50".into(), false)
        );
        assert_eq!(number("0", Some(Decimals::N(0)), true), ("0".into(), false));
        assert_eq!(number("0.125", None, false), ("0.125".into(), false));
        assert_eq!(
            number("999", Some(Decimals::N(-3)), false),
            ("999".into(), false)
        );
    }

    #[test]
    fn periods() {
        let i = XDateTime::parse("2026-03-31", true).unwrap();
        assert_eq!(period_label(&Period::Instant(i)), "31 Mar 2026");
        let s = XDateTime::parse("2025-04-01", false).unwrap();
        assert_eq!(
            period_label(&Period::Duration { start: s, end: i }),
            "1 Apr 2025 – 31 Mar 2026"
        );
    }

    #[test]
    fn texts() {
        assert_eq!(text("<p>A &amp; <b>B</b></p>"), "A & B");
        assert_eq!(text("  a\n b "), "a b");
    }
}
