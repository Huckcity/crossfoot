//! Aspects, aspect values and the instance fact index used to match facts to cells.

use std::collections::BTreeMap;

use crossfoot_core::datetime::XDateTime;
use crossfoot_core::{DimValue, Dts, FactId, Instance, Node, Period, QName};

use crate::layout::{AspectName, ConstraintValue};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Aspect {
    Concept,
    Entity,
    Period,
    Unit,
    Segment,
    Scenario,
    Dim(QName),
}

impl Aspect {
    pub fn name(&self) -> AspectName {
        match self {
            Aspect::Concept => AspectName::Concept,
            Aspect::Entity => AspectName::EntityIdentifier,
            Aspect::Period => AspectName::Period,
            Aspect::Unit => AspectName::Unit,
            Aspect::Segment => AspectName::Segment,
            Aspect::Scenario => AspectName::Scenario,
            Aspect::Dim(q) => AspectName::Dimension(q.clone()),
        }
    }
    pub fn sort_key(&self) -> String {
        match self {
            Aspect::Concept => "concept".into(),
            Aspect::Entity => "entity-identifier".into(),
            Aspect::Period => "period".into(),
            Aspect::Unit => "unit".into(),
            Aspect::Segment => "segment".into(),
            Aspect::Scenario => "scenario".into(),
            Aspect::Dim(q) => q.clark(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AVal {
    QName(QName),
    Period(Period),
    Entity(String, String),
    /// Sorted numerator and denominator measures.
    Unit(Vec<QName>, Vec<QName>),
    /// Typed dimension member: canonical key and the member element XML.
    Typed(String, String),
    /// No value: an omitted dimension, a defaulted dimension or the unreported typed value.
    Absent,
    /// Segment / scenario (non-dimensional) content as canonical key and XML.
    Occ(String, String),
}

fn date_text(d: &XDateTime) -> String {
    d.canonical()
}

impl AVal {
    pub fn constraint_value(&self) -> ConstraintValue {
        match self {
            AVal::QName(q) => ConstraintValue::QName(q.clone()),
            AVal::Period(Period::Instant(i)) => ConstraintValue::Instant(date_text(i)),
            AVal::Period(Period::Duration { start, end }) => {
                ConstraintValue::Duration(date_text(start), date_text(end))
            }
            AVal::Period(Period::Forever) => ConstraintValue::Forever,
            AVal::Entity(s, v) => ConstraintValue::Identifier {
                scheme: s.clone(),
                value: v.clone(),
            },
            AVal::Unit(n, d) => ConstraintValue::Unit {
                numerator: n.clone(),
                denominator: d.clone(),
            },
            AVal::Typed(_, x) => ConstraintValue::Xml(x.clone()),
            AVal::Absent => ConstraintValue::Empty,
            AVal::Occ(_, x) => ConstraintValue::Xml(x.clone()),
        }
    }
}

/// Canonical key of an XML element (typed members, OCC content).
pub fn elem_key(n: Node<'_>) -> String {
    let mut s = n.name().clark();
    s.push('|');
    let kids: Vec<Node<'_>> = n.elements().collect();
    if kids.is_empty() {
        s.push_str(n.string_value().trim());
    } else {
        for k in kids {
            s.push('[');
            s.push_str(&elem_key(k));
            s.push(']');
        }
    }
    s
}

#[derive(Clone, Debug)]
pub struct FactInfo {
    pub id: FactId,
    pub concept: QName,
    pub period: Option<Period>,
    pub entity: Option<(String, String)>,
    pub unit: Option<(Vec<QName>, Vec<QName>)>,
    /// Dimension → explicit member (QName) or typed value.
    pub dims: BTreeMap<QName, AVal>,
    pub segment: String,
    pub scenario: String,
    /// `document#fragment`
    pub href: String,
    pub doc_order: usize,
}

impl FactInfo {
    pub fn value(&self, a: &Aspect, defaults: &BTreeMap<QName, QName>) -> AVal {
        match a {
            Aspect::Concept => AVal::QName(self.concept.clone()),
            Aspect::Period => self
                .period
                .clone()
                .map(AVal::Period)
                .unwrap_or(AVal::Absent),
            Aspect::Entity => self
                .entity
                .clone()
                .map(|(s, v)| AVal::Entity(s, v))
                .unwrap_or(AVal::Absent),
            Aspect::Unit => self
                .unit
                .clone()
                .map(|(n, d)| AVal::Unit(n, d))
                .unwrap_or(AVal::Absent),
            Aspect::Segment => AVal::Occ(self.segment.clone(), String::new()),
            Aspect::Scenario => AVal::Occ(self.scenario.clone(), String::new()),
            Aspect::Dim(d) => match self.dims.get(d) {
                Some(v) => v.clone(),
                None => match defaults.get(d) {
                    Some(m) => AVal::QName(m.clone()),
                    None => AVal::Absent,
                },
            },
        }
    }
}

fn element_pointer(n: Node<'_>) -> String {
    let mut parts: Vec<usize> = Vec::new();
    let mut cur = Some(n);
    while let Some(c) = cur {
        if !c.is_element() {
            break;
        }
        parts.push(c.element_index() + 1);
        cur = c.parent_element();
    }
    parts.push(1);
    parts.pop();
    parts.reverse();
    format!(
        "element(/{})",
        parts
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join("/")
    )
}

fn non_xdt(n: Option<Node<'_>>) -> String {
    let Some(n) = n else { return String::new() };
    let mut v: Vec<String> = n
        .elements()
        .filter(|e| &*e.name().ns != crossfoot_core::ns::XBRLDI)
        .map(elem_key)
        .collect();
    v.sort();
    v.join(",")
}

pub fn index_facts(dts: &Dts, inst: &Instance) -> Vec<FactInfo> {
    let _ = dts;
    let mut out = Vec::new();
    for (fid, f) in inst.items() {
        let ctx = inst.context_of(f);
        let mut dims = BTreeMap::new();
        if let Some(c) = ctx {
            for d in &c.dims {
                match d {
                    DimValue::Explicit {
                        dimension, member, ..
                    } => {
                        dims.insert(dimension.clone(), AVal::QName(member.clone()));
                    }
                    DimValue::Typed {
                        dimension, value, ..
                    } => {
                        let n = inst.node(*value);
                        let (key, xml) = match n.elements().next() {
                            Some(c) => (elem_key(c), c.to_xml()),
                            None => (String::new(), String::new()),
                        };
                        dims.insert(dimension.clone(), AVal::Typed(key, xml));
                    }
                }
            }
        }
        let unit = inst.unit_of(f).map(|u| {
            let mut n = u.numerator.clone();
            let mut d = u.denominator.clone();
            n.sort();
            d.sort();
            (n, d)
        });
        let doc_uri = f
            .node
            .map(|fr| inst.docs[fr.doc as usize].uri.to_string())
            .unwrap_or_else(|| inst.uri.to_string());
        let frag = match (&f.id, f.node) {
            (Some(id), _) => id.to_string(),
            (None, Some(fr)) => element_pointer(inst.node(fr)),
            _ => String::new(),
        };
        out.push(FactInfo {
            id: fid,
            concept: f.concept.clone(),
            period: ctx.map(|c| c.period.clone()),
            entity: ctx.map(|c| (c.entity_scheme.to_string(), c.entity_id.to_string())),
            unit,
            dims,
            segment: non_xdt(ctx.and_then(|c| c.segment).map(|s| inst.node(s))),
            scenario: non_xdt(ctx.and_then(|c| c.scenario).map(|s| inst.node(s))),
            href: format!("{}#{}", doc_uri, frag),
            doc_order: fid.0 as usize,
        });
    }
    out
}

/// Dimension defaults of the DTS.
pub fn dimension_defaults(dts: &Dts) -> BTreeMap<QName, QName> {
    let mut m = BTreeMap::new();
    for (_, r) in dts.relationships(crossfoot_core::arcrole::DIMENSION_DEFAULT, None) {
        if let (crossfoot_core::Endpoint::Concept(d), crossfoot_core::Endpoint::Concept(mem)) =
            (&r.from, &r.to)
        {
            m.insert(d.clone(), mem.clone());
        }
    }
    m
}

/// Does a fact value match a constraint value?
pub fn matches(a: &Aspect, want: &AVal, got: &AVal, defaults: &BTreeMap<QName, QName>) -> bool {
    match (want, got) {
        (AVal::Absent, AVal::Absent) => true,
        (AVal::Absent, AVal::QName(m)) => {
            if let Aspect::Dim(d) = a {
                defaults.get(d) == Some(m)
            } else {
                false
            }
        }
        (AVal::QName(w), AVal::Absent) => {
            if let Aspect::Dim(d) = a {
                defaults.get(d) == Some(w)
            } else {
                false
            }
        }
        (AVal::Period(w), AVal::Period(g)) => period_eq(w, g),
        (AVal::Typed(w, _), AVal::Typed(g, _)) => w == g,
        (AVal::Occ(w, _), AVal::Occ(g, _)) => w == g,
        (w, g) => w == g,
    }
}

pub fn period_eq(a: &Period, b: &Period) -> bool {
    match (a, b) {
        (Period::Instant(x), Period::Instant(y)) => x.secs == y.secs && x.nanos == y.nanos,
        (Period::Duration { start: s1, end: e1 }, Period::Duration { start: s2, end: e2 }) => {
            s1.secs == s2.secs && e1.secs == e2.secs && s1.nanos == s2.nanos && e1.nanos == e2.nanos
        }
        (Period::Forever, Period::Forever) => true,
        _ => false,
    }
}
