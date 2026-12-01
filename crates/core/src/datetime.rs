//! XBRL period dates: `xs:date` / `xs:dateTime` with the XBRL 2.1 rule that a date-only
//! instant or end date means midnight at the *end* of that day.

use serde::Serialize;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize)]
pub struct XDateTime {
    /// Seconds since 0000-03-01 proleptic Gregorian (UTC when a timezone was given).
    pub secs: i64,
    pub nanos: u32,
    /// The lexical form was a date with no time part.
    pub date_only: bool,
    pub has_tz: bool,
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

impl XDateTime {
    /// Parse an `xs:date` or `xs:dateTime`. `end_of_day` applies the XBRL rule for instants
    /// and end dates (date-only → following midnight).
    pub fn parse(s: &str, end_of_day: bool) -> Option<XDateTime> {
        let s = s.trim();
        let (neg, s) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s),
        };
        let (date, rest) = match s.find('T') {
            Some(i) => (&s[..i], Some(&s[i + 1..])),
            None => (s, None),
        };
        // date may carry a timezone when date-only
        let (date_part, date_tz) = split_tz(date, rest.is_none());
        let mut it = date_part.split('-');
        let ys = it.next()?;
        if ys.len() < 4
            || !ys.bytes().all(|b| b.is_ascii_digit())
            || (ys.len() > 4 && ys.starts_with('0'))
        {
            return None;
        }
        let mut y: i64 = ys.parse().ok()?;
        if neg {
            y = -y;
        }
        let ms = it.next()?;
        let ds = it.next()?;
        if it.next().is_some() || ms.len() != 2 || ds.len() != 2 {
            return None;
        }
        let m: u32 = ms.parse().ok()?;
        let d: u32 = ds.parse().ok()?;
        if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
            return None;
        }
        let mut secs = days_from_civil(y, m, d) * 86400;
        let mut nanos = 0;
        let mut has_tz = false;
        let date_only = rest.is_none();
        if let Some(t) = rest {
            let (tpart, tz) = split_tz(t, true);
            let mut it = tpart.split(':');
            let hs = it.next()?;
            let mins = it.next()?;
            let ss = it.next()?;
            if it.next().is_some() || hs.len() != 2 || mins.len() != 2 || ss.len() < 2 {
                return None;
            }
            let h: i64 = hs.parse().ok()?;
            let mi: i64 = mins.parse().ok()?;
            let (sec_s, frac) = match ss.find('.') {
                Some(i) => (&ss[..i], &ss[i + 1..]),
                None => (ss, ""),
            };
            if sec_s.len() != 2
                || (ss.contains('.') && frac.is_empty())
                || !frac.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            let sec: i64 = sec_s.parse().ok()?;
            if h > 24
                || mi > 59
                || sec > 59
                || (h == 24 && (mi != 0 || sec != 0 || frac.bytes().any(|b| b != b'0')))
            {
                return None;
            }
            secs += h * 3600 + mi * 60 + sec;
            if !frac.is_empty() {
                let f = format!("{:0<9}", &frac[..frac.len().min(9)]);
                nanos = f.parse().ok()?;
            }
            if let Some(off) = tz {
                secs -= off as i64 * 60;
                has_tz = true;
            }
        } else {
            if let Some(off) = date_tz {
                secs -= off as i64 * 60;
                has_tz = true;
            }
            if end_of_day {
                secs += 86400;
            }
        }
        Some(XDateTime {
            secs,
            nanos,
            date_only,
            has_tz,
        })
    }

    /// (year, month, day, hour, minute, second)
    pub fn parts(&self) -> (i64, u32, u32, u32, u32, u32) {
        let days = self.secs.div_euclid(86400);
        let rem = self.secs.rem_euclid(86400);
        let (y, m, d) = civil_from_days(days);
        (
            y,
            m,
            d,
            (rem / 3600) as u32,
            ((rem % 3600) / 60) as u32,
            (rem % 60) as u32,
        )
    }

    /// Canonical text: `YYYY-MM-DDThh:mm:ss` (instant semantics, date-only end dates shown
    /// as the following midnight).
    pub fn canonical(&self) -> String {
        let (y, m, d, h, mi, s) = self.parts();
        let mut out = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", y, m, d, h, mi, s);
        if self.nanos != 0 {
            let f = format!("{:09}", self.nanos);
            out.push('.');
            out.push_str(f.trim_end_matches('0'));
        }
        if self.has_tz {
            out.push('Z');
        }
        out
    }

    /// Date as written for a date-only value, undoing the end-of-day shift.
    pub fn as_date_string(&self, was_end_of_day: bool) -> String {
        let secs = if was_end_of_day && self.date_only {
            self.secs - 86400
        } else {
            self.secs
        };
        let (y, m, d) = civil_from_days(secs.div_euclid(86400));
        format!("{:04}-{:02}-{:02}", y, m, d)
    }
}

/// Split a trailing timezone (`Z`, `+hh:mm`, `-hh:mm`). Returns offset minutes.
fn split_tz(s: &str, allow: bool) -> (&str, Option<i32>) {
    if !allow {
        return (s, None);
    }
    if let Some(r) = s.strip_suffix('Z') {
        return (r, Some(0));
    }
    if s.len() > 6 && s.is_char_boundary(s.len() - 6) && s[s.len() - 6..].is_ascii() {
        let (head, tail) = s.split_at(s.len() - 6);
        let b = tail.as_bytes();
        if (b[0] == b'+' || b[0] == b'-') && b[3] == b':' {
            if let (Ok(h), Ok(m)) = (tail[1..3].parse::<i32>(), tail[4..6].parse::<i32>()) {
                if h <= 14 && m < 60 {
                    let off = h * 60 + m;
                    return (head, Some(if b[0] == b'-' { -off } else { off }));
                }
            }
        }
    }
    (s, None)
}

impl fmt::Display for XDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.canonical())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn end_of_day() {
        let a = XDateTime::parse("2024-12-31", true).unwrap();
        let b = XDateTime::parse("2025-01-01T00:00:00", false).unwrap();
        assert_eq!(a.secs, b.secs);
        assert_eq!(a.canonical(), "2025-01-01T00:00:00");
        assert_eq!(a.as_date_string(true), "2024-12-31");
        assert!(XDateTime::parse("2023-02-29", false).is_none());
        assert!(XDateTime::parse("2024-02-29", false).is_some());
        assert!(XDateTime::parse("2024-1-01", false).is_none());
        let z = XDateTime::parse("2024-06-01T10:00:00+01:00", false).unwrap();
        assert_eq!(z.canonical(), "2024-06-01T09:00:00Z");
    }
}
