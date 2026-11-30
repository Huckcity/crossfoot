//! Concept type facts needed by OIM (text fact types, value kinds) and canonical value text.

use crossfoot_core::{ns, Decimal, Dts, QName};

const XS: &str = ns::XSD;
const DTR_TYPES_PREFIX: &str = "http://www.xbrl.org/dtr/type/";

/// How a fact value is canonicalized in xBRL-JSON (`xbrl:canonicalValues`).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ValueKind {
    Decimal,
    Integer,
    Float,
    Boolean,
    QName,
    /// Extensible enumeration 2.0 (single value or set): `ns#local` URIs become SQNames.
    Enum,
    /// Whitespace `preserve`.
    String,
    /// Whitespace `replace`.
    NormalizedString,
    /// Whitespace `collapse` (token family, anyURI, dates, durations...).
    Collapse,
}

fn is_string_family(local: &str) -> bool {
    matches!(
        local,
        "string"
            | "normalizedString"
            | "token"
            | "language"
            | "Name"
            | "NCName"
            | "ID"
            | "IDREF"
            | "IDREFS"
            | "ENTITY"
            | "ENTITIES"
            | "NMTOKEN"
            | "NMTOKENS"
    )
}

/// Arelle's `isOimTextFactType`: the type is (derived from) an XBRL or DTR string item type
/// that carries a language.
pub fn is_oim_text_type(dts: &Dts, ty: &QName) -> bool {
    let mut cur = Some(ty.clone());
    let mut guard = 0;
    while let Some(t) = cur {
        guard += 1;
        if guard > 64 {
            return false;
        }
        if t.ns.starts_with(DTR_TYPES_PREFIX) {
            if matches!(
                &*t.local,
                "domainItemType" | "noLangTokenItemType" | "noLangStringItemType"
            ) {
                return false;
            }
            return builtin_local(dts, &t)
                .map(|b| is_string_family(&b))
                .unwrap_or(false);
        }
        if &*t.ns == ns::XBRLI {
            return builtin_local(dts, &t)
                .map(|b| is_string_family(&b) && b != "language" && b != "Name")
                .unwrap_or(false);
        }
        if &*t.ns == XS {
            return false;
        }
        cur = dts.schemas.base_of(&t);
    }
    false
}

fn builtin_local(dts: &Dts, ty: &QName) -> Option<String> {
    dts.schemas
        .builtin_ancestor(ty)
        .map(|q| q.local.to_string())
}

/// The value kind of a concept type.
pub fn value_kind(dts: &Dts, ty: Option<&QName>) -> ValueKind {
    let Some(ty) = ty else {
        return ValueKind::String;
    };
    // enumerations first: their base is anyURI / token list
    let mut cur = Some(ty.clone());
    let mut guard = 0;
    while let Some(t) = cur {
        guard += 1;
        if guard > 64 {
            break;
        }
        if (&*t.ns == ns::ENUM2
            || &*t.ns == "http://xbrl.org/PWD/2016-10-12/extensible-enumerations-2.0")
            && matches!(&*t.local, "enumerationItemType" | "enumerationSetItemType")
        {
            return ValueKind::Enum;
        }
        cur = dts.schemas.base_of(&t);
    }
    let Some(b) = builtin_local(dts, ty) else {
        return ValueKind::String;
    };
    match b.as_str() {
        "decimal" => ValueKind::Decimal,
        "integer" | "nonNegativeInteger" | "positiveInteger" | "nonPositiveInteger"
        | "negativeInteger" | "long" | "int" | "short" | "byte" | "unsignedLong"
        | "unsignedInt" | "unsignedShort" | "unsignedByte" => ValueKind::Integer,
        "float" | "double" => ValueKind::Float,
        "boolean" => ValueKind::Boolean,
        "QName" => ValueKind::QName,
        "string" | "anySimpleType" | "anyType" => ValueKind::String,
        "normalizedString" => ValueKind::NormalizedString,
        _ => ValueKind::Collapse,
    }
}

pub fn collapse(s: &str) -> String {
    s.split([' ', '\t', '\n', '\r'])
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn xml_trim(s: &str) -> &str {
    s.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r'))
}

/// Canonical `xs:decimal` as Arelle writes it: always with a decimal point (`5.0`, `-0.25`).
pub fn decimal_text(v: &str) -> Option<String> {
    let d = Decimal::parse(xml_trim(v)).or_else(|| Decimal::parse_sci(xml_trim(v)))?;
    let c = d.canonical();
    Some(if c.contains('.') {
        c
    } else if d.is_zero() && xml_trim(v).starts_with('-') {
        "-0.0".to_string()
    } else {
        format!("{}.0", c)
    })
}

/// Canonical integer text.
pub fn integer_text(v: &str) -> Option<String> {
    let d = Decimal::parse(xml_trim(v))?;
    let c = d.canonical();
    if c.contains('.') {
        return None;
    }
    Some(c)
}

/// Python's `repr(float)` (shortest round trip; exponent form outside 1e-4 ≤ |x| < 1e16).
pub fn python_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f < 0.0 { "-INF".into() } else { "INF".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let e = format!("{:e}", f); // e.g. "-1.5e-5", "1e16"
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if neg { "-" } else { "" };
    if !(-4..16).contains(&exp) {
        let m = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits.clone()
        };
        format!(
            "{}{}e{}{:02}",
            sign,
            m,
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        )
    } else if exp < 0 {
        format!("{}0.{}{}", sign, "0".repeat((-exp - 1) as usize), digits)
    } else {
        let point = exp as usize + 1;
        if digits.len() <= point {
            format!("{}{}{}.0", sign, digits, "0".repeat(point - digits.len()))
        } else {
            format!("{}{}.{}", sign, &digits[..point], &digits[point..])
        }
    }
}

pub fn float_text(v: &str) -> String {
    let t = xml_trim(v);
    match t {
        "INF" | "+INF" => return "INF".into(),
        "-INF" => return "-INF".into(),
        "NaN" => return "NaN".into(),
        _ => {}
    }
    match t.parse::<f64>() {
        Ok(f) => python_float(f),
        Err(_) => t.to_string(),
    }
}

pub fn boolean_text(v: &str) -> String {
    match xml_trim(v) {
        "1" | "true" => "true".into(),
        "0" | "false" => "false".into(),
        other => other.to_string(),
    }
}

/// Whitespace processing for string-like kinds.
pub fn string_text(kind: ValueKind, v: &str) -> String {
    match kind {
        ValueKind::String => v.to_string(),
        ValueKind::NormalizedString => v.replace(['\t', '\n', '\r'], " "),
        _ => collapse(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals() {
        assert_eq!(decimal_text("22582502").unwrap(), "22582502.0");
        assert_eq!(decimal_text(" -1.2500 ").unwrap(), "-1.25");
        assert_eq!(decimal_text("0").unwrap(), "0.0");
        assert_eq!(decimal_text("-0").unwrap(), "-0.0");
        assert_eq!(decimal_text(".5").unwrap(), "0.5");
        assert_eq!(integer_text("007").unwrap(), "7");
    }

    #[test]
    fn floats() {
        assert_eq!(python_float(1.0), "1.0");
        assert_eq!(python_float(0.1), "0.1");
        assert_eq!(python_float(1e16), "1e+16");
        assert_eq!(python_float(1.5e-5), "1.5e-05");
        assert_eq!(python_float(0.0001), "0.0001");
        assert_eq!(python_float(123456.75), "123456.75");
        assert_eq!(python_float(-2.5e20), "-2.5e+20");
        assert_eq!(float_text("1E3"), "1000.0");
    }

    #[test]
    fn strings() {
        assert_eq!(collapse("  a \n b  "), "a b");
        assert_eq!(string_text(ValueKind::NormalizedString, "a\tb"), "a b");
        assert_eq!(boolean_text(" 1 "), "true");
    }
}
