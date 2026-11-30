//! The Inline XBRL Transformation Registry (versions 1–5) and the SEC transformations.
//! Formats are matched by namespace version and local name.

use crossfoot_core::QName;

pub const IXT0: &str = "http://www.xbrl.org/2008/inlineXBRL/transformation";
pub const IXT1: &str = "http://www.xbrl.org/inlineXBRL/transformation/2010-04-20";
pub const IXT2: &str = "http://www.xbrl.org/inlineXBRL/transformation/2011-07-31";
pub const IXT3: &str = "http://www.xbrl.org/inlineXBRL/transformation/2015-02-26";
pub const IXT4: &str = "http://www.xbrl.org/inlineXBRL/transformation/2020-02-12";
pub const IXT5: &str = "http://www.xbrl.org/inlineXBRL/transformation/2022-02-16";
pub const IXT_SEC: &str = "http://www.sec.gov/inlineXBRL/transformation/2015-08-31";

#[derive(Debug, Clone)]
pub enum TransformError {
    UnknownFormat,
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

const MONTHS_EN: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn month_en(s: &str) -> Option<u32> {
    let s = s.trim().trim_end_matches('.').to_lowercase();
    if s.len() < 3 {
        return None;
    }
    for (i, m) in MONTHS_EN.iter().enumerate() {
        if *m == s || (s.len() >= 3 && m.starts_with(&s) && (s.len() == 3 || s == "sept")) || (s == "sept" && i == 8) {
            return Some(i as u32 + 1);
        }
    }
    None
}

fn ymd(y: i64, m: u32, d: u32) -> Result<String, TransformError> {
    if !(1..=12).contains(&m) || d < 1 || d > crossfoot_core::datetime::days_in_month(y, m) {
        return Err(TransformError::Invalid);
    }
    Ok(format!("{:04}-{:02}-{:02}", y, m, d))
}

fn year(s: &str) -> Option<i64> {
    let y: i64 = s.trim().parse().ok()?;
    match s.trim().len() {
        4 => Some(y),
        2 => Some(if y < 50 { 2000 + y } else { 1900 + y }),
        1 => Some(2000 + y),
        _ => None,
    }
}

fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn strip_ordinal(s: &str) -> &str {
    for suf in ["st", "nd", "rd", "th"] {
        if let Some(r) = s.strip_suffix(suf) {
            if r.chars().all(|c| c.is_ascii_digit()) && !r.is_empty() {
                return r;
            }
        }
    }
    s
}

fn num_dot_decimal(s: &str) -> Result<String, TransformError> {
    let t = s.trim();
    if t.is_empty() {
        return Err(TransformError::Invalid);
    }
    // digits with optional , / space / nbsp grouping and optional . fraction
    let mut out = String::new();
    let mut seen_dot = false;
    for c in t.chars() {
        match c {
            '0'..='9' => out.push(c),
            ',' | ' ' | '\u{a0}' | '\u{202f}' | '\'' if !seen_dot => {}
            '.' if !seen_dot => {
                seen_dot = true;
                out.push('.');
            }
            _ => return Err(TransformError::Invalid),
        }
    }
    if out.is_empty() || out == "." || out.ends_with('.') && out.len() == 1 {
        return Err(TransformError::Invalid);
    }
    Ok(out.trim_end_matches('.').to_string())
}

fn num_comma_decimal(s: &str) -> Result<String, TransformError> {
    let t = s.trim();
    if t.is_empty() {
        return Err(TransformError::Invalid);
    }
    let mut out = String::new();
    let mut seen = false;
    for c in t.chars() {
        match c {
            '0'..='9' => out.push(c),
            '.' | ' ' | '\u{a0}' | '\u{202f}' | '\'' if !seen => {}
            ',' if !seen => {
                seen = true;
                out.push('.');
            }
            _ => return Err(TransformError::Invalid),
        }
    }
    if out.is_empty() || out == "." {
        return Err(TransformError::Invalid);
    }
    Ok(out.trim_end_matches('.').to_string())
}

fn date_dmy(s: &str, order: &str) -> Result<String, TransformError> {
    let t = tokens(s);
    if t.len() != 3 {
        return Err(TransformError::Invalid);
    }
    let get = |c: char| -> &str {
        let i = order.find(c).unwrap();
        strip_ordinal(&t[i])
    };
    let d: u32 = get('d').parse().map_err(|_| TransformError::Invalid)?;
    let ms = get('m');
    let m: u32 = match ms.parse() {
        Ok(v) => v,
        Err(_) => month_en(ms).ok_or(TransformError::Invalid)?,
    };
    let y = year(get('y')).ok_or(TransformError::Invalid)?;
    ymd(y, m, d)
}

/// Apply a transformation format to the displayed text.
pub fn apply(format: &QName, raw: &str) -> Result<String, TransformError> {
    let ns = &*format.ns;
    if ![IXT0, IXT1, IXT2, IXT3, IXT4, IXT5, IXT_SEC].contains(&ns) {
        return Err(TransformError::UnknownFormat);
    }
    let name: String = format.local.to_lowercase().replace('-', "");
    let s = raw;
    match name.as_str() {
        "numdotdecimal" | "numcommadot" | "numspacedot" => num_dot_decimal(s),
        "numcommadecimal" | "numdotcomma" | "numspacecomma" => num_comma_decimal(s),
        "numunitdecimal" | "numunitdecimalin" => {
            // "12 dollars 50 cents" style: integer part, unit word, fraction digits
            let t = tokens(s);
            let digits: Vec<&String> = t.iter().filter(|x| x.chars().all(|c| c.is_ascii_digit())).collect();
            match digits.len() {
                1 => Ok(digits[0].clone()),
                2 => Ok(format!("{}.{}", digits[0], digits[1])),
                _ => Err(TransformError::Invalid),
            }
        }
        "zerodash" | "fixedzero" | "numdash" => {
            let t = s.trim();
            if t.is_empty() || name == "fixedzero" || t.chars().all(|c| matches!(c, '-' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}' | '\u{2212}')) {
                Ok("0".into())
            } else {
                Err(TransformError::Invalid)
            }
        }
        "nocontent" | "fixedempty" => Ok(String::new()),
        "booleantrue" | "fixedtrue" => Ok("true".into()),
        "booleanfalse" | "fixedfalse" => Ok("false".into()),
        "datedaymonthyear" | "dateslasheu" | "datedoteu" | "datelonguk" | "dateshortuk" | "datedaymonthyearen" | "datedaymonthnameyearen" | "datedaymonthyear4" => date_dmy(s, "dmy"),
        "datemonthdayyear" | "dateslashus" | "datedotus" | "datelongus" | "dateshortus" | "datemonthdayyearen" | "datemonthnamedayyearen" => date_dmy(s, "mdy"),
        "dateyearmonthday" | "dateyearmonthdayen" => date_dmy(s, "ymd"),
        "datedaymonth" | "datedaymonthen" | "dateslashdaymontheu" | "datedaymonthlonguk" | "datedaymonthshortuk" => {
            let t = tokens(s);
            if t.len() != 2 {
                return Err(TransformError::Invalid);
            }
            let d: u32 = strip_ordinal(&t[0]).parse().map_err(|_| TransformError::Invalid)?;
            let m = t[1].parse().ok().or_else(|| month_en(&t[1])).ok_or(TransformError::Invalid)?;
            if d > crossfoot_core::datetime::days_in_month(2000, m) {
                return Err(TransformError::Invalid);
            }
            Ok(format!("--{:02}-{:02}", m, d))
        }
        "datemonthday" | "datemonthdayen" | "dateslashmonthdayus" | "datemonthdaylongus" | "datemonthdayshortus" => {
            let t = tokens(s);
            if t.len() != 2 {
                return Err(TransformError::Invalid);
            }
            let m = t[0].parse().ok().or_else(|| month_en(&t[0])).ok_or(TransformError::Invalid)?;
            let d: u32 = strip_ordinal(&t[1]).parse().map_err(|_| TransformError::Invalid)?;
            if d > crossfoot_core::datetime::days_in_month(2000, m) {
                return Err(TransformError::Invalid);
            }
            Ok(format!("--{:02}-{:02}", m, d))
        }
        "datemonthyear" | "datemonthyearen" | "datelongyearmonth" | "dateshortyearmonth" | "datelongmonthyear" | "dateshortmonthyear" => {
            let t = tokens(s);
            if t.len() != 2 {
                return Err(TransformError::Invalid);
            }
            let (a, b) = (&t[0], &t[1]);
            let (m, y) = if let Some(m) = a.parse::<u32>().ok().filter(|_| a.len() <= 2).or_else(|| month_en(a)) {
                (m, year(b))
            } else {
                (b.parse().ok().or_else(|| month_en(b)).ok_or(TransformError::Invalid)?, year(a))
            };
            let y = y.ok_or(TransformError::Invalid)?;
            if !(1..=12).contains(&m) {
                return Err(TransformError::Invalid);
            }
            Ok(format!("{:04}-{:02}", y, m))
        }
        "dateyearmonth" | "dateyearmonthen" => {
            let t = tokens(s);
            if t.len() != 2 {
                return Err(TransformError::Invalid);
            }
            let y = year(&t[0]).ok_or(TransformError::Invalid)?;
            let m = t[1].parse().ok().or_else(|| month_en(&t[1])).ok_or(TransformError::Invalid)?;
            if !(1..=12).contains(&m) {
                return Err(TransformError::Invalid);
            }
            Ok(format!("{:04}-{:02}", y, m))
        }
        _ => Err(TransformError::UnknownFormat),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn q(l: &str) -> QName {
        QName::new(IXT4, l)
    }
    #[test]
    fn common() {
        assert_eq!(apply(&q("num-dot-decimal"), "1,234,567.89").unwrap(), "1234567.89");
        assert_eq!(apply(&q("num-comma-decimal"), "1.234,5").unwrap(), "1234.5");
        assert_eq!(apply(&q("fixed-zero"), "-").unwrap(), "0");
        assert_eq!(apply(&q("date-day-monthname-year-en"), "31 December 2024").unwrap(), "2024-12-31");
        assert_eq!(apply(&QName::new(IXT2, "datelonguk"), "1st January 2025").unwrap(), "2025-01-01");
        assert_eq!(apply(&QName::new(IXT2, "dateslasheu"), "31/12/24").unwrap(), "2024-12-31");
        assert!(apply(&q("num-dot-decimal"), "abc").is_err());
    }
}
