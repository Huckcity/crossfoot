//! The canonical fact dump: the format the end-to-end judge compares against Arelle's output
//! (`bench/scripts/arelle_dump.py` writes the same shape). Keep both sides in lockstep.

use serde::Serialize;
use std::collections::BTreeMap;

use crate::{Decimal, Decimals, DimValue, Dts, FactKind, Instance, Period};

#[derive(Serialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CanonFact {
    /// Concept Clark name.
    pub c: String,
    /// `scheme|identifier`
    pub e: String,
    /// `i:<instant>`, `d:<start>/<end>`, `forever`; datetimes in XBRL end-of-day semantics.
    pub p: String,
    /// Dimension Clark name → member Clark name or typed value text.
    pub d: BTreeMap<String, String>,
    /// Unit key or "".
    pub u: String,
    /// Normalized value; "" when nil.
    pub v: String,
    pub dec: String,
    pub nil: bool,
    pub lang: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct CanonDump {
    pub facts: Vec<CanonFact>,
    pub errors: Vec<String>,
}

/// Collapse whitespace; strip markup from XHTML content; hash long values.
pub fn normalize_text(v: &str) -> String {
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
            .replace("&nbsp;", "\u{a0}")
            .replace("&amp;", "&");
    } else {
        s.push_str(v);
    }
    let collapsed: String = s
        .split(|c: char| c.is_whitespace() || c == '\u{a0}')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.chars().count() > 120 {
        format!("#{:016x}:{}", fnv64(&collapsed), collapsed.chars().count())
    } else {
        collapsed
    }
}

pub fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn normalize_numeric(v: &str) -> String {
    match Decimal::parse(v.trim()) {
        Some(d) => d.canonical(),
        None => {
            // float lexical forms (INF, NaN, 1E3)
            match v.trim().parse::<f64>() {
                Ok(f) if f.is_finite() => Decimal::from_f64(f)
                    .map(|d| d.canonical())
                    .unwrap_or_else(|| v.trim().to_string()),
                _ => v.trim().to_string(),
            }
        }
    }
}

pub fn period_key(p: &Period) -> String {
    match p {
        Period::Instant(i) => format!("i:{}", i.canonical()),
        Period::Duration { start, end } => format!("d:{}/{}", start.canonical(), end.canonical()),
        Period::Forever => "forever".into(),
    }
}

/// Build the canonical dump of every item fact of an instance.
pub fn dump(dts: &Dts, inst: &Instance) -> Vec<CanonFact> {
    let mut out = Vec::new();
    for f in &inst.facts {
        if f.kind != FactKind::Item {
            continue;
        }
        let numeric = dts
            .concept(&f.concept)
            .map(|c| c.is_numeric)
            .unwrap_or(f.unit.is_some());
        let (e, p, d) = match inst.context_of(f) {
            Some(ctx) => {
                let mut d = BTreeMap::new();
                for dv in &ctx.dims {
                    match dv {
                        DimValue::Explicit {
                            dimension, member, ..
                        } => {
                            d.insert(dimension.clark(), member.clark());
                        }
                        DimValue::Typed {
                            dimension,
                            canonical,
                            ..
                        } => {
                            d.insert(dimension.clark(), normalize_text(canonical));
                        }
                    }
                }
                (
                    format!("{}|{}", ctx.entity_scheme, ctx.entity_id.trim()),
                    period_key(&ctx.period),
                    d,
                )
            }
            None => (String::new(), String::new(), BTreeMap::new()),
        };
        let u = inst.unit_of(f).map(|u| u.key()).unwrap_or_default();
        let v = match (&f.value, f.is_nil) {
            (_, true) | (None, _) => String::new(),
            (Some(v), false) => {
                if let Some((n, dd)) = &f.fraction {
                    format!("{}/{}", normalize_numeric(n), normalize_numeric(dd))
                } else if numeric {
                    normalize_numeric(v)
                } else {
                    normalize_text(v)
                }
            }
        };
        let dec = match (f.decimals, f.precision) {
            (Some(Decimals::Inf), _) => "INF".into(),
            (Some(Decimals::N(n)), _) => n.to_string(),
            (None, Some(Decimals::Inf)) => "pINF".into(),
            (None, Some(Decimals::N(n))) => format!("p{}", n),
            _ => String::new(),
        };
        let lang = if numeric {
            String::new()
        } else {
            f.lang.as_deref().unwrap_or("").to_ascii_lowercase()
        };
        out.push(CanonFact {
            c: f.concept.clark(),
            e,
            p,
            d,
            u,
            v,
            dec,
            nil: f.is_nil,
            lang,
        });
    }
    out.sort();
    out
}
