//! Date/time and duration value spaces (XML Schema 1.0 Part 2 §3.2.6–3.2.14) with the
//! partial order of §3.2.7.4 (timezoned vs untimezoned values compare through ±14:00).

use std::cmp::Ordering;

use crate::Decimal;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum DtKind {
    DateTime,
    Time,
    Date,
    GYearMonth,
    GYear,
    GMonthDay,
    GDay,
    GMonth,
}

impl DtKind {
    pub fn from_local(s: &str) -> Option<DtKind> {
        Some(match s {
            "dateTime" => DtKind::DateTime,
            "time" => DtKind::Time,
            "date" => DtKind::Date,
            "gYearMonth" => DtKind::GYearMonth,
            "gYear" => DtKind::GYear,
            "gMonthDay" => DtKind::GMonthDay,
            "gDay" => DtKind::GDay,
            "gMonth" => DtKind::GMonth,
            _ => return None,
        })
    }
}

/// A date/time value. Missing fields hold reference values so every kind maps to a point on
/// one timeline.
#[derive(Clone, Debug)]
pub struct Dt {
    pub kind: DtKind,
    /// Astronomical year (XSD `-0001` is year 0).
    pub year: i128,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// Seconds including fraction.
    pub second: Decimal,
    /// Timezone offset in minutes.
    pub tz: Option<i32>,
    /// Collapsed lexical form (for messages and canonical output).
    pub lexical: String,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_leap(astro_year: i128) -> bool {
    (astro_year % 4 == 0 && astro_year % 100 != 0) || astro_year % 400 == 0
}

pub fn days_in_month(astro_year: i128, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(astro_year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Split a trailing timezone (`Z`, `+hh:mm`, `-hh:mm`). Returns (rest, tz minutes) or None if
/// a timezone-looking suffix is malformed.
fn split_tz(s: &str) -> Option<(&str, Option<i32>)> {
    if let Some(r) = s.strip_suffix('Z') {
        return Some((r, Some(0)));
    }
    let b = s.as_bytes();
    if b.len() >= 6 {
        let t = &s[s.len() - 6..];
        let tb = t.as_bytes();
        if (tb[0] == b'+' || tb[0] == b'-') && tb[3] == b':' {
            // only a timezone if what precedes is not part of a date's '-' separators: the
            // caller-specific grammars make "-hh:mm" unambiguous because dates never end
            // with two digits, a colon and two digits.
            if !digits(&t[1..3]) || !digits(&t[4..6]) {
                return None;
            }
            let h: i32 = t[1..3].parse().ok()?;
            let m: i32 = t[4..6].parse().ok()?;
            if m > 59 || h > 14 || (h == 14 && m != 0) {
                return None;
            }
            let off = h * 60 + m;
            return Some((
                &s[..s.len() - 6],
                Some(if tb[0] == b'-' { -off } else { off }),
            ));
        }
    }
    Some((s, None))
}

/// XSD 1.0 year: optional '-', at least 4 digits, no leading zero beyond 4 digits, not 0000.
fn parse_year(y: &str) -> Option<i128> {
    let (neg, body) = match y.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, y),
    };
    if body.len() < 4
        || !digits(body)
        || (body.len() > 4 && body.starts_with('0'))
        || body.bytes().all(|b| b == b'0')
    {
        return None;
    }
    let v: i128 = body.parse().ok()?;
    // -0001 is 1 BCE, the astronomical year 0.
    Some(if neg { 1 - v } else { v })
}

fn two(s: &str) -> Option<u32> {
    if s.len() == 2 && digits(s) {
        s.parse().ok()
    } else {
        None
    }
}

/// hh:mm:ss(.s+)? → (h, m, sec). Allows 24:00:00.
fn parse_time(t: &str) -> Option<(u32, u32, Decimal)> {
    let b = t.as_bytes();
    if b.len() < 8 || b[2] != b':' || b[5] != b':' {
        return None;
    }
    let h = two(&t[0..2])?;
    let m = two(&t[3..5])?;
    let sec_s = &t[6..];
    let (whole, frac) = match sec_s.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (sec_s, None),
    };
    let s = two(whole)?;
    if let Some(f) = frac {
        if !digits(f) {
            return None;
        }
    }
    if m > 59 || s > 59 {
        return None;
    }
    let sec = Decimal::parse(sec_s)?;
    if h == 24 {
        if m != 0 || !sec.is_zero() {
            return None;
        }
    } else if h > 23 {
        return None;
    }
    Some((h, m, sec))
}

/// Parse `y-m-d` (year may be negative and long).
fn parse_ymd(s: &str) -> Option<(i128, u32, u32)> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s),
    };
    let mut it = body.rsplitn(3, '-');
    let d = it.next()?;
    let m = it.next()?;
    let y = it.next()?;
    let y = if neg {
        format!("-{}", y)
    } else {
        y.to_string()
    };
    let year = parse_year(&y)?;
    let month = two(m)?;
    let day = two(d)?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

fn parse_ym(s: &str) -> Option<(i128, u32)> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s),
    };
    let (y, m) = body.rsplit_once('-')?;
    let y = if neg {
        format!("-{}", y)
    } else {
        y.to_string()
    };
    let year = parse_year(&y)?;
    let month = two(m)?;
    if !(1..=12).contains(&month) {
        return None;
    }
    Some((year, month))
}

/// Parse a collapsed lexical value of the given kind.
pub fn parse(kind: DtKind, s: &str) -> Option<Dt> {
    // the date/time lexical spaces are ASCII; this also keeps byte slicing below safe
    if s.is_empty() || s.contains(' ') || !s.is_ascii() {
        return None;
    }
    let (body, tz) = split_tz(s)?;
    let zero = Decimal::zero();
    // reference values: 1972-12-31T00:00:00 style fill-ins (1972 is a leap year)
    let mut dt = Dt {
        kind,
        year: 1972,
        month: 12,
        day: 31,
        hour: 0,
        minute: 0,
        second: zero,
        tz,
        lexical: s.to_string(),
    };
    match kind {
        DtKind::DateTime => {
            let (d, t) = body.split_once('T')?;
            let (y, m, dd) = parse_ymd(d)?;
            let (h, mi, sec) = parse_time(t)?;
            dt.year = y;
            dt.month = m;
            dt.day = dd;
            dt.hour = h;
            dt.minute = mi;
            dt.second = sec;
        }
        DtKind::Date => {
            let (y, m, dd) = parse_ymd(body)?;
            dt.year = y;
            dt.month = m;
            dt.day = dd;
        }
        DtKind::Time => {
            let (h, mi, sec) = parse_time(body)?;
            dt.hour = h;
            dt.minute = mi;
            dt.second = sec;
        }
        DtKind::GYearMonth => {
            let (y, m) = parse_ym(body)?;
            dt.year = y;
            dt.month = m;
            dt.day = 1;
        }
        DtKind::GYear => {
            dt.year = parse_year(body)?;
            dt.month = 1;
            dt.day = 1;
        }
        DtKind::GMonthDay => {
            let r = body.strip_prefix("--")?;
            if r.len() != 5 || &r[2..3] != "-" {
                return None;
            }
            let m = two(&r[0..2])?;
            let d = two(&r[3..5])?;
            if !(1..=12).contains(&m) || d < 1 || d > days_in_month(2000, m) {
                return None;
            }
            dt.month = m;
            dt.day = d;
        }
        DtKind::GDay => {
            let r = body.strip_prefix("---")?;
            let d = two(r)?;
            if !(1..=31).contains(&d) {
                return None;
            }
            dt.day = d;
        }
        DtKind::GMonth => {
            let r = body.strip_prefix("--")?;
            // XSD 1.0 first edition allowed "--MM--"; accept it as well
            let r = r.strip_suffix("--").unwrap_or(r);
            let m = two(r)?;
            if !(1..=12).contains(&m) {
                return None;
            }
            dt.month = m;
            dt.day = 1;
        }
    }
    Some(dt)
}

/// Days since 1970-01-01 of a proleptic Gregorian (astronomical) date.
pub fn days_from_civil(y: i128, m: u32, d: u32) -> i128 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i128;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d as i128 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

impl Dt {
    /// Seconds on the timeline, treating the local time as UTC and then applying the timezone.
    pub fn timeline(&self) -> Decimal {
        let days = days_from_civil(self.year, self.month, self.day);
        let secs = days * 86400 + self.hour as i128 * 3600 + self.minute as i128 * 60
            - self.tz.unwrap_or(0) as i128 * 60;
        Decimal::parse(&secs.to_string())
            .unwrap_or_else(Decimal::zero)
            .add(&self.second)
    }

    /// Canonical form: timezoned dateTime/time values are normalized to UTC.
    pub fn canonical(&self) -> String {
        match (self.kind, self.tz) {
            (DtKind::DateTime, Some(_)) | (DtKind::Time, Some(_)) => {
                let t = self.timeline();
                let day_secs = Decimal::from_i64(86400);
                // floor division of the timeline into days and seconds
                let mut days = t
                    .div(&day_secs, 0)
                    .map(|d| d.truncate(0))
                    .unwrap_or_else(Decimal::zero);
                if t.sub(&days.mul(&day_secs)).is_negative() {
                    days = days.sub(&Decimal::from_i64(1));
                }
                let rem = t.sub(&days.mul(&day_secs));
                let rem_whole = rem.truncate(0).to_i64().unwrap_or(0);
                let frac = rem.sub(&Decimal::from_i64(rem_whole));
                let h = rem_whole / 3600;
                let mi = (rem_whole % 3600) / 60;
                let s = rem_whole % 60;
                let mut sec = format!("{:02}", s);
                if !frac.is_zero() {
                    let fc = frac.canonical();
                    if let Some(p) = fc.find('.') {
                        sec.push_str(&fc[p..]);
                    }
                }
                let time = format!("{:02}:{:02}:{}Z", h, mi, sec);
                if self.kind == DtKind::Time {
                    return time;
                }
                let dn: i128 = days.canonical().parse().unwrap_or(0);
                let (y, m, d) = civil_from_days(dn);
                format!("{}-{:02}-{:02}T{}", fmt_year(y), m, d, time)
            }
            _ => self.lexical.clone(),
        }
    }
}

fn fmt_year(astro: i128) -> String {
    if astro <= 0 {
        format!("-{:04}", 1 - astro)
    } else {
        format!("{:04}", astro)
    }
}

pub fn civil_from_days(z: i128) -> (i128, u32, u32) {
    let z = z + 719468;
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

/// XSD 1.0 §3.2.7.4 order relation. `None` = incomparable.
pub fn compare(a: &Dt, b: &Dt) -> Option<Ordering> {
    if a.kind != b.kind {
        return None;
    }
    let ta = a.timeline();
    let tb = b.timeline();
    match (a.tz.is_some(), b.tz.is_some()) {
        (true, true) | (false, false) => Some(ta.cmp(&tb)),
        _ => {
            let fourteen = Decimal::from_i64(14 * 3600);
            // the untimezoned value could be anywhere in [t-14h, t+14h]
            let (fixed, floating, flip) = if a.tz.is_some() {
                (ta, tb, false)
            } else {
                (tb, ta, true)
            };
            let lo = floating.sub(&fourteen);
            let hi = floating.add(&fourteen);
            let r = if fixed < lo {
                Ordering::Less
            } else if fixed > hi {
                Ordering::Greater
            } else {
                return None;
            };
            Some(if flip { r.reverse() } else { r })
        }
    }
}

/// A duration value: months and seconds (each signed by the duration's sign).
#[derive(Clone, Debug)]
pub struct Dur {
    pub months: i128,
    pub seconds: Decimal,
}

/// Split `5Y3M` style parts into (number, unit) pairs; units must follow `order` strictly.
fn duration_parts<'a>(s: &'a str, order: &[char]) -> Option<Vec<(&'a str, char)>> {
    let mut out = Vec::new();
    let mut last: Option<usize> = None;
    let mut rest = s;
    while !rest.is_empty() {
        let n_end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        let unit = rest[n_end..].chars().next()?;
        let pos = order.iter().position(|&u| u == unit)?;
        if last.is_some_and(|l| pos <= l) || n_end == 0 {
            return None;
        }
        last = Some(pos);
        out.push((&rest[..n_end], unit));
        rest = &rest[n_end + 1..];
    }
    Some(out)
}

/// Parse the duration lexical space `-?PnYnMnDTnHnMnS`.
pub fn parse_duration(v: &str) -> Option<Dur> {
    if !v.is_ascii() {
        return None;
    }
    let (neg, s) = match v.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, v),
    };
    let s = s.strip_prefix('P')?;
    if s.is_empty() || s.ends_with('T') {
        return None;
    }
    let (date, time) = match s.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut months: i128 = 0;
    let mut seconds = Decimal::zero();
    let dparts = duration_parts(date, &['Y', 'M', 'D'])?;
    for (num, unit) in &dparts {
        if !digits(num) {
            return None;
        }
        let n: i128 = num.parse().ok()?;
        match unit {
            'Y' => months += n * 12,
            'M' => months += n,
            _ => seconds = seconds.add(&Decimal::parse(&(n * 86400).to_string())?),
        }
    }
    let mut any = !dparts.is_empty();
    if let Some(t) = time {
        let tparts = duration_parts(t, &['H', 'M', 'S'])?;
        if tparts.is_empty() {
            return None;
        }
        for (num, unit) in &tparts {
            if *unit == 'S' {
                // n or n.n (digits on both sides)
                let ok = match num.split_once('.') {
                    Some((a, b)) => digits(a) && digits(b),
                    None => digits(num),
                };
                if !ok {
                    return None;
                }
                seconds = seconds.add(&Decimal::parse(num)?);
            } else {
                if !digits(num) {
                    return None;
                }
                let n: i128 = num.parse().ok()?;
                let mult = if *unit == 'H' { 3600 } else { 60 };
                seconds = seconds.add(&Decimal::parse(&(n * mult).to_string())?);
            }
        }
        any = true;
    }
    if !any {
        return None;
    }
    if neg {
        months = -months;
        seconds = seconds.neg();
    }
    Some(Dur { months, seconds })
}

impl Dur {
    pub fn canonical(&self) -> String {
        let neg = self.months < 0 || self.seconds.is_negative();
        let m = self.months.abs();
        let s = self.seconds.abs();
        let mut out = String::new();
        if neg {
            out.push('-');
        }
        out.push('P');
        if m / 12 != 0 {
            out.push_str(&format!("{}Y", m / 12));
        }
        if m % 12 != 0 {
            out.push_str(&format!("{}M", m % 12));
        }
        let whole = s.truncate(0);
        let frac = s.sub(&whole);
        let w: i128 = whole.canonical().parse().unwrap_or(0);
        let (d, h, mi, sec) = (w / 86400, (w % 86400) / 3600, (w % 3600) / 60, w % 60);
        if d != 0 {
            out.push_str(&format!("{}D", d));
        }
        if h != 0 || mi != 0 || sec != 0 || !frac.is_zero() {
            out.push('T');
            if h != 0 {
                out.push_str(&format!("{}H", h));
            }
            if mi != 0 {
                out.push_str(&format!("{}M", mi));
            }
            if sec != 0 || !frac.is_zero() {
                let mut ss = sec.to_string();
                if !frac.is_zero() {
                    let fc = frac.canonical();
                    if let Some(p) = fc.find('.') {
                        ss.push_str(&fc[p..]);
                    }
                }
                out.push_str(&ss);
                out.push('S');
            }
        }
        if out.ends_with('P') {
            out.push_str("T0S");
        }
        out
    }
}

/// Duration partial order through the four reference dateTimes of §3.2.6.2.
pub fn compare_duration(a: &Dur, b: &Dur) -> Option<Ordering> {
    if a.months == b.months {
        return Some(a.seconds.cmp(&b.seconds));
    }
    let refs: [(i128, u32); 4] = [(1696, 9), (1697, 2), (1903, 3), (1903, 7)];
    let mut result: Option<Ordering> = None;
    for (y, m) in refs {
        let ta = add_to(y, m, a);
        let tb = add_to(y, m, b);
        let o = ta.cmp(&tb);
        match result {
            None => result = Some(o),
            Some(r) if r != o => return None,
            _ => {}
        }
    }
    result
}

fn add_to(y: i128, m: u32, d: &Dur) -> Decimal {
    let total = y * 12 + (m as i128 - 1) + d.months;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u32;
    let days = days_from_civil(ny, nm, 1);
    Decimal::parse(&(days * 86400).to_string())
        .unwrap_or_else(Decimal::zero)
        .add(&d.seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert!(parse(DtKind::Date, "2000-02-29").is_some());
        assert!(parse(DtKind::Date, "1900-02-29").is_none());
        assert!(parse(DtKind::Date, "0000-01-01").is_none());
        assert!(parse(DtKind::Date, "-0001-02-29").is_some());
        assert!(parse(DtKind::Date, "12345-01-01").is_some());
        assert!(parse(DtKind::Date, "012345-01-01").is_none());
        assert!(parse(DtKind::Date, "2000-01-01+14:00").is_some());
        assert!(parse(DtKind::Date, "2000-01-01+14:01").is_none());
        assert!(parse(DtKind::Date, "2000-01-01-05:00").is_some());
        assert!(parse(DtKind::DateTime, "2000-01-01T24:00:00").is_some());
        assert!(parse(DtKind::DateTime, "2000-01-01T24:00:01").is_none());
        assert!(parse(DtKind::Time, "12:00:00.5Z").is_some());
        assert!(parse(DtKind::Time, "12:00:00.Z").is_none());
        assert!(parse(DtKind::GMonthDay, "--02-29").is_some());
        assert!(parse(DtKind::GMonthDay, "--04-31").is_none());
        assert!(parse(DtKind::GDay, "---31").is_some());
        assert!(parse(DtKind::GMonth, "--12").is_some());
        assert!(parse(DtKind::GYearMonth, "-2000-12").is_some());
        let a = parse(DtKind::DateTime, "2000-01-01T12:00:00Z").unwrap();
        let b = parse(DtKind::DateTime, "2000-01-01T13:00:00+01:00").unwrap();
        assert_eq!(compare(&a, &b), Some(Ordering::Equal));
        let c = parse(DtKind::DateTime, "2000-01-01T12:00:00").unwrap();
        assert_eq!(compare(&a, &c), None);
        let d = parse(DtKind::DateTime, "2000-01-02T12:00:00").unwrap();
        assert_eq!(compare(&a, &d), Some(Ordering::Less));
        assert_eq!(b.canonical(), "2000-01-01T12:00:00Z");
    }

    #[test]
    fn durations() {
        assert!(parse_duration("P1Y2M3DT4H5M6.7S").is_some());
        assert!(parse_duration("P").is_none());
        assert!(parse_duration("PT").is_none());
        assert!(parse_duration("P1YT").is_none());
        assert!(parse_duration("P1.5Y").is_none());
        assert!(parse_duration("PT1.S").is_none());
        assert!(parse_duration("P1M1Y").is_none());
        assert!(parse_duration("-PT0S").is_some());
        assert!(parse_duration("P1D2H").is_none());
        let a = parse_duration("P1M").unwrap();
        let b = parse_duration("P30D").unwrap();
        assert_eq!(compare_duration(&a, &b), None);
        let c = parse_duration("P1D").unwrap();
        let d = parse_duration("PT24H").unwrap();
        assert_eq!(compare_duration(&c, &d), Some(Ordering::Equal));
        assert_eq!(
            compare_duration(
                &parse_duration("P1Y").unwrap(),
                &parse_duration("P365D").unwrap()
            ),
            None
        );
        assert_eq!(
            compare_duration(
                &parse_duration("P1Y").unwrap(),
                &parse_duration("P367D").unwrap()
            ),
            Some(Ordering::Less)
        );
    }
}
