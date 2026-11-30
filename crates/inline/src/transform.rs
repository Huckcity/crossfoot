//! The Inline XBRL Transformation Registry: versions 1 (and the 2008 pre-REC namespace)
//! through 5, plus the SEC transformations that have no lookup tables.
//!
//! Formats are resolved by namespace and local name against the registry version's own
//! function list, so a name that exists only in a later registry is undefined in an earlier
//! namespace. Inputs are the whitespace-collapsed displayed text.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crossfoot_core::QName;
use regex::{Captures, Regex};

use crate::registry_data::*;

pub const IXT0: &str = "http://www.xbrl.org/2008/inlineXBRL/transformation";
pub const IXT1: &str = "http://www.xbrl.org/inlineXBRL/transformation/2010-04-20";
pub const IXT2: &str = "http://www.xbrl.org/inlineXBRL/transformation/2011-07-31";
pub const IXT3: &str = "http://www.xbrl.org/inlineXBRL/transformation/2015-02-26";
pub const IXT4: &str = "http://www.xbrl.org/inlineXBRL/transformation/2020-02-12";
pub const IXT5: &str = "http://www.xbrl.org/inlineXBRL/transformation/2022-02-16";
pub const IXT_WGWD: &str = "http://www.xbrl.org/inlineXBRL/transformation/WGWD/YYYY-MM-DD";
pub const IXT_SEC: &str = "http://www.sec.gov/inlineXBRL/transformation/2015-08-31";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransformError {
    /// The format's namespace or local name is not in the registry.
    UnknownFormat,
    /// The input is outside the format's lexical space.
    Invalid,
}

impl std::fmt::Display for TransformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransformError::UnknownFormat => write!(f, "unknown transformation format"),
            TransformError::Invalid => write!(f, "does not match the format's lexical space"),
        }
    }
}

type R = Result<String, TransformError>;
use TransformError::Invalid;

/// Registry version of a transformation namespace.
pub fn registry_version(ns: &str) -> Option<u8> {
    Some(match ns {
        IXT0 | IXT1 => 1,
        IXT2 => 2,
        IXT3 => 3,
        IXT4 => 4,
        IXT5 | IXT_WGWD => 5,
        IXT_SEC => 100,
        _ => return None,
    })
}

/// Is this format defined (namespace known and name in that registry version)?
pub fn is_defined(format: &QName) -> bool {
    !matches!(apply(format, "\u{0}"), Err(TransformError::UnknownFormat))
}

/// Apply a transformation format to the displayed text.
pub fn apply(format: &QName, raw: &str) -> R {
    let v = registry_version(&format.ns).ok_or(TransformError::UnknownFormat)?;
    let name: &str = &format.local;
    let s = raw;
    match v {
        1 => tr1(name, s),
        2 => tr2(name, s),
        3 => tr3(name, s),
        4 => tr4(name, s),
        5 => tr5(name, s),
        _ => sec(name, s),
    }
}

// ------------------------------------------------------------------------------------
// helpers

fn re(p: &'static str) -> &'static Regex {
    static CACHE: OnceLock<Mutex<HashMap<usize, &'static Regex>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let k = p.as_ptr() as usize;
    if let Some(r) = cache.lock().unwrap().get(&k) {
        return r;
    }
    let r: &'static Regex = Box::leak(Box::new(Regex::new(p).expect("registry pattern")));
    cache.lock().unwrap().insert(k, r);
    r
}

fn caps<'a>(p: &'static str, s: &'a str) -> Option<Captures<'a>> {
    re(p).captures(s)
}

fn g<'a>(c: &Captures<'a>, i: usize) -> Option<&'a str> {
    c.get(i).map(|m| m.as_str())
}

fn z2(s: &str) -> String {
    if s.chars().count() == 1 {
        format!("0{}", s)
    } else {
        s.to_string()
    }
}

fn yr4(s: &str) -> String {
    match s.chars().count() {
        1 => format!("200{}", s),
        2 => format!("20{}", s),
        _ => s.to_string(),
    }
}

fn to_ascii_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{966}'..='\u{96F}' => char::from(b'0' + (c as u32 - 0x966) as u8),
            '\u{FF10}'..='\u{FF19}' => char::from(b'0' + (c as u32 - 0xFF10) as u8),
            _ => c,
        })
        .collect()
}

fn num(s: &str) -> Option<i64> {
    let t = to_ascii_digits(s);
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

fn days_in_month(y: i64, m: i64) -> i64 {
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

/// Python `datetime(y, m, d)` validity.
fn check_date(y: &str, m: i64, d: &str) -> bool {
    let (Some(y), Some(d)) = (num(y), num(d)) else {
        return false;
    };
    (1..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

/// Maximum day of a month as the registry checks it (February has 29).
fn max_day(m: i64) -> &'static str {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => "31",
        4 | 6 | 9 | 11 => "30",
        2 => "29",
        _ => "00",
    }
}

fn gmonthday(mo: i64, day: &str) -> R {
    let day = z2(day);
    if day.as_str() >= "01" && day.as_str() <= max_day(mo) {
        Ok(format!("--{:02}-{}", mo, day))
    } else {
        Err(Invalid)
    }
}

type MonthTable = fn(&str) -> Option<u32>;

fn month_of(tbl: Option<MonthTable>, s: &str) -> Option<i64> {
    match tbl {
        Some(t) => t(&s.to_lowercase()).map(|m| m as i64),
        None => num(s),
    }
}

/// day + month (`--MM-DD`)
fn date_day_month(s: &str, pat: &'static str, tbl: Option<MonthTable>, dy: usize, mo: usize) -> R {
    let c = caps(pat, s).ok_or(Invalid)?;
    let day = g(&c, dy).ok_or(Invalid)?;
    let m = month_of(tbl, g(&c, mo).ok_or(Invalid)?).ok_or(Invalid)?;
    gmonthday(m, day)
}

/// day + month + year (`YYYY-MM-DD`)
fn date_day_month_year(
    s: &str,
    pat: &'static str,
    tbl: Option<MonthTable>,
    dy: usize,
    mo: usize,
    yr: usize,
) -> R {
    let c = caps(pat, s).ok_or(Invalid)?;
    let y = yr4(g(&c, yr).ok_or(Invalid)?);
    let day = z2(g(&c, dy).ok_or(Invalid)?);
    let m = month_of(tbl, g(&c, mo).ok_or(Invalid)?).ok_or(Invalid)?;
    if check_date(&y, m, &day) {
        Ok(format!(
            "{}-{:02}-{}",
            to_ascii_digits(&y),
            m,
            to_ascii_digits(&day)
        ))
    } else {
        Err(Invalid)
    }
}

/// month name + year (`YYYY-MM`)
fn date_month_year(s: &str, pat: &'static str, tbl: MonthTable, mo: usize, yr: usize) -> R {
    let c = caps(pat, s).ok_or(Invalid)?;
    let m = tbl(&g(&c, mo).ok_or(Invalid)?.to_lowercase()).ok_or(Invalid)?;
    Ok(format!("{}-{:02}", yr4(g(&c, yr).ok_or(Invalid)?), m))
}

/// numeric month + year with a 2-digit month check (`YYYY-MM`)
fn num_month_year(mo: &str, yr: &str) -> R {
    let mo = z2(mo);
    if mo.as_str() >= "01" && mo.as_str() <= "12" {
        Ok(format!("{}-{}", yr4(yr), mo))
    } else {
        Err(Invalid)
    }
}

fn dk_month_ok(c: &Captures<'_>, end: usize, per: usize) -> bool {
    let e = g(c, end).unwrap_or("");
    let p = g(c, per).unwrap_or("");
    !(!e.is_empty() && !p.is_empty())
}

fn canonical_number(s: &str) -> R {
    let c = caps(NUM_CANONICALIZATION_PATTERN, s).ok_or(Invalid)?;
    Ok(format!(
        "{}{}",
        g(&c, 1).unwrap_or("0"),
        g(&c, 4).unwrap_or("")
    ))
}

fn is_decimal(s: &str) -> bool {
    crate::schema::is_decimal_lexical(s)
}

fn strip_chars(s: &str, chars: &[char]) -> String {
    s.chars().filter(|c| !chars.contains(c)).collect()
}

const APOS: &[char] = &['\'', '`', '\u{B4}', '\u{2019}', '\u{2032}'];

// ------------------------------------------------------------------------------------
// shared functions (names follow the registry)

fn dateslashus(s: &str) -> R {
    let c = caps(DATESLASH_PATTERN, s).ok_or(Invalid)?;
    Ok(format!("{}-{}-{}", yr4(&c[3]), z2(&c[1]), z2(&c[2])))
}
fn dateslasheu(s: &str) -> R {
    let c = caps(DATESLASH_PATTERN, s).ok_or(Invalid)?;
    Ok(format!("{}-{}-{}", yr4(&c[3]), z2(&c[2]), z2(&c[1])))
}
fn datedotus(s: &str) -> R {
    let c = caps(DATEDOT_PATTERN, s).ok_or(Invalid)?;
    Ok(format!("{}-{}-{}", yr4(&c[3]), z2(&c[1]), z2(&c[2])))
}
fn datedoteu(s: &str) -> R {
    let c = caps(DATEDOT_PATTERN, s).ok_or(Invalid)?;
    Ok(format!("{}-{}-{}", yr4(&c[3]), z2(&c[2]), z2(&c[1])))
}

fn datedaymonth_tr2(s: &str) -> R {
    let c = caps(DAYMONTH_PATTERN, s).ok_or(Invalid)?;
    let mo = z2(&c[2]);
    let day = z2(&c[1]);
    let m: i64 = mo.parse().map_err(|_| Invalid)?;
    if mo.len() == 2 && day.as_str() >= "01" && day.as_str() <= max_day(m) {
        Ok(format!("--{}-{}", mo, day))
    } else {
        Err(Invalid)
    }
}

fn datemonthday(s: &str) -> R {
    let c = caps(MONTHDAY_PATTERN, s).ok_or(Invalid)?;
    let mo = z2(&c[1]);
    let day = z2(&c[2]);
    let m: i64 = mo.parse().map_err(|_| Invalid)?;
    if mo.len() == 2 && day.as_str() >= "01" && day.as_str() <= max_day(m) {
        Ok(format!("--{}-{}", mo, day))
    } else {
        Err(Invalid)
    }
}

fn datedaymonthyear_tr2(s: &str) -> R {
    date_day_month_year(s, DAYMONTHYEAR_PATTERN, None, 1, 2, 3)
}
fn datedaymonthyear_tr4(s: &str) -> R {
    date_day_month_year(
        &to_ascii_digits_devanagari(s),
        DAYMONTHYEAR_PATTERN,
        None,
        1,
        2,
        3,
    )
}
fn to_ascii_digits_devanagari(s: &str) -> String {
    s.chars()
        .map(|c| {
            if ('\u{966}'..='\u{96F}').contains(&c) {
                char::from(b'0' + (c as u32 - 0x966) as u8)
            } else {
                c
            }
        })
        .collect()
}
fn to_ascii_digits_jp(s: &str) -> String {
    s.chars()
        .map(|c| {
            if ('\u{FF10}'..='\u{FF19}').contains(&c) {
                char::from(b'0' + (c as u32 - 0xFF10) as u8)
            } else {
                c
            }
        })
        .collect()
}
fn datemonthdayyear(s: &str) -> R {
    date_day_month_year(s, MONTHDAYYEAR_PATTERN, None, 2, 1, 3)
}
fn datemonthyear_tr3(s: &str) -> R {
    let c = caps(MONTHYEAR_PATTERN, s).ok_or(Invalid)?;
    num_month_year(&c[1], &c[2])
}
fn datemonthyear_tr4(s: &str) -> R {
    datemonthyear_tr3(&to_ascii_digits_devanagari(s))
}
fn dateyearmonth(s: &str) -> R {
    let c = caps(YEARMONTH_PATTERN, s).ok_or(Invalid)?;
    num_month_year(&c[2], &c[1])
}
fn dateyearmonth_tr4(s: &str) -> R {
    dateyearmonth(&to_ascii_digits_jp(s))
}
fn dateyearmonthday(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(YEARMONTHDAY_PATTERN, &s).ok_or(Invalid)?;
    let y = yr4(&c[1]);
    let m = z2(&c[2]);
    let d = z2(&c[3]);
    if check_date(&y, m.parse().unwrap_or(0), &d) {
        Ok(format!("{}-{}-{}", y, m, d))
    } else {
        Err(Invalid)
    }
}

fn datedaymonthdk(s: &str) -> R {
    let c = caps(DAYMONTH_DK_PATTERN, s).ok_or(Invalid)?;
    let m = monthnumber(&c[2].to_lowercase()).ok_or(Invalid)? as i64;
    if !dk_month_ok(&c, 3, 4) {
        return Err(Invalid);
    }
    gmonthday(m, &c[1])
}
fn datedaymonthyeardk(s: &str) -> R {
    let c = caps(DAYMONTHYEAR_DK_PATTERN, s).ok_or(Invalid)?;
    let m = monthnumber(&c[2].to_lowercase()).ok_or(Invalid)? as i64;
    if !dk_month_ok(&c, 3, 4) {
        return Err(Invalid);
    }
    let y = yr4(&c[5]);
    let d = z2(&c[1]);
    if check_date(&y, m, &d) {
        Ok(format!("{}-{:02}-{}", y, m, d))
    } else {
        Err(Invalid)
    }
}
fn datemonthyeardk(s: &str) -> R {
    let c = caps(MONTHYEAR_DK_PATTERN, s).ok_or(Invalid)?;
    let m = monthnumber(&c[1].to_lowercase()).ok_or(Invalid)?;
    if !dk_month_ok(&c, 2, 3) {
        return Err(Invalid);
    }
    Ok(format!("{}-{:02}", yr4(&c[4]), m))
}

fn datemonthyearin(s: &str) -> R {
    let c = caps(MONTHYEAR_IN_PATTERN, s).ok_or(Invalid)?;
    let m = gregorian_hindi_month_number(&c[1]).ok_or(Invalid)?;
    Ok(format!(
        "{}-{:02}",
        yr4(&to_ascii_digits_devanagari(&c[2])),
        m
    ))
}

fn datedaymonthyearin(s: &str, pat: &'static str) -> R {
    let c = caps(pat, s).ok_or(Invalid)?;
    let y = yr4(&to_ascii_digits_devanagari(&c[3]));
    let mo = match gregorian_hindi_month_number(&c[2]) {
        Some(m) => m as i64,
        None => num(&c[2]).ok_or(Invalid)?,
    };
    let d = z2(&to_ascii_digits_devanagari(&c[1]));
    if check_date(&y, mo, &d) {
        Ok(format!("{}-{:02}-{}", y, mo, d))
    } else {
        Err(Invalid)
    }
}

fn saka_to_gregorian(s_yr: i64, s_mo: i64, s_day: i64) -> Option<(i64, i64, i64)> {
    const LEN: [i64; 12] = [30, 31, 31, 31, 31, 31, 30, 30, 30, 30, 30, 30];
    const OFF: [(i64, i64, i64); 12] = [
        (3, 22, 0),
        (4, 21, 0),
        (5, 22, 0),
        (6, 22, 0),
        (7, 23, 0),
        (8, 23, 0),
        (9, 23, 0),
        (10, 23, 0),
        (11, 22, 0),
        (12, 22, 0),
        (1, 21, 1),
        (2, 20, 1),
    ];
    const LAST: [i64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let leap = |y: i64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let mut g_yr = s_yr + 78;
    let starts_leap = leap(g_yr);
    if g_yr < 0 || !(1..=12).contains(&s_mo) {
        return None;
    }
    let mut mlen = LEN[(s_mo - 1) as usize];
    if starts_leap && s_mo == 1 {
        mlen += 1;
    }
    if s_day < 1 || s_day > mlen {
        return None;
    }
    let (mut g_mo, mut g_off, yoff) = OFF[(s_mo - 1) as usize];
    if starts_leap && s_mo == 1 {
        g_off -= 1;
    }
    g_yr += yoff;
    let mut glen = LAST[(g_mo - 1) as usize];
    if g_mo == 2 && leap(g_yr) {
        glen += 1;
    }
    let mut g_day = g_off + s_day - 1;
    if g_day > glen {
        g_day -= glen;
        g_mo += 1;
        if g_mo == 13 {
            g_mo = 1;
            g_yr += 1;
        }
    }
    Some((g_yr, g_mo, g_day))
}

fn calindaymonthyear(s: &str) -> R {
    let c = caps(DAYMONTHYEAR_IN_IND_PATTERN, s).ok_or(Invalid)?;
    let mc = caps(SAKA_MONTH_PATTERN, &c[2]).ok_or(Invalid)?;
    let mo = (1..=12)
        .rev()
        .find(|i| mc.get(*i).is_some())
        .ok_or(Invalid)? as i64;
    let day = num(&c[1]).ok_or(Invalid)?;
    let yr_s = g(&c, 15).ok_or(Invalid)?;
    let yr_s = to_ascii_digits_devanagari(yr_s);
    let yr_s = if yr_s.chars().count() == 2 {
        if yr_s.as_str() > "21" || (yr_s == "21" && mo >= 10 && day >= 11) {
            format!("19{}", yr_s)
        } else {
            format!("20{}", yr_s)
        }
    } else {
        yr_s
    };
    let yr = num(&yr_s).ok_or(Invalid)?;
    let (y, m, d) = saka_to_gregorian(yr, mo, day).ok_or(Invalid)?;
    Ok(format!("{}-{:02}-{:02}", y, m, d))
}

fn era_year(era: &str, yr: &str) -> Option<i64> {
    let start = match era {
        "令和" | "令" => 2018,
        "平成" | "平" => 1988,
        "明治" | "明" => 1867,
        "大正" | "大" => 1911,
        "昭和" | "昭" => 1925,
        _ => return None,
    };
    Some(start + if yr == "元" { 1 } else { num(yr)? })
}

fn dateerayearmonthdayjp(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(ERAYEARMONTHDAYJP_PATTERN, &s).ok_or(Invalid)?;
    let y = era_year(&c[1], &c[2]).ok_or(Invalid)?.to_string();
    let m = z2(&c[4]);
    let d = z2(&c[6]);
    if check_date(&y, m.parse().unwrap_or(0), &d) {
        Ok(format!("{}-{}-{}", y, m, d))
    } else {
        Err(Invalid)
    }
}
fn dateerayearmonthjp(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(ERAYEARMONTHJP_PATTERN, &s).ok_or(Invalid)?;
    let y = era_year(&c[1], &c[2]).ok_or(Invalid)?;
    let m = z2(&c[4]);
    if m.as_str() >= "01" && m.as_str() <= "12" {
        Ok(format!("{}-{}", y, m))
    } else {
        Err(Invalid)
    }
}
fn dateyearmonthdaycjk(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(YEARMONTHDAYCJK_PATTERN, &s).ok_or(Invalid)?;
    let y = yr4(&c[1]);
    let m = z2(&c[3]);
    let d = z2(&c[5]);
    if check_date(&y, m.parse().unwrap_or(0), &d) {
        Ok(format!("{}-{}-{}", y, m, d))
    } else {
        Err(Invalid)
    }
}
fn dateyearmonthcjk(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(YEARMONTHCJK_PATTERN, &s).ok_or(Invalid)?;
    num_month_year(&c[3], &c[1])
}

// numbers

fn numdotdecimal(s: &str) -> R {
    if re(NUM_DOT_DECIMAL_PATTERN).is_match(s) {
        Ok(strip_chars(s, &[',', ' ', '\u{A0}']))
    } else {
        Err(Invalid)
    }
}
fn numcommadecimal(s: &str) -> R {
    if re(NUM_COMMA_DECIMAL_PATTERN).is_match(s) {
        Ok(strip_chars(s, &['.', ' ', '\u{A0}']).replace(',', "."))
    } else {
        Err(Invalid)
    }
}
fn numdotdecimal_tr4(s: &str) -> R {
    if !re(NUM_DOT_DECIMAL_TR4_PATTERN).is_match(s) {
        return Err(Invalid);
    }
    let r = strip_chars(s, &[',', ' ', '\u{A0}']);
    if is_decimal(&r) {
        canonical_number(&r)
    } else {
        Err(Invalid)
    }
}
fn numcommadecimal_tr4(s: &str) -> R {
    if !re(NUM_COMMA_DECIMAL_TR4_PATTERN).is_match(s) {
        return Err(Invalid);
    }
    let r = strip_chars(s, &['.', ' ', '\u{A0}']).replace(',', ".");
    if is_decimal(&r) {
        canonical_number(&r)
    } else {
        Err(Invalid)
    }
}
fn numdotdecimal_apos(s: &str) -> R {
    if !re(NUM_DOT_DECIMAL_APOS_PATTERN).is_match(s) {
        return Err(Invalid);
    }
    let r = strip_chars(&strip_chars(s, APOS), &[',', ' ', '\u{A0}']);
    if is_decimal(&r) {
        canonical_number(&r)
    } else {
        Err(Invalid)
    }
}
fn numcommadecimal_apos(s: &str) -> R {
    if !re(NUM_COMMA_DECIMAL_APOS_PATTERN).is_match(s) {
        return Err(Invalid);
    }
    let r = strip_chars(&strip_chars(s, APOS), &['.', ' ', '\u{A0}']).replace(',', ".");
    if is_decimal(&r) {
        canonical_number(&r)
    } else {
        Err(Invalid)
    }
}
fn numdotdecimalin(s: &str) -> R {
    let c = caps(NUM_DOT_DECIMAL_IN_PATTERN, s).ok_or(Invalid)?;
    let groups: Vec<&str> = (1..c.len()).filter_map(|i| g(&c, i)).collect();
    let last = groups.last().ok_or(Invalid)?;
    let fract = if last.starts_with('.') { *last } else { "" };
    Ok(format!(
        "{}{}",
        strip_chars(groups[0], &[',', ' ', '\u{A0}']),
        fract
    ))
}
fn numdotdecimalin_tr4(s: &str) -> R {
    canonical_number(&numdotdecimalin(s)?)
}
fn numunitdecimal(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(NUM_UNIT_DECIMAL_PATTERN, &s).ok_or(Invalid)?;
    let major = strip_chars(&c[1], &['.', ',', '\u{FF0C}', '\u{FF0E}']);
    Ok(format!("{}.{}", major, z2(&c[4])))
}
fn numunitdecimal_tr4(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(NUM_UNIT_DECIMAL_TR4_PATTERN, &s).ok_or(Invalid)?;
    let major = strip_chars(&c[1], &['.', ',', '\u{FF0C}', '\u{FF0E}']);
    let fract = z2(&c[3]);
    if major.is_empty() || fract.is_empty() {
        return Err(Invalid);
    }
    canonical_number(&format!("{}.{}", major, fract))
}
fn numunitdecimal_apos(s: &str) -> R {
    let s = to_ascii_digits_jp(s);
    let c = caps(NUM_UNIT_DECIMAL_APOS_PATTERN, &s).ok_or(Invalid)?;
    let major = strip_chars(
        &strip_chars(&c[1], APOS),
        &['.', ',', '\u{FF07}', '\u{FF0C}', '\u{FF0E}'],
    );
    let fract = z2(&c[3]);
    if major.is_empty() || fract.is_empty() {
        return Err(Invalid);
    }
    canonical_number(&format!("{}.{}", major, fract))
}
fn numunitdecimalin(s: &str) -> R {
    let c = caps(NUM_UNIT_DECIMAL_IN_PATTERN, s).ok_or(Invalid)?;
    let groups: Vec<&str> = (1..c.len()).filter_map(|i| g(&c, i)).collect();
    if groups.len() < 2 {
        return Err(Invalid);
    }
    Ok(format!(
        "{}.{}",
        strip_chars(groups[0], &[',', ' ', '\u{A0}']),
        z2(groups[groups.len() - 2])
    ))
}
fn zerodash(s: &str) -> R {
    if re(ZERO_DASH_PATTERN).is_match(s) {
        Ok("0".into())
    } else {
        Err(Invalid)
    }
}

// ------------------------------------------------------------------------------------
// registry versions

fn tr1(name: &str, s: &str) -> R {
    match name {
        "dateslashus" => dateslashus(s),
        "dateslasheu" => dateslasheu(s),
        "datedotus" => datedotus(s),
        "datedoteu" => datedoteu(s),
        "datelongus" => {
            date_day_month_year(s, DATE_LONG_US_TR1_PATTERN, Some(monthnumber), 2, 1, 3)
        }
        "dateshortus" => {
            date_day_month_year(s, DATE_SHORT_US_TR1_PATTERN, Some(monthnumber), 2, 1, 3)
        }
        "datelonguk" => {
            date_day_month_year(s, DATE_LONG_UK_TR1_PATTERN, Some(monthnumber), 1, 2, 3)
        }
        "dateshortuk" => {
            date_day_month_year(s, DATE_SHORT_UK_TR1_PATTERN, Some(monthnumber), 1, 2, 3)
        }
        "numcommadot" => {
            if re(NUM_COMMA_DOT_PATTERN).is_match(s) {
                Ok(s.replace(',', ""))
            } else {
                Err(Invalid)
            }
        }
        "numdash" => {
            if re(NUM_DASH_PATTERN).is_match(s) {
                Ok(s.replace('-', "0"))
            } else {
                Err(Invalid)
            }
        }
        "numspacedot" => {
            if re(NUM_SPACE_DOT_PATTERN).is_match(s) {
                Ok(strip_chars(s, &[' ', '\u{A0}']))
            } else {
                Err(Invalid)
            }
        }
        "numdotcomma" => {
            if re(NUM_DOT_COMMA_PATTERN).is_match(s) {
                Ok(s.replace('.', "").replace(',', "."))
            } else {
                Err(Invalid)
            }
        }
        "numcomma" => {
            if re(NUM_COMMA_PATTERN).is_match(s) {
                Ok(s.replace(',', "."))
            } else {
                Err(Invalid)
            }
        }
        "numspacecomma" => {
            if re(NUM_SPACE_COMMA_PATTERN).is_match(s) {
                Ok(strip_chars(s, &[' ', '\u{A0}']).replace(',', "."))
            } else {
                Err(Invalid)
            }
        }
        "datelongdaymonthuk" => {
            date_day_month(s, DAYMONTH_LONG_EN_TR1_PATTERN, Some(monthnumber), 1, 2)
        }
        "dateshortdaymonthuk" => {
            date_day_month(s, DAYMONTH_SHORT_EN_TR1_PATTERN, Some(monthnumber), 1, 2)
        }
        "datelongmonthdayus" => {
            date_day_month(s, MONTHDAY_LONG_EN_TR1_PATTERN, Some(monthnumber), 2, 1)
        }
        "dateshortmonthdayus" => {
            date_day_month(s, MONTHDAY_SHORT_EN_TR1_PATTERN, Some(monthnumber), 2, 1)
        }
        "dateslashdaymontheu" => {
            let c = caps(DAYMONTHSLASH_PATTERN, s).ok_or(Invalid)?;
            Ok(format!("--{}-{}", z2(&c[2]), z2(&c[1])))
        }
        "dateslashmonthdayus" => {
            let c = caps(MONTHDAYSLASH_PATTERN, s).ok_or(Invalid)?;
            Ok(format!("--{}-{}", z2(&c[1]), z2(&c[2])))
        }
        "datelongyearmonth" => date_month_year(s, YEARMONTH_LONG_EN_TR1_PATTERN, monthnumber, 2, 1),
        "dateshortyearmonth" => {
            date_month_year(s, YEARMONTH_SHORT_EN_TR1_PATTERN, monthnumber, 2, 1)
        }
        "datelongmonthyear" => date_month_year(s, MONTHYEAR_LONG_EN_TR1_PATTERN, monthnumber, 1, 2),
        "dateshortmonthyear" => {
            date_month_year(s, MONTHYEAR_SHORT_EN_TR1_PATTERN, monthnumber, 1, 2)
        }
        _ => Err(TransformError::UnknownFormat),
    }
}

fn tr2(name: &str, s: &str) -> R {
    match name {
        "booleanfalse" => Ok("false".into()),
        "booleantrue" => Ok("true".into()),
        "datedaymonth" => datedaymonth_tr2(s),
        "datedaymonthen" => date_day_month(s, DAYMONTH_EN_PATTERN, Some(monthnumber), 1, 2),
        "datedaymonthyear" => datedaymonthyear_tr2(s),
        "datedaymonthyearen" => {
            date_day_month_year(s, DAYMONTHYEAR_EN_PATTERN, Some(monthnumber), 1, 2, 3)
        }
        "dateerayearmonthdayjp" => dateerayearmonthdayjp(s),
        "dateerayearmonthjp" => dateerayearmonthjp(s),
        "datemonthday" => datemonthday(s),
        "datemonthdayen" => date_day_month(s, MONTHDAY_EN_PATTERN, Some(monthnumber), 2, 1),
        "datemonthdayyear" => datemonthdayyear(s),
        "datemonthdayyearen" => {
            date_day_month_year(s, MONTHDAYYEAR_EN_PATTERN, Some(monthnumber), 2, 1, 3)
        }
        "datemonthyearen" => date_month_year(s, MONTHYEAR_EN_PATTERN, monthnumber, 1, 2),
        "dateyearmonthdaycjk" => dateyearmonthdaycjk(s),
        "dateyearmonthen" => date_month_year(s, YEARMONTH_EN_PATTERN, monthnumber, 2, 1),
        "dateyearmonthcjk" => dateyearmonthcjk(s),
        "nocontent" => Ok(String::new()),
        "numcommadecimal" => numcommadecimal(s),
        "zerodash" => zerodash(s),
        "numdotdecimal" => numdotdecimal(s),
        "numunitdecimal" => numunitdecimal(s),
        _ => Err(TransformError::UnknownFormat),
    }
}

fn tr3(name: &str, s: &str) -> R {
    match name {
        "calindaymonthyear" => calindaymonthyear(s),
        "datedaymonthdk" => datedaymonthdk(s),
        "datedaymonthyeardk" => datedaymonthyeardk(s),
        "datedaymonthyearin" => datedaymonthyearin(s, DAYMONTHYEAR_IN_PATTERN_TR3),
        "datemonthyear" => datemonthyear_tr3(s),
        "datemonthyeardk" => datemonthyeardk(s),
        "datemonthyearin" => datemonthyearin(s),
        "dateyearmonthday" => dateyearmonthday(s),
        "numdotdecimalin" => numdotdecimalin(s),
        "numunitdecimalin" => numunitdecimalin(s),
        _ => tr2(name, s),
    }
}

fn dmy(s: &str, pat: &'static str) -> R {
    date_day_month_year(s, pat, Some(monthnumber), 1, 2, 3)
}
fn dm(s: &str, pat: &'static str) -> R {
    date_day_month(s, pat, Some(monthnumber), 1, 2)
}
fn my(s: &str, pat: &'static str) -> R {
    date_month_year(s, pat, monthnumber, 1, 2)
}

fn tr4(name: &str, s: &str) -> R {
    match name {
        "date-day-month" => datedaymonth_tr2(s),
        "date-day-monthname-bg" => dm(s, DAYMONTH_BG_PATTERN),
        "date-day-monthname-cs" => {
            date_day_month(s, DAYMONTH_CS_PATTERN, Some(monthnumbercs), 1, 2)
        }
        "date-day-monthname-da" | "date-day-monthname-sv" => datedaymonthdk(s),
        "date-day-monthname-de" => dm(s, DAYMONTH_DE_PATTERN),
        "date-day-monthname-el" => dm(s, DAYMONTH_EL_PATTERN),
        "date-day-monthname-en" => dm(s, DAYMONTH_EN_PATTERN),
        "date-day-monthname-es" => dm(s, DAYMONTH_ES_PATTERN),
        "date-day-monthname-et" => dm(s, DAYMONTH_ET_PATTERN),
        "date-day-monthname-fi" => {
            date_day_month(s, DAYMONTH_FI_PATTERN, Some(monthnumberfi), 1, 2)
        }
        "date-day-monthname-fr" => dm(s, DAYMONTH_FR_PATTERN),
        "date-day-monthname-hr" => {
            date_day_month(s, DAYMONTH_HR_PATTERN, Some(monthnumberhr), 1, 2)
        }
        "date-day-monthname-it" => dm(s, DAYMONTH_IT_PATTERN),
        "date-day-monthname-lv" => dm(s, DAYMONTH_LV_PATTERN),
        "date-day-monthname-nl" => dm(s, DAYMONTH_NL_PATTERN),
        "date-day-monthname-no" => dm(s, DAYMONTH_NO_PATTERN),
        "date-day-monthname-pl" => {
            date_day_month(s, DAYMONTH_PL_PATTERN, Some(monthnumberpl), 1, 2)
        }
        "date-day-monthname-pt" => dm(s, DAYMONTH_PT_PATTERN),
        "date-day-monthname-ro" => dm(s, DAYMONTH_RO_PATTERN),
        "date-day-monthname-sk" => dm(s, DAYMONTH_SK_PATTERN),
        "date-day-monthname-sl" => dm(s, DAYMONTH_SL_PATTERN),
        "date-day-monthroman" => {
            date_day_month(s, DAYMONTH_ROMAN_PATTERN, Some(monthnumberroman), 1, 2)
        }
        "date-day-month-year" => datedaymonthyear_tr4(s),
        "date-day-monthname-year-bg" => dmy(s, DAYMONTHYEAR_BG_PATTERN),
        "date-day-monthname-year-cs" => {
            date_day_month_year(s, DAYMONTHYEAR_CS_PATTERN, Some(monthnumbercs), 1, 2, 3)
        }
        "date-day-monthname-year-da" | "date-day-monthname-year-sv" => datedaymonthyeardk(s),
        "date-day-monthname-year-de" => dmy(s, DAYMONTHYEAR_DE_PATTERN),
        "date-day-monthname-year-el" => dmy(s, DAYMONTHYEAR_EL_PATTERN),
        "date-day-monthname-year-en" => dmy(s, DAYMONTHYEAR_EN_PATTERN),
        "date-day-monthname-year-es" => dmy(s, DAYMONTHYEAR_ES_PATTERN),
        "date-day-monthname-year-et" => dmy(s, DAYMONTHYEAR_ET_PATTERN),
        "date-day-monthname-year-fi" => {
            date_day_month_year(s, DAYMONTHYEAR_FI_PATTERN, Some(monthnumberfi), 1, 2, 3)
        }
        "date-day-monthname-year-fr" => dmy(s, DAYMONTHYEAR_FR_PATTERN),
        "date-day-monthname-year-hi" => datedaymonthyearin(s, DAYMONTHYEAR_IN_PATTERN_TR4),
        "date-day-monthname-year-hr" => {
            date_day_month_year(s, DAYMONTHYEAR_HR_PATTERN, Some(monthnumberhr), 1, 2, 3)
        }
        "date-day-monthname-year-it" => dmy(s, DAYMONTHYEAR_IT_PATTERN),
        "date-day-monthname-year-nl" => dmy(s, DAYMONTHYEAR_NL_PATTERN),
        "date-day-monthname-year-no" => dmy(s, DAYMONTHYEAR_NO_PATTERN),
        "date-day-monthname-year-pl" => {
            date_day_month_year(s, DAYMONTHYEAR_PL_PATTERN, Some(monthnumberpl), 1, 2, 3)
        }
        "date-day-monthname-year-pt" => dmy(s, DAYMONTHYEAR_PT_PATTERN),
        "date-day-monthname-year-ro" => dmy(s, DAYMONTHYEAR_RO_PATTERN),
        "date-day-monthname-year-sk" => dmy(s, DAYMONTHYEAR_SK_PATTERN),
        "date-day-monthname-year-sl" => dmy(s, DAYMONTHYEAR_SL_PATTERN),
        "date-day-monthroman-year" => date_day_month_year(
            s,
            DAYMONTHYEAR_ROMAN_PATTERN,
            Some(monthnumberroman),
            1,
            2,
            7,
        ),
        "date-ind-day-monthname-year-hi" => calindaymonthyear(s),
        "date-jpn-era-year-month-day" => dateerayearmonthdayjp(s),
        "date-jpn-era-year-month" => dateerayearmonthjp(s),
        "date-monthname-day-en" => date_day_month(s, MONTHDAY_EN_PATTERN, Some(monthnumber), 2, 1),
        "date-monthname-day-hu" => date_day_month(s, MONTHDAY_HU_PATTERN, Some(monthnumber), 2, 1),
        "date-monthname-day-lt" => {
            date_day_month(s, MONTHDAY_LT_PATTERN, Some(monthnumberlt), 2, 1)
        }
        "date-monthname-day-year-en" => {
            date_day_month_year(s, MONTHDAYYEAR_EN_PATTERN, Some(monthnumber), 2, 1, 3)
        }
        "date-month-day" => datemonthday(s),
        "date-month-day-year" => datemonthdayyear(s),
        "date-month-year" => datemonthyear_tr4(s),
        "date-monthname-year-bg" => my(s, MONTHYEAR_BG_PATTERN),
        "date-monthname-year-cs" => date_month_year(s, MONTHYEAR_CS_PATTERN, monthnumbercs, 1, 2),
        "date-monthname-year-da" | "date-monthname-year-sv" => datemonthyeardk(s),
        "date-monthname-year-de" => my(s, MONTHYEAR_DE_PATTERN),
        "date-monthname-year-el" => my(s, MONTHYEAR_EL_PATTERN),
        "date-monthname-year-en" => my(s, MONTHYEAR_EN_PATTERN),
        "date-monthname-year-es" => my(s, MONTHYEAR_ES_PATTERN),
        "date-monthname-year-et" => my(s, MONTHYEAR_ET_PATTERN),
        "date-monthname-year-fi" => date_month_year(s, MONTHYEAR_FI_PATTERN, monthnumberfi, 1, 2),
        "date-monthname-year-fr" => my(s, MONTHYEAR_FR_PATTERN),
        "date-monthname-year-hi" => datemonthyearin(s),
        "date-monthname-year-hr" => date_month_year(s, MONTHYEAR_HR_PATTERN, monthnumberhr, 1, 2),
        "date-monthname-year-it" => my(s, MONTHYEAR_IT_PATTERN),
        "date-monthname-year-nl" => my(s, MONTHYEAR_NL_PATTERN),
        "date-monthname-year-no" => my(s, MONTHYEAR_NO_PATTERN),
        "date-monthname-year-pl" => date_month_year(s, MONTHYEAR_PL_PATTERN, monthnumberpl, 1, 2),
        "date-monthname-year-pt" => my(s, MONTHYEAR_PT_PATTERN),
        "date-monthname-year-ro" => my(s, MONTHYEAR_RO_PATTERN),
        "date-monthname-year-sk" => my(s, MONTHYEAR_SK_PATTERN),
        "date-monthname-year-sl" => my(s, MONTHYEAR_SL_PATTERN),
        "date-monthroman-year" => {
            date_month_year(s, MONTHYEAR_ROMAN_PATTERN, monthnumberroman, 1, 6)
        }
        "date-year-day-monthname-lv" => {
            date_day_month_year(s, YEARDAYMONTH_LV_PATTERN, Some(monthnumber), 2, 3, 1)
        }
        "date-year-month" => dateyearmonth_tr4(s),
        "date-year-month-day" => dateyearmonthday(s),
        "date-year-monthname-en" => date_month_year(s, YEARMONTH_EN_PATTERN, monthnumber, 2, 1),
        "date-year-monthname-hu" => date_month_year(s, YEARMONTH_HU_PATTERN, monthnumber, 2, 1),
        "date-year-monthname-day-hu" => {
            date_day_month_year(s, YEARMONTHDAY_HU_PATTERN, Some(monthnumber), 3, 2, 1)
        }
        "date-year-monthname-day-lt" => {
            date_day_month_year(s, YEARMONTHDAY_LT_PATTERN, Some(monthnumberlt), 3, 2, 1)
        }
        "date-year-monthname-lt" => date_month_year(s, YEARMONTH_LT_PATTERN, monthnumberlt, 2, 1),
        "date-year-monthname-lv" => date_month_year(s, YEARMONTH_LV_PATTERN, monthnumber, 2, 1),
        "fixed-empty" => Ok(String::new()),
        "fixed-false" => Ok("false".into()),
        "fixed-true" => Ok("true".into()),
        "fixed-zero" => Ok("0".into()),
        "num-comma-decimal" => numcommadecimal_tr4(s),
        "num-dot-decimal" => numdotdecimal_tr4(s),
        "numdotdecimalin" => numdotdecimalin_tr4(s),
        "num-unit-decimal" => numunitdecimal_tr4(s),
        _ => Err(TransformError::UnknownFormat),
    }
}

fn tr5(name: &str, s: &str) -> R {
    match name {
        "date-day-monthname-cy" => {
            date_day_month(s, DAYMONTH_CY_PATTERN, Some(monthnumbercy), 1, 2)
        }
        "date-day-monthname-year-cy" => {
            date_day_month_year(s, DAYMONTHYEAR_CY_PATTERN, Some(monthnumbercy), 1, 2, 3)
        }
        "date-monthname-year-cy" => date_month_year(s, MONTHYEAR_CY_PATTERN, monthnumbercy, 1, 2),
        "num-comma-decimal-apos" => numcommadecimal_apos(s),
        "num-dot-decimal-apos" => numdotdecimal_apos(s),
        "num-unit-decimal-apos" => numunitdecimal_apos(s),
        _ => tr4(name, s),
    }
}

// ------------------------------------------------------------------------------------
// SEC transformations (2015-08-31 and later additions) without lookup tables

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// English number words ("one hundred twenty-three thousand", "no", "none") → integer text.
fn words_to_number(s: &str) -> Option<String> {
    let t = s.trim().to_lowercase();
    let t = t.trim_end_matches('.');
    if matches!(t, "no" | "none" | "nil") {
        return Some("0".into());
    }
    let mut total: u128 = 0;
    let mut current: u128 = 0;
    let mut any = false;
    for w in t
        .split(|c: char| c.is_whitespace() || c == '-' || c == ',')
        .filter(|w| !w.is_empty())
    {
        if w == "and" {
            continue;
        }
        any = true;
        if let Some(v) = ONES.iter().position(|x| *x == w) {
            current += v as u128;
        } else if let Some(v) = TENS.iter().position(|x| !x.is_empty() && *x == w) {
            current += 10 * v as u128;
        } else if w == "hundred" {
            current = current.max(1) * 100;
        } else {
            let scale: u128 = match w {
                "thousand" => 1_000,
                "million" => 1_000_000,
                "billion" => 1_000_000_000,
                "trillion" => 1_000_000_000_000,
                _ => return None,
            };
            total += current.max(1) * scale;
            current = 0;
        }
    }
    if !any {
        return None;
    }
    Some((total + current).to_string())
}

fn duration(s: &str, unit: char) -> R {
    let t = s.trim();
    let v = if let Some(n) = crate::schema::is_decimal_lexical(t).then(|| t.to_string()) {
        n
    } else {
        words_to_number(t).ok_or(Invalid)?
    };
    let d = crossfoot_core::Decimal::parse(&v).ok_or(Invalid)?;
    if d.is_negative() {
        return Err(Invalid);
    }
    let c = d.canonical();
    Ok(match unit {
        'Y' => format!("P{}Y", c),
        'M' => format!("P{}M", c),
        'W' => format!(
            "P{}D",
            crossfoot_core::Decimal::from_i64(7).mul(&d).canonical()
        ),
        'D' => format!("P{}D", c),
        _ => format!("PT{}H", c),
    })
}

/// "two years and six months", "1 year, 3 days" → `P2Y6M`, `P1Y3D` (weeks become days).
fn duration_words(s: &str) -> R {
    let t = s.trim().to_lowercase();
    if matches!(t.as_str(), "no" | "none" | "nil" | "zero") {
        return Ok("P0D".into());
    }
    let (mut y, mut m, mut d) = (0u128, 0u128, 0u128);
    let mut any = false;
    let mut pending: Vec<&str> = Vec::new();
    for w in t
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
    {
        let unit = match w {
            "year" | "years" => Some('Y'),
            "month" | "months" => Some('M'),
            "week" | "weeks" => Some('W'),
            "day" | "days" => Some('D'),
            _ => None,
        };
        match unit {
            None => {
                if w != "and" {
                    pending.push(w);
                }
            }
            Some(u) => {
                let words = pending.join(" ");
                pending.clear();
                let n: u128 = if words.chars().all(|c| c.is_ascii_digit()) && !words.is_empty() {
                    words.parse().map_err(|_| Invalid)?
                } else {
                    words_to_number(&words)
                        .ok_or(Invalid)?
                        .parse()
                        .map_err(|_| Invalid)?
                };
                any = true;
                match u {
                    'Y' => y += n,
                    'M' => m += n,
                    'W' => d += 7 * n,
                    _ => d += n,
                }
            }
        }
    }
    if !any || !pending.is_empty() {
        return Err(Invalid);
    }
    let mut out = String::from("P");
    if y > 0 {
        out.push_str(&format!("{}Y", y));
    }
    if m > 0 {
        out.push_str(&format!("{}M", m));
    }
    if d > 0 || out.len() == 1 {
        out.push_str(&format!("{}D", d));
    }
    Ok(out)
}

fn sec(name: &str, s: &str) -> R {
    let t = s.trim();
    match name {
        "numwordsen" | "num-word-en" => words_to_number(t).ok_or(Invalid),
        "numinf" => Ok("INF".into()),
        "numneginf" => Ok("-INF".into()),
        "numnan" => Ok("NaN".into()),
        "duryear" => duration(t, 'Y'),
        "durmonth" => duration(t, 'M'),
        "durweek" => duration(t, 'W'),
        "durday" => duration(t, 'D'),
        "durhour" => duration(t, 'H'),
        "durwordsen" => duration_words(t),
        "boolballotbox" => match t {
            "☐" => Ok("false".into()),
            "☑" | "☒" => Ok("true".into()),
            _ => Err(Invalid),
        },
        "yesnoballotbox" => match t {
            "☐" => Ok("No".into()),
            "☑" | "☒" => Ok("Yes".into()),
            _ => Err(Invalid),
        },
        "datequarterend" => {
            let re_q = Regex::new(r"(?i)^\s*(?:(first|1st|second|2nd|third|3rd|fourth|4th|q[1-4])\s*(?:quarter)?|(q[1-4]))[\s,]*(\d{2}|\d{4})\s*$").map_err(|_| Invalid)?;
            let c = re_q.captures(t).ok_or(Invalid)?;
            let q = c
                .get(1)
                .or(c.get(2))
                .map(|m| m.as_str().to_lowercase())
                .ok_or(Invalid)?;
            let qn = match q.as_str() {
                "first" | "1st" | "q1" => 1,
                "second" | "2nd" | "q2" => 2,
                "third" | "3rd" | "q3" => 3,
                _ => 4,
            };
            let y = yr4(&c[3]);
            Ok(format!(
                "{}-{}",
                y,
                ["03-31", "06-30", "09-30", "12-31"][qn - 1]
            ))
        }
        _ => Err(TransformError::UnknownFormat),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(ns: &str, l: &str, s: &str) -> R {
        apply(&QName::new(ns, l), s)
    }
    fn ok(ns: &str, l: &str, s: &str, want: &str) {
        assert_eq!(t(ns, l, s).as_deref(), Ok(want), "{} {:?}", l, s);
    }
    fn bad(ns: &str, l: &str, s: &str) {
        assert_eq!(t(ns, l, s), Err(Invalid), "{} {:?} should be invalid", l, s);
    }

    #[test]
    fn unknown_formats() {
        assert_eq!(t(IXT1, "foobar", "1"), Err(TransformError::UnknownFormat));
        assert_eq!(
            t("http://example.com/x", "numdotdecimal", "1"),
            Err(TransformError::UnknownFormat)
        );
        // a TR2 name is not part of TR1
        assert_eq!(
            t(IXT1, "numdotdecimal", "1"),
            Err(TransformError::UnknownFormat)
        );
        // TR4 names are hyphenated
        assert_eq!(
            t(IXT4, "numdotdecimal", "1"),
            Err(TransformError::UnknownFormat)
        );
        assert!(is_defined(&QName::new(IXT2, "zerodash")));
        assert!(!is_defined(&QName::new(IXT2, "num-dot-decimal")));
    }

    #[test]
    fn tr1_numbers() {
        ok(IXT1, "numcommadot", "1,234,567.89", "1234567.89");
        ok(IXT1, "numcommadot", "123", "123");
        bad(IXT1, "numcommadot", "1,23");
        bad(IXT1, "numcommadot", "-1,234");
        ok(IXT1, "numdotcomma", "1.234,5", "1234.5");
        ok(IXT1, "numdotcomma", "123.456", "123456");
        bad(IXT1, "numdotcomma", "1,000.00");
        ok(IXT1, "numspacedot", "1 234.5", "1234.5");
        ok(IXT1, "numspacedot", "1\u{a0}234", "1234");
        ok(IXT1, "numspacecomma", "1 234,5", "1234.5");
        ok(IXT1, "numcomma", "123,45", "123.45");
        ok(IXT1, "numcomma", "123", "123");
        ok(IXT1, "numdash", "-", "0");
        bad(IXT1, "numdash", "0");
        ok(IXT0, "numcommadot", "1,000", "1000");
    }

    #[test]
    fn tr1_dates() {
        ok(IXT1, "dateslashus", "08/13/32", "2032-08-13");
        ok(IXT1, "dateslasheu", "31/12/24", "2024-12-31");
        ok(IXT1, "datedotus", "12.31.2024", "2024-12-31");
        ok(IXT1, "datedoteu", "31.12.2024", "2024-12-31");
        ok(IXT1, "datelonguk", "1 January 2025", "2025-01-01");
        ok(IXT1, "datelonguk", "31 December 24", "2024-12-31");
        bad(IXT1, "datelonguk", "13 Jan 2003");
        bad(IXT1, "datelonguk", "13 Januart 2003");
        bad(IXT1, "datelonguk", "31 February 2024");
        ok(IXT1, "dateshortuk", "13 Jan 2003", "2003-01-13");
        bad(IXT1, "dateshortuk", "13 Jat 2003");
        ok(IXT1, "datelongus", "January 13, 2003", "2003-01-13");
        ok(IXT1, "dateshortus", "Jan 13, 2003", "2003-01-13");
        ok(IXT1, "datelongdaymonthuk", "13 August", "--08-13");
        ok(IXT1, "dateshortdaymonthuk", "13 Aug", "--08-13");
        ok(IXT1, "datelongmonthdayus", "August 13", "--08-13");
        ok(IXT1, "dateshortmonthdayus", "Aug 13", "--08-13");
        ok(IXT1, "dateslashdaymontheu", "13/08", "--08-13");
        ok(IXT1, "dateslashmonthdayus", "08/13", "--08-13");
        ok(IXT1, "datelongyearmonth", "2003 August", "2003-08");
        ok(IXT1, "dateshortyearmonth", "2003 Aug", "2003-08");
        ok(IXT1, "datelongmonthyear", "August 2003", "2003-08");
        ok(IXT1, "dateshortmonthyear", "Aug 03", "2003-08");
    }

    #[test]
    fn tr2() {
        ok(IXT2, "numdotdecimal", "1,234,567.89", "1234567.89");
        ok(IXT2, "numdotdecimal", "1 234", "1234");
        bad(IXT2, "numdotdecimal", "12,34");
        ok(IXT2, "numcommadecimal", "1.234,5", "1234.5");
        ok(IXT2, "zerodash", "-", "0");
        ok(IXT2, "zerodash", "\u{2013}", "0");
        bad(IXT2, "zerodash", "0");
        ok(IXT2, "nocontent", "", "");
        ok(IXT2, "booleanfalse", "No", "false");
        ok(IXT2, "booleantrue", "Yes", "true");
        ok(IXT2, "datedaymonthyear", "31.12.2024", "2024-12-31");
        ok(IXT2, "datedaymonthyear", "1/2/24", "2024-02-01");
        bad(IXT2, "datedaymonthyear", "30/2/2024");
        ok(IXT2, "datedaymonthyearen", "31 December 2024", "2024-12-31");
        ok(IXT2, "datedaymonthyearen", "1st January 2025", "2025-01-01");
        ok(IXT2, "datedaymonthyearen", "31 DEC 24", "2024-12-31");
        ok(
            IXT2,
            "datemonthdayyearen",
            "December 31, 2024",
            "2024-12-31",
        );
        ok(IXT2, "datedaymonth", "31/12", "--12-31");
        bad(IXT2, "datedaymonth", "31/04");
        ok(IXT2, "datedaymonthen", "31 December", "--12-31");
        ok(IXT2, "datemonthday", "12/31", "--12-31");
        ok(IXT2, "datemonthdayen", "December 31st", "--12-31");
        ok(IXT2, "datemonthdayyear", "12/31/2024", "2024-12-31");
        ok(IXT2, "datemonthyearen", "December 2024", "2024-12");
        ok(IXT2, "dateyearmonthen", "2024 December", "2024-12");
        ok(IXT2, "numunitdecimal", "12 dollars 50 cents", "12.50");
        ok(IXT2, "numunitdecimal", "1,234 euro 5", "1234.05");
        ok(
            IXT2,
            "dateerayearmonthdayjp",
            "平成元年5月1日",
            "1989-05-01",
        );
        ok(IXT2, "dateerayearmonthjp", "令和2年3月", "2020-03");
        ok(IXT2, "dateyearmonthdaycjk", "2024年12月31日", "2024-12-31");
        ok(IXT2, "dateyearmonthcjk", "２０２４年１２月", "2024-12");
    }

    #[test]
    fn tr3() {
        ok(IXT3, "numdotdecimal", "1,000.5", "1000.5");
        ok(IXT3, "datemonthyear", "12/2024", "2024-12");
        bad(IXT3, "datemonthyear", "13/2024");
        ok(IXT3, "dateyearmonthday", "2024-12-31", "2024-12-31");
        ok(IXT3, "datedaymonthdk", "31. dec.", "--12-31");
        ok(
            IXT3,
            "datedaymonthyeardk",
            "31. december 2024",
            "2024-12-31",
        );
        ok(IXT3, "datemonthyeardk", "dec. 2024", "2024-12");
        ok(IXT3, "numdotdecimalin", "1,23,456.78", "123456.78");
        ok(
            IXT3,
            "numunitdecimalin",
            "1,23,456 rupees 50 paise",
            "123456.50",
        );
        ok(IXT3, "datedaymonthyearin", "31 जनवरी 2024", "2024-01-31");
        ok(IXT3, "datedaymonthyearin", "३१ जनवरी २०२४", "2024-01-31");
        ok(IXT3, "datemonthyearin", "जनवरी 2024", "2024-01");
        ok(IXT3, "calindaymonthyear", "1 Chaitra 1946", "2024-03-21");
    }

    #[test]
    fn tr4() {
        ok(IXT4, "num-dot-decimal", "1,234,567.890", "1234567.89");
        ok(IXT4, "num-dot-decimal", ".5", "0.5");
        ok(IXT4, "num-dot-decimal", "007", "7");
        bad(IXT4, "num-dot-decimal", "1.2.3");
        bad(IXT4, "num-dot-decimal", "-1");
        ok(IXT4, "num-comma-decimal", "1.234,50", "1234.5");
        ok(IXT4, "num-unit-decimal", "12 dollars 5", "12.05");
        ok(IXT4, "fixed-zero", "anything", "0");
        ok(IXT4, "fixed-empty", "x", "");
        ok(IXT4, "fixed-true", "x", "true");
        ok(IXT4, "fixed-false", "x", "false");
        ok(IXT4, "date-day-month-year", "31/12/2024", "2024-12-31");
        ok(
            IXT4,
            "date-day-monthname-year-en",
            "31 December 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-monthname-day-year-en",
            "December 31, 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-de",
            "31. Dezember 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-fr",
            "31 décembre 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-es",
            "31 de diciembre de 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-it",
            "31 dicembre 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-nl",
            "31 december 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-pl",
            "31 grudnia 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-fi",
            "31. joulukuuta 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-cs",
            "31. prosince 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-da",
            "31. december 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-sv",
            "31 dec 2024",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthroman-year",
            "31 XII 2024",
            "2024-12-31",
        );
        ok(IXT4, "date-monthroman-year", "XII 2024", "2024-12");
        ok(IXT4, "date-day-monthname-en", "31 December", "--12-31");
        ok(IXT4, "date-monthname-day-en", "December 31", "--12-31");
        ok(IXT4, "date-month-day", "12/31", "--12-31");
        ok(IXT4, "date-day-month", "31.12", "--12-31");
        ok(IXT4, "date-month-year", "12/2024", "2024-12");
        ok(IXT4, "date-year-month", "2024/12", "2024-12");
        ok(IXT4, "date-year-month-day", "2024-12-31", "2024-12-31");
        ok(IXT4, "date-monthname-year-en", "Dec 2024", "2024-12");
        ok(IXT4, "date-year-monthname-en", "2024 Dec", "2024-12");
        ok(IXT4, "date-monthname-year-de", "Dez 2024", "2024-12");
        ok(
            IXT4,
            "date-year-monthname-day-hu",
            "2024. december 31",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-year-day-monthname-lv",
            "2024. gada 31. decembris",
            "2024-12-31",
        );
        ok(IXT4, "date-monthname-day-hu", "december 31", "--12-31");
        ok(
            IXT4,
            "date-jpn-era-year-month-day",
            "令和6年12月31日",
            "2024-12-31",
        );
        ok(
            IXT4,
            "date-day-monthname-year-hi",
            "31 जनवरी 2024",
            "2024-01-31",
        );
        ok(
            IXT4,
            "date-ind-day-monthname-year-hi",
            "10 Pausa 1946",
            "2024-12-31",
        );
        bad(IXT4, "date-day-monthname-year-en", "32 December 2024");
        bad(IXT4, "date-day-monthname-year-en", "29 February 2023");
        ok(
            IXT4,
            "date-day-monthname-year-en",
            "29 February 2024",
            "2024-02-29",
        );
    }

    #[test]
    fn tr5() {
        ok(IXT5, "num-dot-decimal-apos", "1'234'567.5", "1234567.5");
        ok(IXT5, "num-comma-decimal-apos", "1'234,5", "1234.5");
        ok(IXT5, "num-unit-decimal-apos", "1'234 Fr. 50", "1234.5");
        ok(
            IXT5,
            "date-day-monthname-year-cy",
            "31 Rhagfyr 2024",
            "2024-12-31",
        );
        ok(IXT5, "date-monthname-year-cy", "Rhagfyr 2024", "2024-12");
        ok(IXT5, "date-day-monthname-cy", "31 Rhagfyr", "--12-31");
        // TR5 includes all of TR4
        ok(IXT5, "num-dot-decimal", "1,000", "1000");
        assert_eq!(
            t(IXT4, "num-dot-decimal-apos", "1"),
            Err(TransformError::UnknownFormat)
        );
    }

    #[test]
    fn sec_transforms() {
        ok(
            IXT_SEC,
            "numwordsen",
            "one hundred twenty-three thousand four hundred fifty-six",
            "123456",
        );
        ok(IXT_SEC, "numwordsen", "no", "0");
        ok(IXT_SEC, "numwordsen", "Twelve", "12");
        bad(IXT_SEC, "numwordsen", "lots");
        ok(IXT_SEC, "durday", "30", "P30D");
        ok(IXT_SEC, "duryear", "five", "P5Y");
        ok(IXT_SEC, "durweek", "2", "P14D");
        ok(IXT_SEC, "durhour", "1.5", "PT1.5H");
        ok(IXT_SEC, "boolballotbox", "☒", "true");
        ok(IXT_SEC, "boolballotbox", "☐", "false");
        ok(IXT_SEC, "datequarterend", "Q3 2024", "2024-09-30");
        ok(
            IXT_SEC,
            "datequarterend",
            "fourth quarter 2023",
            "2023-12-31",
        );
        ok(IXT_SEC, "numinf", "x", "INF");
        ok(IXT_SEC, "durwordsen", "two years and six months", "P2Y6M");
        ok(IXT_SEC, "durwordsen", "1 year, 2 weeks", "P1Y14D");
        ok(IXT_SEC, "durwordsen", "none", "P0D");
        bad(IXT_SEC, "durwordsen", "a while");
    }

    #[test]
    fn no_panics_on_odd_input() {
        const NAMES: &[&str] = &[
            "1st",
            "2nd",
            "3rd",
            "boolballotbox",
            "booleanfalse",
            "booleantrue",
            "calindaymonthyear",
            "date-day-month",
            "date-day-month-year",
            "date-day-monthname-bg",
            "date-day-monthname-cs",
            "date-day-monthname-cy",
            "date-day-monthname-da",
            "date-day-monthname-de",
            "date-day-monthname-el",
            "date-day-monthname-en",
            "date-day-monthname-es",
            "date-day-monthname-et",
            "date-day-monthname-fi",
            "date-day-monthname-fr",
            "date-day-monthname-hr",
            "date-day-monthname-it",
            "date-day-monthname-lv",
            "date-day-monthname-nl",
            "date-day-monthname-no",
            "date-day-monthname-pl",
            "date-day-monthname-pt",
            "date-day-monthname-ro",
            "date-day-monthname-sk",
            "date-day-monthname-sl",
            "date-day-monthname-sv",
            "date-day-monthname-year-bg",
            "date-day-monthname-year-cs",
            "date-day-monthname-year-cy",
            "date-day-monthname-year-da",
            "date-day-monthname-year-de",
            "date-day-monthname-year-el",
            "date-day-monthname-year-en",
            "date-day-monthname-year-es",
            "date-day-monthname-year-et",
            "date-day-monthname-year-fi",
            "date-day-monthname-year-fr",
            "date-day-monthname-year-hi",
            "date-day-monthname-year-hr",
            "date-day-monthname-year-it",
            "date-day-monthname-year-nl",
            "date-day-monthname-year-no",
            "date-day-monthname-year-pl",
            "date-day-monthname-year-pt",
            "date-day-monthname-year-ro",
            "date-day-monthname-year-sk",
            "date-day-monthname-year-sl",
            "date-day-monthname-year-sv",
            "date-day-monthroman",
            "date-day-monthroman-year",
            "date-ind-day-monthname-year-hi",
            "date-jpn-era-year-month",
            "date-jpn-era-year-month-day",
            "date-month-day",
            "date-month-day-year",
            "date-month-year",
            "date-monthname-day-en",
            "date-monthname-day-hu",
            "date-monthname-day-lt",
            "date-monthname-day-year-en",
            "date-monthname-year-bg",
            "date-monthname-year-cs",
            "date-monthname-year-cy",
            "date-monthname-year-da",
            "date-monthname-year-de",
            "date-monthname-year-el",
            "date-monthname-year-en",
            "date-monthname-year-es",
            "date-monthname-year-et",
            "date-monthname-year-fi",
            "date-monthname-year-fr",
            "date-monthname-year-hi",
            "date-monthname-year-hr",
            "date-monthname-year-it",
            "date-monthname-year-nl",
            "date-monthname-year-no",
            "date-monthname-year-pl",
            "date-monthname-year-pt",
            "date-monthname-year-ro",
            "date-monthname-year-sk",
            "date-monthname-year-sl",
            "date-monthname-year-sv",
            "date-monthroman-year",
            "date-year-day-monthname-lv",
            "date-year-month",
            "date-year-month-day",
            "date-year-monthname-day-hu",
            "date-year-monthname-day-lt",
            "date-year-monthname-en",
            "date-year-monthname-hu",
            "date-year-monthname-lt",
            "date-year-monthname-lv",
            "datedaymonth",
            "datedaymonthdk",
            "datedaymonthen",
            "datedaymonthyear",
            "datedaymonthyeardk",
            "datedaymonthyearen",
            "datedaymonthyearin",
            "datedoteu",
            "datedotus",
            "dateerayearmonthdayjp",
            "dateerayearmonthjp",
            "datelongdaymonthuk",
            "datelongmonthdayus",
            "datelongmonthyear",
            "datelonguk",
            "datelongus",
            "datelongyearmonth",
            "datemonthday",
            "datemonthdayen",
            "datemonthdayyear",
            "datemonthdayyearen",
            "datemonthyear",
            "datemonthyeardk",
            "datemonthyearen",
            "datemonthyearin",
            "datequarterend",
            "dateshortdaymonthuk",
            "dateshortmonthdayus",
            "dateshortmonthyear",
            "dateshortuk",
            "dateshortus",
            "dateshortyearmonth",
            "dateslashdaymontheu",
            "dateslasheu",
            "dateslashmonthdayus",
            "dateslashus",
            "dateyearmonthcjk",
            "dateyearmonthday",
            "dateyearmonthdaycjk",
            "dateyearmonthen",
            "durday",
            "durhour",
            "durmonth",
            "durweek",
            "duryear",
            "first",
            "fixed-empty",
            "fixed-false",
            "fixed-true",
            "fixed-zero",
            "nocontent",
            "num-comma-decimal",
            "num-comma-decimal-apos",
            "num-dot-decimal",
            "num-dot-decimal-apos",
            "num-unit-decimal",
            "num-unit-decimal-apos",
            "num-word-en",
            "numcomma",
            "numcommadecimal",
            "numcommadot",
            "numdash",
            "numdotcomma",
            "numdotdecimal",
            "numdotdecimalin",
            "numinf",
            "numnan",
            "numneginf",
            "numspacecomma",
            "numspacedot",
            "numunitdecimal",
            "numunitdecimalin",
            "numwordsen",
            "q1",
            "q2",
            "q3",
            "second",
            "third",
            "yesnoballotbox",
            "zerodash",
        ];
        let inputs = [
            "",
            " ",
            "-",
            "0",
            "1",
            "00/00/00",
            "99.99.9999",
            "1 2 3",
            "31 Foo 2024",
            "a b c d",
            "１２３",
            "३१ जनवरी",
            "1,2,3.4.5",
            "2024年13月40日",
            "XIII 2024",
            "IV",
            "--",
            ".",
            ",",
            "12 . 34",
            "9999999999999999999999 December 99999",
            "元年",
            "\u{a0}1\u{a0}",
        ];
        for ns in [IXT0, IXT1, IXT2, IXT3, IXT4, IXT5, IXT_SEC] {
            for n in NAMES {
                for i in inputs {
                    let _ = apply(&QName::new(ns, n), i);
                }
            }
        }
    }

    #[test]
    fn saka_conversion() {
        assert_eq!(saka_to_gregorian(1946, 1, 1), Some((2024, 3, 21)));
        assert_eq!(saka_to_gregorian(1945, 1, 1), Some((2023, 3, 22)));
        assert_eq!(saka_to_gregorian(1946, 12, 30), Some((2025, 3, 21)));
        assert_eq!(saka_to_gregorian(1946, 13, 1), None);
    }
}
