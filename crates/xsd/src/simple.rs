//! Simple-type validation: built-in lexical spaces plus the facets of derived types.

use crossfoot_xml::{is_name, is_ncname, Node, QName};

use crate::{Decimal, Derivation, SchemaSet, TypeKind, Value, XsdError, XS};

fn verr(ty: &QName, lex: &str) -> XsdError {
    XsdError::new("xmlSchema:valueError", format!("'{}' is not a valid value of {}", truncate(lex), ty))
}

fn truncate(s: &str) -> String {
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(60).collect::<String>())
    } else {
        s.to_string()
    }
}

pub fn collapse(s: &str) -> String {
    s.split([' ', '\t', '\n', '\r']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn replace_ws(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect()
}

/// Validate against a built-in type (already whitespace-processed where needed).
pub fn builtin_value(local: &str, raw: &str, ctx: Option<Node<'_>>) -> Option<Value> {
    let c = || collapse(raw);
    match local {
        "anySimpleType" | "anyType" | "string" => Some(Value::String(raw.to_string())),
        "normalizedString" => Some(Value::String(replace_ws(raw))),
        "token" => Some(Value::String(c())),
        "language" => {
            let v = c();
            let ok = !v.is_empty()
                && v.split('-').enumerate().all(|(i, p)| {
                    !p.is_empty() && p.len() <= 8 && if i == 0 { p.chars().all(|ch| ch.is_ascii_alphabetic()) } else { p.chars().all(|ch| ch.is_ascii_alphanumeric()) }
                });
            ok.then_some(Value::String(v))
        }
        "NMTOKEN" => {
            let v = c();
            (!v.is_empty() && v.chars().all(crossfoot_xml::is_name_char)).then_some(Value::String(v))
        }
        "NMTOKENS" => {
            let v = c();
            (!v.is_empty() && v.split(' ').all(|t| t.chars().all(crossfoot_xml::is_name_char))).then_some(Value::String(v))
        }
        "Name" => {
            let v = c();
            is_name(&v).then_some(Value::String(v))
        }
        "NCName" | "ID" | "IDREF" | "ENTITY" => {
            let v = c();
            is_ncname(&v).then_some(Value::String(v))
        }
        "IDREFS" | "ENTITIES" => {
            let v = c();
            (!v.is_empty() && v.split(' ').all(is_ncname)).then_some(Value::String(v))
        }
        "boolean" => match c().as_str() {
            "true" | "1" => Some(Value::Boolean(true)),
            "false" | "0" => Some(Value::Boolean(false)),
            _ => None,
        },
        "decimal" => Decimal::parse(&c()).map(Value::Decimal),
        "integer" | "nonPositiveInteger" | "negativeInteger" | "long" | "int" | "short" | "byte" | "nonNegativeInteger" | "unsignedLong" | "unsignedInt"
        | "unsignedShort" | "unsignedByte" | "positiveInteger" => {
            let v = c();
            if v.contains('.') {
                return None;
            }
            let d = Decimal::parse(&v)?;
            let (lo, hi): (Option<i128>, Option<i128>) = match local {
                "nonPositiveInteger" => (None, Some(0)),
                "negativeInteger" => (None, Some(-1)),
                "long" => (Some(i64::MIN as i128), Some(i64::MAX as i128)),
                "int" => (Some(i32::MIN as i128), Some(i32::MAX as i128)),
                "short" => (Some(i16::MIN as i128), Some(i16::MAX as i128)),
                "byte" => (Some(i8::MIN as i128), Some(i8::MAX as i128)),
                "nonNegativeInteger" => (Some(0), None),
                "unsignedLong" => (Some(0), Some(u64::MAX as i128)),
                "unsignedInt" => (Some(0), Some(u32::MAX as i128)),
                "unsignedShort" => (Some(0), Some(u16::MAX as i128)),
                "unsignedByte" => (Some(0), Some(u8::MAX as i128)),
                "positiveInteger" => (Some(1), None),
                _ => (None, None),
            };
            if let Some(lo) = lo {
                if d < Decimal::parse(&lo.to_string())? {
                    return None;
                }
            }
            if let Some(hi) = hi {
                if d > Decimal::parse(&hi.to_string())? {
                    return None;
                }
            }
            Some(Value::Decimal(d))
        }
        "float" | "double" => {
            let v = c();
            let f = match v.as_str() {
                "INF" => f64::INFINITY,
                "-INF" => f64::NEG_INFINITY,
                "NaN" => f64::NAN,
                _ => {
                    let ok = !v.is_empty()
                        && v.chars().all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | 'e' | 'E' | '+' | '-'))
                        && !v.contains("inf")
                        && v.chars().any(|ch| ch.is_ascii_digit());
                    if !ok {
                        return None;
                    }
                    v.parse::<f64>().ok()?
                }
            };
            Some(if local == "float" { Value::Float(f) } else { Value::Double(f) })
        }
        "date" | "dateTime" | "time" | "gYearMonth" | "gYear" | "gMonthDay" | "gDay" | "gMonth" => {
            let v = c();
            date_like(local, &v).then_some(Value::DateTime(v))
        }
        "duration" => {
            let v = c();
            duration_ok(&v).then_some(Value::Duration(v))
        }
        "hexBinary" => {
            let v = c();
            if v.len() % 2 != 0 || !v.chars().all(|ch| ch.is_ascii_hexdigit()) {
                return None;
            }
            let bytes = (0..v.len()).step_by(2).map(|i| u8::from_str_radix(&v[i..i + 2], 16).unwrap()).collect();
            Some(Value::Binary(bytes))
        }
        "base64Binary" => {
            let v: String = raw.chars().filter(|ch| !ch.is_whitespace()).collect();
            let ok = v.len() % 4 == 0 && v.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '='));
            ok.then_some(Value::Binary(Vec::new()))
        }
        "anyURI" => {
            let v = c();
            Some(Value::AnyUri(v))
        }
        "QName" | "NOTATION" => {
            let v = c();
            match ctx {
                Some(n) => n.resolve_qname(&v, true).map(Value::QName),
                None => {
                    let ok = match v.split_once(':') {
                        Some((p, l)) => is_ncname(p) && is_ncname(l),
                        None => is_ncname(&v),
                    };
                    ok.then(|| Value::QName(QName::new("", &v)))
                }
            }
        }
        _ => Some(Value::String(raw.to_string())),
    }
}

fn digits(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit())
}

fn strip_tz(s: &str) -> &str {
    if let Some(r) = s.strip_suffix('Z') {
        return r;
    }
    if s.len() > 6 {
        let (h, t) = s.split_at(s.len() - 6);
        let b = t.as_bytes();
        if (b[0] == b'+' || b[0] == b'-') && b[3] == b':' && digits(&t[1..3], 2) && digits(&t[4..6], 2) {
            return h;
        }
    }
    s
}

fn year_ok(y: &str) -> bool {
    let y = y.strip_prefix('-').unwrap_or(y);
    y.len() >= 4 && y.bytes().all(|b| b.is_ascii_digit()) && !(y.len() > 4 && y.starts_with('0')) && y != "0000"
}

fn date_like(kind: &str, v: &str) -> bool {
    let s = strip_tz(v);
    match kind {
        "dateTime" => match s.split_once('T') {
            Some((d, t)) => date_like("date", d) && time_ok(t),
            None => false,
        },
        "date" => {
            let neg = s.starts_with('-');
            let body = if neg { &s[1..] } else { s };
            let parts: Vec<&str> = body.split('-').collect();
            if parts.len() != 3 || !year_ok(parts[0]) || !digits(parts[1], 2) || !digits(parts[2], 2) {
                return false;
            }
            let y: i64 = parts[0].parse().unwrap_or(0);
            let m: u32 = parts[1].parse().unwrap_or(0);
            let d: u32 = parts[2].parse().unwrap_or(0);
            (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
        }
        "time" => time_ok(s),
        "gYearMonth" => {
            let body = s.strip_prefix('-').unwrap_or(s);
            match body.rsplit_once('-') {
                Some((y, m)) => year_ok(y) && digits(m, 2) && (1..=12).contains(&m.parse::<u32>().unwrap_or(0)),
                None => false,
            }
        }
        "gYear" => year_ok(s),
        "gMonthDay" => {
            s.len() == 7 && s.starts_with("--") && &s[4..5] == "-" && digits(&s[2..4], 2) && digits(&s[5..7], 2) && {
                let m: u32 = s[2..4].parse().unwrap();
                let d: u32 = s[5..7].parse().unwrap();
                (1..=12).contains(&m) && d >= 1 && d <= days_in_month(2000, m)
            }
        }
        "gDay" => s.len() == 5 && s.starts_with("---") && digits(&s[3..5], 2) && (1..=31).contains(&s[3..5].parse::<u32>().unwrap()),
        "gMonth" => s.len() == 4 && s.starts_with("--") && digits(&s[2..4], 2) && (1..=12).contains(&s[2..4].parse::<u32>().unwrap()),
        _ => false,
    }
}

fn time_ok(t: &str) -> bool {
    let p: Vec<&str> = t.split(':').collect();
    if p.len() != 3 || !digits(p[0], 2) || !digits(p[1], 2) {
        return false;
    }
    let (sec, frac) = match p[2].split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => (p[2], None),
    };
    if !digits(sec, 2) || frac.map(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit())).unwrap_or(false) {
        return false;
    }
    let h: u32 = p[0].parse().unwrap();
    let m: u32 = p[1].parse().unwrap();
    let s: u32 = sec.parse().unwrap();
    (h < 24 && m < 60 && s < 60) || (h == 24 && m == 0 && s == 0 && frac.map(|f| f.bytes().all(|b| b == b'0')).unwrap_or(true))
}

fn days_in_month(y: i64, m: u32) -> u32 {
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

fn duration_ok(v: &str) -> bool {
    let s = v.strip_prefix('-').unwrap_or(v);
    let Some(s) = s.strip_prefix('P') else { return false };
    if s.is_empty() || s.ends_with('T') {
        return false;
    }
    let (date, time) = match s.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let check = |part: &str, units: &[char]| -> bool {
        let mut num = String::new();
        let mut last = 0;
        let mut any = false;
        for ch in part.chars() {
            if ch.is_ascii_digit() || ch == '.' {
                num.push(ch);
            } else {
                let Some(pos) = units.iter().position(|&u| u == ch) else { return false };
                if num.is_empty() || pos < last || (num.contains('.') && ch != 'S') {
                    return false;
                }
                last = pos + 1;
                num.clear();
                any = true;
            }
        }
        num.is_empty() && (any || part.is_empty())
    };
    check(date, &['Y', 'M', 'D']) && time.map(|t| !t.is_empty() && check(t, &['H', 'M', 'S'])).unwrap_or(true)
}

/// Facets gathered from a derivation chain (nearest first).
struct Facets<'a> {
    nodes: Vec<Node<'a>>,
}

pub fn validate(set: &SchemaSet, ty: &QName, lexical: &str, ctx: Option<Node<'_>>) -> Result<Value, XsdError> {
    validate_depth(set, ty, lexical, ctx, 0)
}

fn validate_depth(set: &SchemaSet, ty: &QName, lexical: &str, ctx: Option<Node<'_>>, depth: u32) -> Result<Value, XsdError> {
    if depth > 32 {
        return Err(verr(ty, lexical));
    }
    if &*ty.ns == XS && crate::is_builtin(ty) {
        return builtin_value(&ty.local, lexical, ctx).ok_or_else(|| verr(ty, lexical));
    }
    let Some(td) = set.types.get(ty) else {
        return Err(XsdError::new("xmlSchema:typeNotFound", format!("unknown type {}", ty)));
    };
    match td.derivation {
        Derivation::List => {
            let node = set.docs[td.doc].node(td.node);
            let item = node
                .first_element_named(XS, "list")
                .and_then(|l| l.att("itemType").and_then(|v| l.resolve_qname(v, true)))
                .or_else(|| {
                    node.first_element_named(XS, "list")
                        .and_then(|l| l.first_element_named(XS, "simpleType"))
                        .map(|st| crate::schema::anon_name(&ty.ns, td.doc, st))
                })
                .unwrap_or_else(|| QName::new(XS, "string"));
            let mut items = Vec::new();
            for tok in collapse(lexical).split(' ').filter(|t| !t.is_empty()) {
                items.push(validate_depth(set, &item, tok, ctx, depth + 1)?);
            }
            return Ok(Value::List(items));
        }
        Derivation::Union => {
            let node = set.docs[td.doc].node(td.node);
            if let Some(u) = node.first_element_named(XS, "union") {
                let mut members: Vec<QName> = u
                    .att("memberTypes")
                    .map(|m| m.split_whitespace().filter_map(|t| u.resolve_qname(t, true)).collect())
                    .unwrap_or_default();
                for st in u.elements_named(XS, "simpleType") {
                    members.push(crate::schema::anon_name(&ty.ns, td.doc, st));
                }
                for m in members {
                    if let Ok(v) = validate_depth(set, &m, lexical, ctx, depth + 1) {
                        return Ok(v);
                    }
                }
            }
            return Err(verr(ty, lexical));
        }
        _ => {}
    }
    // restriction (simple type or complex type with simple content)
    let base = td.base.clone().unwrap_or_else(|| QName::new(XS, "anySimpleType"));
    if td.kind == TypeKind::Complex && td.content != crate::ContentKind::Simple {
        return Ok(Value::String(lexical.to_string()));
    }
    let value = validate_depth(set, &base, lexical, ctx, depth + 1)?;
    if td.derivation == Derivation::Restriction {
        let node = set.docs[td.doc].node(td.node);
        let restr = if td.kind == TypeKind::Simple {
            node.first_element_named(XS, "restriction")
        } else {
            node.first_element_named(XS, "simpleContent").and_then(|sc| sc.first_element_named(XS, "restriction"))
        };
        if let Some(r) = restr {
            check_facets(set, ty, &Facets { nodes: r.elements().collect() }, lexical, &value)?;
        }
    }
    Ok(value)
}

fn check_facets(set: &SchemaSet, ty: &QName, f: &Facets<'_>, lexical: &str, value: &Value) -> Result<(), XsdError> {
    let _ = set;
    let mut enums: Vec<Node<'_>> = Vec::new();
    for n in &f.nodes {
        if n.ns() != XS {
            continue;
        }
        let fv = n.att("value").unwrap_or("");
        let fail = || XsdError::new("xmlSchema:valueError", format!("'{}' violates facet {}={} of {}", truncate(lexical), n.local(), fv, ty));
        match n.local() {
            "enumeration" => enums.push(*n),
            "minInclusive" | "maxInclusive" | "minExclusive" | "maxExclusive" => {
                if let (Value::Decimal(v), Some(b)) = (value, Decimal::parse(fv)) {
                    let ok = match n.local() {
                        "minInclusive" => *v >= b,
                        "maxInclusive" => *v <= b,
                        "minExclusive" => *v > b,
                        _ => *v < b,
                    };
                    if !ok {
                        return Err(fail());
                    }
                }
            }
            "length" | "minLength" | "maxLength" => {
                let len = match value {
                    Value::List(v) => v.len(),
                    Value::Binary(b) => b.len(),
                    _ => match value {
                        Value::String(s) => s.chars().count(),
                        _ => lexical.trim().chars().count(),
                    },
                };
                let lim: usize = fv.trim().parse().unwrap_or(0);
                let ok = match n.local() {
                    "length" => len == lim,
                    "minLength" => len >= lim,
                    _ => len <= lim,
                };
                if !ok {
                    return Err(fail());
                }
            }
            "totalDigits" | "fractionDigits" => {
                if let Value::Decimal(d) = value {
                    let lim: i64 = fv.trim().parse().unwrap_or(i64::MAX);
                    let c = d.canonical();
                    let c = c.trim_start_matches('-');
                    let (ip, fp) = c.split_once('.').unwrap_or((c, ""));
                    let ok = if n.local() == "fractionDigits" {
                        fp.len() as i64 <= lim
                    } else {
                        (ip.trim_start_matches('0').len() + fp.len()) as i64 <= lim
                    };
                    if !ok {
                        return Err(fail());
                    }
                }
            }
            _ => {}
        }
    }
    if !enums.is_empty() {
        let ok = enums.iter().any(|e| {
            let ev = e.att("value").unwrap_or("");
            match value {
                Value::Decimal(d) => Decimal::parse(ev).map(|x| &x == d).unwrap_or(false),
                Value::QName(q) => e.resolve_qname(ev, true).map(|x| &x == q).unwrap_or(false),
                Value::String(s) => s == ev || collapse(s) == collapse(ev),
                _ => collapse(lexical) == collapse(ev),
            }
        });
        if !ok {
            return Err(XsdError::new("xmlSchema:valueError", format!("'{}' is not one of the enumerated values of {}", truncate(lexical), ty)));
        }
    }
    Ok(())
}
