//! The OIM report model built from a loaded instance: namespace prefixes, facts with their
//! core and taxonomy-defined dimensions, footnotes and links. Shared by the xBRL-JSON and
//! xBRL-CSV writers.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use crossfoot_core::{
    datetime::XDateTime, ns, Decimal, Decimals, DimValue, Dts, Fact, FactKind, FootnoteTarget,
    Instance, Period, QName,
};

use crate::values::{self, ValueKind};

pub const NS_OIM: &str = "https://xbrl.org/2021";
pub const NS_UTR: &str = "http://www.xbrl.org/2009/utr";
pub const ENTITY_NA: (&str, &str) = ("https://xbrl.org/entities", "NA");
pub const FACT_EXPLANATORY_FACT: &str = "http://www.xbrl.org/2009/arcrole/fact-explanatoryFact";

fn reserved_alias(uri: &str) -> Option<&'static str> {
    Some(match uri {
        NS_OIM => "xbrl",
        crossfoot_core::role::LINK => "_",
        FACT_EXPLANATORY_FACT => "explanatoryFact",
        crossfoot_core::arcrole::FACT_FOOTNOTE => "footnote",
        ns::ISO4217 => "iso4217",
        NS_UTR => "utr",
        ns::XBRLI => "xbrli",
        ns::XSD => "xs",
        _ => return None,
    })
}

/// Namespace → prefix bindings, assigned the way Arelle's saveLoadableOIM does (reserved
/// aliases, the document's own prefix when free, else `<prefix>N`).
#[derive(Clone, Debug, Default)]
pub struct Prefixes {
    by_ns: IndexMap<String, String>,
    used: HashSet<String>,
}

impl Prefixes {
    pub fn new() -> Prefixes {
        let mut p = Prefixes::default();
        p.bind(NS_OIM, "xbrl");
        p
    }
    fn bind(&mut self, ns: &str, prefix: &str) -> String {
        self.by_ns.insert(ns.to_string(), prefix.to_string());
        self.used.insert(prefix.to_string());
        prefix.to_string()
    }
    pub fn get(&self, ns: &str) -> Option<&str> {
        self.by_ns.get(ns).map(|s| s.as_str())
    }
    pub fn add(&mut self, ns: &str, preferred: Option<&str>) -> String {
        if let Some(p) = self.by_ns.get(ns) {
            return p.clone();
        }
        if let Some(r) = reserved_alias(ns) {
            if !self.used.contains(r) {
                return self.bind(ns, r);
            }
        }
        let preferred = preferred.filter(|p| !p.is_empty() && crossfoot_core::xml::is_ncname(p));
        if let Some(p) = preferred {
            if !self.used.contains(p) {
                return self.bind(ns, p);
            }
        }
        let base = preferred.unwrap_or("ns");
        let mut n = 0;
        loop {
            let cand = format!("{}{}", base, n);
            if !self.used.contains(&cand) {
                return self.bind(ns, &cand);
            }
            n += 1;
        }
    }
    pub fn sqname(&mut self, q: &QName) -> String {
        if q.ns.is_empty() {
            return q.local.to_string();
        }
        let p = self.add(&q.ns, Some(&q.prefix));
        format!("{}:{}", p, q.local)
    }
    /// Bindings sorted by prefix (the order Arelle writes them).
    pub fn sorted(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self
            .by_ns
            .iter()
            .map(|(n, p)| (p.clone(), n.clone()))
            .collect();
        v.sort();
        v
    }
}

/// One OIM fact.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OimFact {
    pub id: String,
    /// `None` for nil.
    pub value: Option<String>,
    /// Absent for non-numeric facts and infinite precision.
    pub decimals: Option<i64>,
    /// SQName.
    pub concept: String,
    pub language: Option<String>,
    /// `prefix:identifier`.
    pub entity: Option<String>,
    /// `start/end` or instant, as xs:dateTime.
    pub period: Option<String>,
    pub unit: Option<String>,
    /// Taxonomy-defined dimensions (SQName → member SQName or typed value; `None` = nil).
    pub dims: Vec<(String, Option<String>)>,
    /// `xbrl:note` facts carry their id here.
    pub note_id: Option<String>,
    /// link type alias → group alias → target ids.
    pub links: Vec<(String, String, Vec<String>)>,
}

#[derive(Clone, Debug, Default)]
pub struct OimReport {
    pub prefixes: Prefixes,
    pub taxonomy: Vec<String>,
    pub link_types: Vec<(String, String)>,
    pub link_groups: Vec<(String, String)>,
    pub facts: Vec<OimFact>,
    /// Facts that cannot be represented (tuples), by concept.
    pub skipped: Vec<String>,
}

fn xml_dt(d: &XDateTime) -> String {
    let (y, m, dd, h, mi, s) = d.parts();
    let mut out = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", y, m, dd, h, mi, s);
    if d.has_tz {
        out.push('Z');
    }
    out
}

pub fn period_value(p: &Period) -> Option<String> {
    match p {
        Period::Instant(i) => Some(xml_dt(i)),
        Period::Duration { start, end } => Some(format!("{}/{}", xml_dt(start), xml_dt(end))),
        Period::Forever => None,
    }
}

/// Decimals inferred as Arelle's `inferredDecimals` (precision converted; INF → absent).
fn inferred_decimals(f: &Fact) -> Option<i64> {
    match (f.decimals, f.precision) {
        (Some(Decimals::Inf), _) | (_, Some(Decimals::Inf)) => None,
        (Some(Decimals::N(n)), _) => Some(n as i64),
        (None, Some(Decimals::N(p))) => {
            if p == 0 {
                return None;
            }
            let v = f
                .value
                .as_deref()
                .and_then(|v| Decimal::parse(v.trim()).or_else(|| Decimal::parse_sci(v.trim())))?;
            let mag = v.magnitude()?;
            Some(p as i64 - mag - 1)
        }
        _ => None,
    }
}

fn unit_value(prefixes: &mut Prefixes, num: &[QName], den: &[QName]) -> Option<String> {
    let mut n: Vec<String> = num.iter().map(|q| prefixes.sqname(q)).collect();
    let mut d: Vec<String> = den.iter().map(|q| prefixes.sqname(q)).collect();
    n.sort();
    d.sort();
    let sn = n.join("*");
    let s = if d.is_empty() {
        sn
    } else {
        let sd = d.join("*");
        let left = if n.len() > 1 { format!("({})", sn) } else { sn };
        let right = if d.len() > 1 { format!("({})", sd) } else { sd };
        format!("{}/{}", left, right)
    };
    if s == "xbrli:pure" {
        None
    } else {
        Some(s)
    }
}

/// Preferred prefix for a namespace: the instance's own binding when known.
fn doc_prefix(inst: &Instance, f: &Fact, ns: &str) -> Option<String> {
    let frag = f.node?;
    inst.node(frag).lookup_prefix(ns).map(|s| s.to_string())
}

/// Canonical text of a fact value (`xbrl:canonicalValues`).
fn fact_value(dts: &Dts, inst: &Instance, f: &Fact, prefixes: &mut Prefixes) -> Option<String> {
    if f.is_nil {
        return None;
    }
    let raw = f.value.clone().unwrap_or_default();
    let Some(c) = dts.concept(&f.concept) else {
        return Some(raw);
    };
    if f.fraction.is_some() {
        return Some(raw);
    }
    let kind = values::value_kind(dts, c.type_name.as_ref());
    Some(match kind {
        ValueKind::Decimal => values::decimal_text(&raw).unwrap_or(raw),
        ValueKind::Integer => values::integer_text(&raw).unwrap_or(raw),
        ValueKind::Float => values::float_text(&raw),
        ValueKind::Boolean => values::boolean_text(&raw),
        ValueKind::QName => {
            let t = values::collapse(&raw);
            let q = f.node.and_then(|fr| inst.node(fr).resolve_qname(&t, true));
            match q {
                Some(q) => {
                    let pref = if q.prefix.is_empty() {
                        doc_prefix(inst, f, &q.ns)
                    } else {
                        Some(q.prefix.to_string())
                    };
                    let p = prefixes.add(&q.ns, pref.as_deref());
                    format!("{}:{}", p, q.local)
                }
                None => t,
            }
        }
        ValueKind::Enum => {
            let mut out = Vec::new();
            for tok in raw.split_whitespace() {
                match tok.rfind('#') {
                    Some(i) => {
                        let (nsu, local) = (&tok[..i], &tok[i + 1..]);
                        let pref = doc_prefix(inst, f, nsu);
                        let p = prefixes.add(nsu, pref.as_deref());
                        out.push(format!("{}:{}", p, local));
                    }
                    None => out.push(tok.to_string()),
                }
            }
            out.join(" ")
        }
        k => values::string_text(k, &raw),
    })
}

fn is_text_fact(dts: &Dts, f: &Fact) -> bool {
    dts.concept(&f.concept)
        .and_then(|c| c.type_name.as_ref())
        .map(|t| values::is_oim_text_type(dts, t))
        .unwrap_or(false)
}

fn basename(uri: &str) -> &str {
    uri.rsplit('/').next().unwrap_or(uri)
}

/// Build the OIM report of an instance.
pub fn build(dts: &Dts, inst: &Instance) -> OimReport {
    let mut prefixes = Prefixes::new();
    let mut skipped = Vec::new();

    // 1. facts: concept prefixes and QName values (computed again below, cheap)
    let mut values: Vec<Option<String>> = Vec::with_capacity(inst.facts.len());
    for f in &inst.facts {
        if f.kind == FactKind::Item {
            let pref = if f.concept.prefix.is_empty() {
                dts.concept(&f.concept).map(|c| c.qname.prefix.to_string())
            } else {
                Some(f.concept.prefix.to_string())
            };
            prefixes.add(&f.concept.ns, pref.as_deref());
            values.push(fact_value(dts, inst, f, &mut prefixes));
        } else {
            values.push(None);
        }
    }
    // 2. contexts (entity schemes, dimensions), 3. units
    let mut scheme_prefix: HashMap<String, String> = HashMap::new();
    for ctx in inst.contexts.values() {
        let scheme = ctx.entity_scheme.to_string();
        if let std::collections::hash_map::Entry::Vacant(e) = scheme_prefix.entry(scheme) {
            let pref = match e.key().as_str() {
                "http://www.sec.gov/CIK" => "cik",
                "http://standard.iso.org/iso/17442" => "lei",
                _ => "scheme",
            };
            let p = prefixes.add(e.key(), Some(pref));
            e.insert(p);
        }
        for dv in &ctx.dims {
            prefixes.sqname(dv.dimension());
            if let DimValue::Explicit { member, .. } = dv {
                prefixes.sqname(member);
            }
        }
    }
    let mut unit_text: HashMap<String, Option<String>> = HashMap::new();
    for u in inst.units.values() {
        let t = unit_value(&mut prefixes, &u.numerator, &u.denominator);
        unit_text.insert(u.id.to_string(), t);
    }

    // link aliases
    let mut link_types: IndexMap<String, String> = IndexMap::new();
    let mut link_groups: IndexMap<String, String> = IndexMap::new();
    for r in &inst.footnote_rels {
        if !link_types.contains_key(&*r.arcrole) {
            let a = reserved_alias(&r.arcrole)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("ftTyp_{}", basename(&r.arcrole)));
            link_types.insert(r.arcrole.to_string(), a);
        }
        if !link_groups.contains_key(&*r.link_role) {
            let a = reserved_alias(&r.link_role)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("ftGrp_{}", basename(&r.link_role)));
            link_groups.insert(r.link_role.to_string(), a);
        }
    }

    // ids: keep the document's, generate unique ones for the rest
    let mut used: HashSet<String> = inst
        .facts
        .iter()
        .filter_map(|f| f.id.as_ref().map(|s| s.to_string()))
        .collect();
    used.extend(
        inst.footnotes
            .iter()
            .filter_map(|f| f.id.as_ref().map(|s| s.to_string())),
    );
    let mut next = 0usize;
    let mut gen_id = |used: &mut HashSet<String>| loop {
        next += 1;
        let c = format!("f{}", next);
        if used.insert(c.clone()) {
            return c;
        }
    };
    let fact_ids: Vec<String> = inst
        .facts
        .iter()
        .map(|f| {
            f.id.as_ref()
                .map(|s| s.to_string())
                .unwrap_or_else(|| gen_id(&mut used))
        })
        .collect();
    let note_ids: Vec<String> = inst
        .footnotes
        .iter()
        .map(|f| {
            f.id.as_ref()
                .map(|s| s.to_string())
                .unwrap_or_else(|| gen_id(&mut used))
        })
        .collect();

    // links per source fact
    let mut links: HashMap<usize, Vec<(String, String, Vec<String>)>> = HashMap::new();
    let mut referenced_notes: Vec<usize> = Vec::new();
    for r in &inst.footnote_rels {
        let ta = link_types[&*r.arcrole].clone();
        let ga = link_groups[&*r.link_role].clone();
        let target = match r.to {
            FootnoteTarget::Footnote(i) => {
                if !referenced_notes.contains(&i) {
                    referenced_notes.push(i);
                }
                note_ids[i].clone()
            }
            FootnoteTarget::Fact(fid) => fact_ids[fid.0 as usize].clone(),
        };
        let v = links.entry(r.from.0 as usize).or_default();
        match v.iter_mut().find(|(t, g, _)| *t == ta && *g == ga) {
            Some(e) => e.2.push(target),
            None => v.push((ta, ga, vec![target])),
        }
    }

    let mut facts = Vec::new();
    for (i, f) in inst.facts.iter().enumerate() {
        if f.kind != FactKind::Item {
            skipped.push(f.concept.clark());
            continue;
        }
        let concept = prefixes.sqname(&f.concept);
        let numeric = dts
            .concept(&f.concept)
            .map(|c| c.is_numeric)
            .unwrap_or(f.unit.is_some());
        let language = if is_text_fact(dts, f) {
            f.lang
                .as_ref()
                .filter(|l| !l.is_empty())
                .map(|l| l.to_string())
        } else {
            None
        };
        let mut o = OimFact {
            id: fact_ids[i].clone(),
            value: values[i].clone(),
            concept,
            language,
            ..Default::default()
        };
        if numeric && !f.is_nil {
            o.decimals = inferred_decimals(f);
        }
        if let Some(ctx) = inst.context_of(f) {
            if !(&*ctx.entity_scheme == ENTITY_NA.0 && &*ctx.entity_id == ENTITY_NA.1) {
                let p = scheme_prefix
                    .get(&*ctx.entity_scheme)
                    .cloned()
                    .unwrap_or_else(|| prefixes.add(&ctx.entity_scheme, Some("scheme")));
                o.entity = Some(format!("{}:{}", p, ctx.entity_id.trim()));
            }
            o.period = period_value(&ctx.period);
            let mut dims: Vec<(QName, Option<String>)> = Vec::new();
            for dv in &ctx.dims {
                match dv {
                    DimValue::Explicit {
                        dimension, member, ..
                    } => dims.push((dimension.clone(), Some(prefixes.sqname(member)))),
                    DimValue::Typed {
                        dimension, value, ..
                    } => {
                        let tm = inst.node(*value);
                        let child = tm.elements().next();
                        let nil = child
                            .and_then(|c| c.attr(ns::XSI, "nil"))
                            .map(|v| matches!(v.trim(), "true" | "1"))
                            .unwrap_or(false);
                        let v = if nil {
                            None
                        } else {
                            Some(
                                child
                                    .map(|c| c.string_value())
                                    .unwrap_or_else(|| tm.string_value()),
                            )
                        };
                        dims.push((dimension.clone(), v));
                    }
                }
            }
            dims.sort_by(|a, b| a.0.cmp(&b.0));
            o.dims = dims
                .into_iter()
                .map(|(d, v)| (prefixes.sqname(&d), v))
                .collect();
        }
        if let Some(u) = &f.unit {
            o.unit = unit_text.get(&**u).cloned().flatten();
        }
        if let Some(l) = links.remove(&i) {
            let mut l = l;
            l.sort();
            o.links = l;
        }
        facts.push(o);
    }
    // footnotes as xbrl:note facts
    for &i in &referenced_notes {
        let n = &inst.footnotes[i];
        facts.push(OimFact {
            id: note_ids[i].clone(),
            // Arelle (viewText) trims the footnote content
            value: Some(
                n.content
                    .trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r'))
                    .to_string(),
            ),
            concept: "xbrl:note".into(),
            language: n.lang.as_ref().map(|l| l.to_ascii_lowercase()),
            note_id: Some(note_ids[i].clone()),
            ..Default::default()
        });
    }

    // absolute URIs: the report may be saved anywhere
    let mut taxonomy: Vec<String> = inst.schema_refs.iter().map(|s| s.to_string()).collect();
    taxonomy.extend(
        inst.role_refs
            .iter()
            .chain(inst.arcrole_refs.iter())
            .map(|(_, href)| {
                crossfoot_core::xml::resolve_uri(&inst.uri, href.split('#').next().unwrap_or(""))
            }),
    );
    taxonomy.sort();
    taxonomy.dedup();

    let mut lt: Vec<(String, String)> = link_types.into_iter().map(|(u, a)| (a, u)).collect();
    lt.sort();
    let mut lg: Vec<(String, String)> = link_groups.into_iter().map(|(u, a)| (a, u)).collect();
    lg.sort();
    OimReport {
        prefixes,
        taxonomy,
        link_types: lt,
        link_groups: lg,
        facts,
        skipped,
    }
}

/// `target` relative to `base` when both share scheme and host; otherwise `target`.
pub fn relative_to(base: &str, target: &str) -> String {
    let split = |u: &str| -> Option<(String, Vec<String>)> {
        let i = u.find("://")?;
        let rest = &u[i + 3..];
        let j = rest.find('/').unwrap_or(rest.len());
        let root = u[..i + 3 + j].to_string();
        let path: Vec<String> = rest[j..].split('/').map(|s| s.to_string()).collect();
        Some((root, path))
    };
    let (Some((rb, pb)), Some((rt, pt))) = (split(base), split(target)) else {
        return target.to_string();
    };
    if rb != rt {
        return target.to_string();
    }
    let dir_b = &pb[..pb.len().saturating_sub(1)];
    let mut common = 0;
    while common < dir_b.len() && common < pt.len() - 1 && dir_b[common] == pt[common] {
        common += 1;
    }
    let mut parts: Vec<String> = Vec::new();
    for _ in common..dir_b.len() {
        parts.push("..".into());
    }
    parts.extend(pt[common..].iter().cloned());
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_collide() {
        let mut p = Prefixes::new();
        assert_eq!(p.add("http://a", Some("a")), "a");
        assert_eq!(p.add("http://b", Some("a")), "a0");
        assert_eq!(p.add("http://c", None), "ns0");
        assert_eq!(p.add(ns::ISO4217, Some("x")), "iso4217");
        assert_eq!(p.add("http://a", Some("zz")), "a");
    }

    #[test]
    fn relative() {
        assert_eq!(
            relative_to("file:///a/b/x.html", "file:///a/b/s.xsd"),
            "s.xsd"
        );
        assert_eq!(
            relative_to("file:///a/b/x.html", "file:///a/c/s.xsd"),
            "../c/s.xsd"
        );
        assert_eq!(
            relative_to("file:///a/b/x.html", "https://h/s.xsd"),
            "https://h/s.xsd"
        );
    }
}
