//! Formula output: aspect rules (Formula 1.0 §2.1), output facts, consistency assertions and
//! serialization of the output instance.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crossfoot_core::datetime::XDateTime;
use crossfoot_core::xml::Node;
use crossfoot_core::{NodeId, Period, QName, ResourceId};
use crossfoot_xpath::xdm::atomic::{Atomic, AT};
use crossfoot_xpath::xdm::item::{Item, Seq};
use crossfoot_xpath::xml::tree::{NodeKind as XK, NodeRef};
use crossfoot_xpath::xpath::eval::atomize;
use crossfoot_xpath::XResult;

use crate::aspects::{Aspect, DV};
use crate::eval::{EvalState, Proc, VKind};
use crate::model::*;
use crate::xp;

#[derive(Clone, Debug, PartialEq)]
pub enum OutDim {
    Explicit(QName),
    /// typed member value: (XML of the value element, canonical text)
    Typed(String, String),
}

#[derive(Clone, Debug)]
pub enum OutPeriod {
    Instant(String),
    Duration(String, String),
    Forever,
}

#[derive(Clone, Debug)]
pub struct OutFact {
    pub concept: QName,
    pub scheme: String,
    pub ident: String,
    pub period: OutPeriod,
    pub dims: BTreeMap<QName, (OutDim, bool)>,
    pub seg: Vec<String>,
    pub scen: Vec<String>,
    pub unit: Option<(Vec<QName>, Vec<QName>)>,
    pub value: Option<String>,
    /// value as an exact number when numeric
    pub num: Option<f64>,
    pub decimals: Option<String>,
    pub precision: Option<String>,
    pub qname_value: Option<QName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RK {
    Concept,
    Scheme,
    Value,
    PeriodType,
    Start,
    End,
    Instant,
    Augment,
    MultiplyBy,
    DivideBy,
    OmitDims,
    Dims,
    Dim(QName),
    Seg,
    Scen,
    Decimals,
    Precision,
}

#[derive(Clone, Debug)]
pub(crate) enum RV {
    Q(QName),
    S(String),
    Node(NodeId),
    Sav,
    OccEmpty,
}

#[derive(Default)]
pub(crate) struct Rules {
    pub vals: HashMap<RK, Vec<RV>>,
    pub progs: HashMap<RK, Vec<(String, NodeId)>>,
    pub typed_xpath: BTreeSet<QName>,
    pub conflicts: Vec<String>,
}

const F: &str = NS_FORMULA;

pub(crate) fn compile_rules(node: Node<'_>) -> Rules {
    let mut r = Rules::default();
    for c in node.elements() {
        compile_rule(&mut r, c);
    }
    r
}

fn add_prog(r: &mut Rules, k: RK, e: &str, n: Node<'_>) {
    r.progs.entry(k).or_default().push((e.to_string(), n.id));
}

fn compile_rule(r: &mut Rules, el: Node<'_>) {
    if &*el.name().ns != F {
        for c in el.elements() {
            compile_rule(r, c);
        }
        return;
    }
    let name = el.local();
    let parent = el.parent_element();
    let gparent = parent.and_then(|p| p.parent_element());
    match name {
        "qname" => {
            if let Some(v) = xp::resolve_qname(el, &el.string_value()) {
                if parent.map(|p| p.local() == "concept").unwrap_or(false) {
                    if r.vals.contains_key(&RK::Concept) {
                        r.conflicts.push("concept".into());
                    }
                    r.vals.insert(RK::Concept, vec![RV::Q(v)]);
                } else if let Some(gp) = gparent {
                    if let Some(d) = gp.att("dimension").and_then(|d| xp::resolve_qname(gp, d)) {
                        if r.vals.contains_key(&RK::Dim(d.clone())) {
                            r.conflicts.push(format!("dimension {}", d.clark()));
                        }
                        r.vals.insert(RK::Dim(d), vec![RV::Q(v)]);
                    }
                }
            }
        }
        "qnameExpression" => {
            if parent.map(|p| p.local() == "concept").unwrap_or(false) {
                add_prog(r, RK::Concept, &el.string_value(), el);
            } else if let Some(gp) = gparent {
                if let Some(d) = gp.att("dimension").and_then(|d| xp::resolve_qname(gp, d)) {
                    add_prog(r, RK::Dim(d), &el.string_value(), el);
                }
            }
        }
        "omit" => {
            if let Some(p) = parent {
                if let Some(d) = p.att("dimension").and_then(|d| xp::resolve_qname(p, d)) {
                    r.vals.entry(RK::OmitDims).or_default().push(RV::Q(d));
                }
            }
        }
        "value" => {
            if let Some(p) = parent {
                if let Some(d) = p.att("dimension").and_then(|d| xp::resolve_qname(p, d)) {
                    if let Some(v) = el.elements().next() {
                        r.vals.insert(RK::Dim(d), vec![RV::Node(v.id)]);
                    }
                }
            }
        }
        "xpath" => {
            if let Some(p) = parent {
                if let Some(d) = p.att("dimension").and_then(|d| xp::resolve_qname(p, d)) {
                    r.typed_xpath.insert(d.clone());
                    add_prog(r, RK::Dim(d), &el.string_value(), el);
                }
            }
        }
        "entityIdentifier" => {
            if let Some(s) = el.att("scheme") {
                add_prog(r, RK::Scheme, s, el);
            }
            if let Some(v) = el.att("value") {
                add_prog(r, RK::Value, v, el);
            }
        }
        "instant" => {
            r.vals.insert(RK::PeriodType, vec![RV::S("instant".into())]);
            if let Some(v) = el.att("value") {
                add_prog(r, RK::Instant, v, el);
            }
        }
        "duration" => {
            r.vals
                .insert(RK::PeriodType, vec![RV::S("duration".into())]);
            if let Some(v) = el.att("start") {
                add_prog(r, RK::Start, v, el);
            }
            if let Some(v) = el.att("end") {
                add_prog(r, RK::End, v, el);
            }
        }
        "forever" => {
            if r.vals.contains_key(&RK::PeriodType) {
                r.conflicts.push("period".into());
            }
            r.vals.insert(RK::PeriodType, vec![RV::S("forever".into())]);
        }
        "unit" => {
            if let Some(a) = el.att("augment") {
                if r.vals.contains_key(&RK::Augment) {
                    r.conflicts.push("augment".into());
                }
                r.vals
                    .insert(RK::Augment, vec![RV::S(a.trim().to_string())]);
            }
        }
        "multiplyBy" | "divideBy" => {
            let k = if name == "multiplyBy" {
                RK::MultiplyBy
            } else {
                RK::DivideBy
            };
            if let Some(m) = el.att("measure") {
                add_prog(r, k, m, el);
            }
        }
        "occEmpty" | "occFragments" | "occXpath" => {
            let k = if el
                .att("occ")
                .map(|o| o.trim() == "segment")
                .unwrap_or(false)
            {
                RK::Seg
            } else {
                RK::Scen
            };
            match name {
                "occFragments" => {
                    for c in el.elements() {
                        r.vals.entry(k.clone()).or_default().push(RV::Node(c.id));
                    }
                }
                "occXpath" => add_prog(r, k, el.att("select").unwrap_or("()"), el),
                _ => r.vals.entry(k).or_default().insert(0, RV::OccEmpty),
            }
        }
        "explicitDimension" | "typedDimension" => {
            if let Some(d) = el.att("dimension").and_then(|d| xp::resolve_qname(el, d)) {
                r.vals.entry(RK::Dims).or_default().push(RV::Q(d.clone()));
                let has = el.elements().any(|c| {
                    &*c.name().ns == F && matches!(c.local(), "omit" | "member" | "value" | "xpath")
                });
                if !has {
                    if r.vals.contains_key(&RK::Dim(d.clone())) {
                        r.conflicts.push(format!("dimension {}", d.clark()));
                    }
                    r.vals.insert(RK::Dim(d), vec![RV::Sav]);
                }
            }
        }
        "precision" => add_prog(r, RK::Precision, &el.string_value(), el),
        "decimals" => add_prog(r, RK::Decimals, &el.string_value(), el),
        _ => {}
    }
    for c in el.elements() {
        compile_rule(r, c);
    }
}

/// Nearest `@source` for an aspect: from its rule element up to the formula element.
pub(crate) fn rule_source(formula: Node<'_>, rk: &RK) -> Option<QName> {
    let elements: Vec<Node<'_>> = formula
        .descendants()
        .filter(|d| d.is_element() && &*d.name().ns == F)
        .filter(|d| match rk {
            RK::Concept => d.local() == "concept",
            RK::Scheme | RK::Value => d.local() == "entityIdentifier",
            RK::PeriodType | RK::Start | RK::End | RK::Instant => d.local() == "period",
            RK::Augment => d.local() == "unit",
            RK::MultiplyBy => d.local() == "multiplyBy" && d.att("source").is_some(),
            RK::DivideBy => d.local() == "divideBy" && d.att("source").is_some(),
            RK::Seg => {
                matches!(d.local(), "occFragments" | "occXpath")
                    && d.att("occ").map(|o| o.trim() == "segment").unwrap_or(false)
            }
            RK::Scen => {
                matches!(d.local(), "occFragments" | "occXpath")
                    && d.att("occ")
                        .map(|o| o.trim() == "scenario")
                        .unwrap_or(false)
            }
            RK::Dim(q) => {
                matches!(d.local(), "explicitDimension" | "typedDimension")
                    && d.att("dimension")
                        .and_then(|x| xp::resolve_qname(*d, x))
                        .as_ref()
                        == Some(q)
            }
            _ => false,
        })
        .collect();
    let start = match elements.first() {
        Some(e) => *e,
        None => {
            if matches!(rk, RK::MultiplyBy | RK::DivideBy) {
                return None;
            }
            formula
        }
    };
    let mut cur = Some(start);
    while let Some(n) = cur {
        if let Some(s) = n.att("source") {
            return xp::resolve_qname_nodefault(n, s);
        }
        if n == formula {
            break;
        }
        cur = n.parent_element();
    }
    None
}

fn is_uncovered_qname(q: &QName) -> bool {
    q.is(NS_FORMULA, "uncovered")
}

pub fn fmt_period_dt(d: &XDateTime, end: bool) -> String {
    if d.date_only {
        d.as_date_string(end)
    } else {
        d.canonical()
    }
}

enum Src {
    Fact(usize),
    None,
    Err(String),
}

impl<'a> Proc<'a> {
    fn sav(
        &self,
        st: &EvalState,
        source: &Option<QName>,
        aspect: &Aspect,
        missing: Option<&str>,
    ) -> Src {
        let unc = source.as_ref().map(is_uncovered_qname).unwrap_or(false);
        let mut out = match (missing, unc) {
            (None, _) => Src::None,
            (Some(_), true) => {
                if matches!(aspect, Aspect::Dim(_)) {
                    Src::None
                } else {
                    Src::Err("xbrlfe:undefinedSAV".into())
                }
            }
            (Some(m), false) => Src::Err(m.to_string()),
        };
        for vb in &st.bindings {
            if vb.kind != VKind::Fact || vb.fallback {
                continue;
            }
            if unc && vb.uncovered(aspect) {
                if let Some(f) = vb.fact {
                    out = Src::Fact(f);
                }
                break;
            } else if !unc && source.as_ref() == Some(&vb.name) {
                if !vb.bind_seq || vb.uncovered(aspect) {
                    if let Some(f) = vb.fact {
                        out = Src::Fact(f);
                    }
                } else {
                    out = Src::Err("xbrlfe:sequenceSAVConflicts".into());
                }
                break;
            }
        }
        out
    }

    fn rule_prog_atomic(
        &self,
        st: &EvalState,
        formula: Node<'_>,
        rules: &Rules,
        k: &RK,
    ) -> XResult<Option<Atomic>> {
        if let Some(ps) = rules.progs.get(k) {
            if let Some((e, nid)) = ps.first() {
                let n = formula.doc.node(*nid);
                return self.eval_atomic(Some(st), n, e, Some(self.root_item()));
            }
        }
        Ok(None)
    }

    pub fn produce_output(&self, st: &EvalState) -> XResult<Option<OutFact>> {
        let vs = &self.model.var_sets[st.vsi];
        let fnode = self.res_node(vs.res);
        let rules = compile_rules(fnode);
        let dimensional = vs.dimensional;
        let mut errors: Vec<String> = Vec::new();
        // concept
        let concept: Option<QName> = match rules.vals.get(&RK::Concept).and_then(|v| v.first()) {
            Some(RV::Q(q)) => Some(q.clone()),
            _ => match self.rule_prog_atomic(st, fnode, &rules, &RK::Concept)? {
                Some(Atomic::QName(q)) => Some(xp::cq(&q)),
                Some(_) => {
                    return Err(crate::eval::err(
                        "err:XPTY0004",
                        "concept rule must be an xs:QName",
                    ));
                }
                None => match self.sav(
                    st,
                    &rule_source(fnode, &RK::Concept),
                    &Aspect::Concept,
                    Some("xbrlfe:missingConceptRule"),
                ) {
                    Src::Fact(f) => Some(self.facts[f].concept.clone()),
                    Src::Err(e) => {
                        errors.push(e);
                        None
                    }
                    Src::None => None,
                },
            },
        };
        let cdef = concept.as_ref().and_then(|c| self.dts.concept(c));
        if let Some(c) = &concept {
            match cdef {
                Some(cd) if cd.kind == crossfoot_core::ConceptKind::Item => {}
                _ => errors.push(format!("xbrlfe:missingConceptRule:{}", c.clark())),
            }
        }
        // entity identifier
        let mut scheme = String::new();
        let mut ident = String::new();
        {
            let src = rule_source(fnode, &RK::Scheme);
            let from_src = |p: &Proc<'_>| {
                p.sav(
                    st,
                    &src,
                    &Aspect::Entity,
                    Some("xbrlfe:missingEntityIdentifierRule"),
                )
            };
            match self.rule_prog_atomic(st, fnode, &rules, &RK::Scheme)? {
                Some(a) => scheme = a.to_string_owned(),
                None => match from_src(self) {
                    Src::Fact(f) => {
                        scheme = self
                            .ctx_of(f)
                            .map(|c| c.entity_scheme.to_string())
                            .unwrap_or_default()
                    }
                    Src::Err(e) => errors.push(e),
                    Src::None => {}
                },
            }
            match self.rule_prog_atomic(st, fnode, &rules, &RK::Value)? {
                Some(a) => ident = a.to_string_owned(),
                None => match from_src(self) {
                    Src::Fact(f) => {
                        ident = self
                            .ctx_of(f)
                            .map(|c| c.entity_id.trim().to_string())
                            .unwrap_or_default()
                    }
                    Src::Err(e) => errors.push(e),
                    Src::None => {}
                },
            }
        }
        // period
        let mut period = OutPeriod::Forever;
        {
            let src = rule_source(fnode, &RK::PeriodType);
            let sav = self.sav(st, &src, &Aspect::Period, Some("xbrlfe:missingPeriodRule"));
            let src_period: Option<&Period> = match &sav {
                Src::Fact(f) => self.ctx_of(*f).map(|c| &c.period),
                _ => None,
            };
            let ptype: Option<String> =
                match rules.vals.get(&RK::PeriodType).and_then(|v| v.first()) {
                    Some(RV::S(s)) => Some(s.clone()),
                    _ => match &sav {
                        Src::Fact(_) => src_period.map(|p| match p {
                            Period::Instant(_) => "instant".to_string(),
                            Period::Duration { .. } => "duration".to_string(),
                            Period::Forever => "forever".to_string(),
                        }),
                        Src::Err(e) => {
                            errors.push(e.clone());
                            None
                        }
                        Src::None => None,
                    },
                };
            let dt_rule = |k: &RK, start: bool| -> XResult<Option<String>> {
                match self.rule_prog_atomic(st, fnode, &rules, k)? {
                    Some(a) => {
                        let s = a.to_string_owned();
                        let _ = start;
                        Ok(Some(s))
                    }
                    None => Ok(None),
                }
            };
            match ptype.as_deref() {
                Some("instant") => {
                    let v = match dt_rule(&RK::Instant, false)? {
                        Some(s) => Some(s),
                        None => match (&sav, src_period) {
                            (Src::Fact(_), Some(Period::Instant(i))) => {
                                Some(fmt_period_dt(i, true))
                            }
                            (Src::Fact(_), Some(Period::Duration { end, .. })) => {
                                Some(fmt_period_dt(end, true))
                            }
                            (Src::Err(e), _) => {
                                errors.push(e.clone());
                                None
                            }
                            _ => {
                                errors.push("xbrlfe:missingPeriodRule".into());
                                None
                            }
                        },
                    };
                    period = OutPeriod::Instant(v.unwrap_or_default());
                }
                Some("duration") => {
                    let s = match dt_rule(&RK::Start, true)? {
                        Some(s) => Some(s),
                        None => match (&sav, src_period) {
                            (Src::Fact(_), Some(Period::Duration { start, .. })) => {
                                Some(fmt_period_dt(start, false))
                            }
                            (Src::Fact(_), Some(Period::Instant(i))) => {
                                Some(fmt_period_dt(i, true))
                            }
                            (Src::Err(e), _) => {
                                errors.push(e.clone());
                                None
                            }
                            _ => {
                                errors.push("xbrlfe:missingPeriodRule".into());
                                None
                            }
                        },
                    };
                    let e = match dt_rule(&RK::End, false)? {
                        Some(s) => Some(s),
                        None => match (&sav, src_period) {
                            (Src::Fact(_), Some(Period::Duration { end, .. })) => {
                                Some(fmt_period_dt(end, true))
                            }
                            (Src::Fact(_), Some(Period::Instant(i))) => {
                                Some(fmt_period_dt(i, true))
                            }
                            (Src::Err(e), _) => {
                                errors.push(e.clone());
                                None
                            }
                            _ => {
                                errors.push("xbrlfe:missingPeriodRule".into());
                                None
                            }
                        },
                    };
                    period = OutPeriod::Duration(s.unwrap_or_default(), e.unwrap_or_default());
                }
                Some(_) => period = OutPeriod::Forever,
                None => {}
            }
        }
        // unit
        let numeric = cdef.map(|c| c.is_numeric).unwrap_or(false);
        let mut unit = None;
        if numeric {
            let usrc = rule_source(fnode, &RK::Augment);
            let unit_source: (Vec<QName>, Vec<QName>) =
                match self.sav(st, &usrc, &Aspect::Unit, None) {
                    Src::Fact(f) => self
                        .unit_of(f)
                        .map(|u| (u.numerator.clone(), u.denominator.clone()))
                        .unwrap_or_default(),
                    _ => (vec![], vec![]),
                };
            let augment = match rules.vals.get(&RK::Augment).and_then(|v| v.first()) {
                Some(RV::S(s)) => s != "false",
                _ => true,
            };
            let unit_source = if augment {
                unit_source
            } else {
                (vec![], vec![])
            };
            let mut md: Vec<(Vec<QName>, Vec<QName>)> = Vec::new();
            for k in [RK::MultiplyBy, RK::DivideBy] {
                let src = rule_source(fnode, &k);
                if src.is_some() {
                    match self.sav(st, &src, &Aspect::Unit, Some("xbrlfe:missingUnitRule")) {
                        Src::Fact(f) => md.push(
                            self.unit_of(f)
                                .map(|u| (u.numerator.clone(), u.denominator.clone()))
                                .unwrap_or_default(),
                        ),
                        Src::Err(e) => {
                            errors.push(e);
                            md.push((vec![], vec![]));
                        }
                        Src::None => md.push((vec![], vec![])),
                    }
                } else {
                    let mut ms = Vec::new();
                    if let Some(ps) = rules.progs.get(&k) {
                        for (e, nid) in ps {
                            let n = fnode.doc.node(*nid);
                            match self.eval_atomic(Some(st), n, e, Some(self.root_item()))? {
                                Some(Atomic::QName(q)) => ms.push(xp::cq(&q)),
                                Some(_) => {
                                    return Err(crate::eval::err(
                                        "err:XPTY0004",
                                        "measure must be an xs:QName",
                                    ))
                                }
                                None => {}
                            }
                        }
                    }
                    md.push((ms, vec![]));
                }
            }
            let mut mul: Vec<QName> = unit_source
                .0
                .iter()
                .chain(md[0].0.iter())
                .chain(md[1].1.iter())
                .cloned()
                .collect();
            let mut div: Vec<QName> = unit_source
                .1
                .iter()
                .chain(md[0].1.iter())
                .chain(md[1].0.iter())
                .cloned()
                .collect();
            loop {
                let common = mul.iter().find(|m| div.contains(m)).cloned();
                match common {
                    Some(c) => {
                        mul.retain(|m| *m != c);
                        div.retain(|m| *m != c);
                    }
                    None => break,
                }
            }
            if mul.is_empty() {
                let has_rules = rules.progs.contains_key(&RK::MultiplyBy)
                    || rules.progs.contains_key(&RK::DivideBy)
                    || rule_source(fnode, &RK::MultiplyBy).is_some()
                    || rule_source(fnode, &RK::DivideBy).is_some();
                if !has_rules {
                    errors.push("xbrlfe:missingUnitRule".into());
                }
                mul.push(QName::with_prefix(
                    crossfoot_core::ns::XBRLI,
                    "pure",
                    "xbrli",
                ));
            }
            unit = Some((mul, div));
        }
        // dimensions and OCCs
        let mut dims: BTreeMap<QName, (OutDim, bool)> = BTreeMap::new();
        let mut seg: Vec<String> = Vec::new();
        let mut scen: Vec<String> = Vec::new();
        if dimensional {
            let fsrc = rule_source(fnode, &RK::Dims);
            let mut dset: BTreeSet<QName> = BTreeSet::new();
            if fsrc.as_ref().map(is_uncovered_qname).unwrap_or(false) {
                for vb in &st.bindings {
                    if vb.kind == VKind::Fact && !vb.fallback {
                        if let Some(f) = vb.fact {
                            if !self.facts[f].tuple {
                                dset.extend(self.dim_aspects(f));
                            }
                        }
                    }
                }
            } else if let Src::Fact(f) = self.sav(st, &fsrc, &Aspect::Dims, None) {
                if !self.facts[f].tuple {
                    dset.extend(self.dim_aspects(f));
                }
            }
            if let Some(v) = rules.vals.get(&RK::Dims) {
                for x in v {
                    if let RV::Q(q) = x {
                        dset.insert(q.clone());
                    }
                }
            }
            if let Some(v) = rules.vals.get(&RK::OmitDims) {
                for x in v {
                    if let RV::Q(q) = x {
                        dset.remove(q);
                    }
                }
            }
            for d in dset {
                let typed = self
                    .dts
                    .concept(&d)
                    .map(|c| c.typed_domain.is_some())
                    .unwrap_or(false);
                let rk = RK::Dim(d.clone());
                let mut val: Option<OutDim> = None;
                let mut from_rule = false;
                match rules.vals.get(&rk).and_then(|v| v.first()) {
                    Some(RV::Q(q)) => {
                        val = Some(OutDim::Explicit(q.clone()));
                        from_rule = true;
                    }
                    Some(RV::Node(nid)) => {
                        let n = fnode.doc.node(*nid);
                        val = Some(OutDim::Typed(
                            n.to_xml(),
                            n.string_value().trim().to_string(),
                        ));
                        from_rule = true;
                    }
                    _ => {}
                }
                if !from_rule {
                    if let Some(ps) = rules.progs.get(&rk) {
                        if let Some((e, nid)) = ps.first() {
                            let n = fnode.doc.node(*nid);
                            if rules.typed_xpath.contains(&d) {
                                let v = self.eval_expr(Some(st), n, e, Some(self.root_item()))?;
                                match v.as_slice() {
                                    [Item::Node(x)] if x.kind() == XK::Element => {
                                        val = Some(OutDim::Typed(
                                            serialize_node(x),
                                            x.string_value().trim().to_string(),
                                        ));
                                    }
                                    _ => {
                                        errors.push(
                                            "xbrlfe:wrongXpathResultForTypedDimensionRule".into(),
                                        );
                                        continue;
                                    }
                                }
                            } else {
                                match self.eval_atomic(Some(st), n, e, Some(self.root_item()))? {
                                    Some(Atomic::QName(q)) => {
                                        val = Some(OutDim::Explicit(xp::cq(&q)))
                                    }
                                    Some(_) => {
                                        return Err(crate::eval::err(
                                            "err:XPTY0004",
                                            "dimension member must be an xs:QName",
                                        ))
                                    }
                                    None => {}
                                }
                            }
                            from_rule = true;
                        }
                    }
                }
                let mut container_seg = true;
                if !from_rule {
                    let src = rule_source(fnode, &rk);
                    let miss = if typed {
                        "xbrlfe:missingSAVForTypedDimensionRule"
                    } else {
                        "xbrlfe:missingSAVForExplicitDimensionRule"
                    };
                    match self.sav(st, &src, &Aspect::Dim(d.clone()), Some(miss)) {
                        Src::Fact(f) => match self.dim_value(f, &d) {
                            Some(DV::Explicit(m, c)) => {
                                val = Some(OutDim::Explicit(m));
                                container_seg = c == crossfoot_core::DimContainer::Segment;
                            }
                            Some(DV::Default(m)) => val = Some(OutDim::Explicit(m)),
                            Some(DV::Typed(canon, fr, c)) => {
                                let tm = self.inst.node(fr);
                                let xml =
                                    tm.elements().next().map(|e| e.to_xml()).unwrap_or_default();
                                val = Some(OutDim::Typed(xml, canon));
                                container_seg = c == crossfoot_core::DimContainer::Segment;
                            }
                            None => {}
                        },
                        Src::Err(e) => {
                            if !e.starts_with("xbrlfe:missingSAV") {
                                errors.push(e);
                            }
                        }
                        Src::None => {}
                    }
                }
                if let Some(v) = val {
                    if let OutDim::Explicit(m) = &v {
                        if self.dim_defaults.get(&d) == Some(m) {
                            continue;
                        }
                    }
                    dims.insert(d, (v, container_seg));
                }
            }
        }
        for (k, out) in [(RK::Seg, &mut seg), (RK::Scen, &mut scen)] {
            let is_seg = k == RK::Seg;
            let aspect = match (dimensional, is_seg) {
                (true, true) => Aspect::NSeg,
                (true, false) => Aspect::NScen,
                (false, true) => Aspect::CSeg,
                (false, false) => Aspect::CScen,
            };
            let mut rule_frags: Vec<String> = Vec::new();
            let mut occ_empty = false;
            if let Some(v) = rules.vals.get(&k) {
                for x in v {
                    match x {
                        RV::OccEmpty => occ_empty = true,
                        RV::Node(nid) => {
                            let n = fnode.doc.node(*nid);
                            if dimensional && &*n.name().ns == crossfoot_core::ns::XBRLDI {
                                errors.push("xbrlfe:badSubsequentOCCValue".into());
                            }
                            rule_frags.push(n.to_xml());
                        }
                        _ => {}
                    }
                }
            }
            if let Some(ps) = rules.progs.get(&k) {
                for (e, nid) in ps {
                    let n = fnode.doc.node(*nid);
                    for it in self.eval_expr(Some(st), n, e, Some(self.root_item()))? {
                        if let Item::Node(x) = it {
                            if x.kind() == XK::Element {
                                if dimensional
                                    && x.name()
                                        .map(|q| q.ns_str() == crossfoot_core::ns::XBRLDI)
                                        .unwrap_or(false)
                                {
                                    errors.push("xbrlfe:badSubsequentOCCValue".into());
                                }
                                rule_frags.push(serialize_node(&x));
                            }
                        }
                    }
                }
            }
            if !occ_empty {
                let src = rule_source(fnode, &k);
                if let Src::Fact(f) = self.sav(st, &src, &aspect, None) {
                    if !self.facts[f].tuple {
                        let nodes = if dimensional {
                            self.non_dim_nodes(f, is_seg)
                        } else {
                            self.container_node(f, is_seg)
                                .map(|c| c.elements().collect())
                                .unwrap_or_default()
                        };
                        for n in nodes {
                            out.push(n.to_xml());
                        }
                    }
                }
            }
            out.extend(rule_frags);
        }
        if !rules.conflicts.is_empty() {
            errors.push("xbrlfe:conflictingAspectRules".into());
        }
        if !errors.is_empty() {
            for e in &errors {
                let code = e.split(':').take(2).collect::<Vec<_>>().join(":");
                self.error(&code, format!("formula {}: {}", self.res_label(vs.res), e));
            }
            return Ok(None);
        }
        let concept = concept.unwrap();
        // the output must be XBRL-valid: the period must suit the concept's period type
        if let Some(pt) = self.dts.concept(&concept).and_then(|c| c.period_type) {
            let ok = match (&period, pt) {
                (OutPeriod::Instant(_), crossfoot_core::PeriodType::Instant) => true,
                (_, crossfoot_core::PeriodType::Duration) => {
                    !matches!(period, OutPeriod::Instant(_))
                }
                _ => false,
            };
            if !ok {
                self.error(
                    "xbrl.4.7.2:contextPeriodType",
                    format!(
                        "formula {}: output fact {} has a period that does not match its period type",
                        self.res_label(vs.res),
                        concept.clark()
                    ),
                );
            }
        }
        // value
        let vexpr = fnode.att("value").unwrap_or("()");
        let v = self.eval_expr(Some(st), fnode, vexpr, None)?;
        let v = atomize(&v)?;
        if v.len() > 1 {
            self.error(
                "xbrlfe:nonSingletonOutputValue",
                format!(
                    "formula {} value is a sequence of {} items",
                    self.res_label(vs.res),
                    v.len()
                ),
            );
            return Ok(None);
        }
        let mut of = OutFact {
            concept,
            scheme,
            ident,
            period,
            dims,
            seg,
            scen,
            unit,
            value: None,
            num: None,
            decimals: None,
            precision: None,
            qname_value: None,
        };
        let is_fraction = cdef.map(|c| c.is_fraction).unwrap_or(false);
        if let Some(x) = v.into_iter().next() {
            let mut decimals: Option<f64> = None;
            let mut precision: Option<f64> = None;
            if numeric && !is_fraction {
                if let Some(a) = self.rule_prog_atomic(st, fnode, &rules, &RK::Decimals)? {
                    let d = acc_f64(&a);
                    decimals = Some(d);
                    of.decimals = Some(fmt_acc(d));
                } else {
                    let p = match self.rule_prog_atomic(st, fnode, &rules, &RK::Precision)? {
                        Some(a) => acc_f64(&a),
                        None => 0.0,
                    };
                    precision = Some(p);
                    of.precision = Some(fmt_acc(p));
                }
            }
            of.num = if x.is_numeric() {
                Some(x.to_f64())
            } else {
                None
            };
            of.value = Some(format_value(&x, decimals, precision));
            if let Atomic::QName(q) = &x {
                of.qname_value = Some(xp::cq(q));
            }
        }
        Ok(Some(of))
    }

    // ---------------------------------------------------------------- consistency assertions

    pub fn consistency(&self, _st: &EvalState, formula: ResourceId, of: &OutFact) {
        for (ca, formulas) in &self.model.consistency {
            if !formulas.contains(&formula) {
                continue;
            }
            let n = self.res_node(*ca);
            let abs = n.att("absoluteAcceptanceRadius");
            let prop = n.att("proportionalAcceptanceRadius");
            let strict = n.att("strict").map(|v| v.trim() == "true").unwrap_or(false);
            let numeric = self
                .dts
                .concept(&of.concept)
                .map(|c| c.is_numeric)
                .unwrap_or(false);
            let nil = of.value.is_none();
            let dprec = out_inferred_precision(of);
            if numeric && !nil && dprec == 0.0 && abs.is_none() && prop.is_none() {
                continue;
            }
            let matched: Vec<usize> = (0..self.facts.len())
                .filter(|&f| {
                    !self.facts[f].nil && !self.facts[f].tuple && self.out_matches(of, f, numeric)
                })
                .collect();
            let mut sat: Option<bool> = if matched.is_empty() {
                if strict {
                    Some(nil)
                } else {
                    continue;
                }
            } else if nil {
                Some(false)
            } else {
                Some(true)
            };
            for &f in &matched {
                if sat != Some(true) {
                    break;
                }
                if numeric {
                    let fp = self.inferred_precision(f).unwrap_or(0.0);
                    let fv: f64 = self
                        .fact_of(f)
                        .value
                        .as_deref()
                        .unwrap_or("0")
                        .trim()
                        .parse()
                        .unwrap_or(f64::NAN);
                    let dv = of.num.unwrap_or(f64::NAN);
                    if fp == 0.0 && abs.is_none() && prop.is_none() {
                        sat = None;
                        break;
                    }
                    if abs.is_some() || prop.is_some() {
                        let expr = abs.or(prop).unwrap();
                        let cst = self.consis_state(*ca);
                        let r = self
                            .eval_expr(Some(&cst), n, expr, Some(Item::double(dv)))
                            .ok()
                            .and_then(|v| atomize(&v).ok())
                            .and_then(|v| v.into_iter().next())
                            .map(|a| a.to_f64());
                        match r {
                            Some(mut acc) => {
                                if prop.is_some() && abs.is_none() {
                                    acc *= dv;
                                }
                                sat =
                                    Some((dv - fv).abs() <= acc.abs() + 1e-12 * acc.abs().max(1.0));
                            }
                            None => sat = None,
                        }
                    } else {
                        let p = dprec.min(fp);
                        if p == 0.0 || round_sig(dv, p) != round_sig(fv, p) {
                            sat = Some(false);
                        }
                    }
                } else {
                    let fv = self.fact_of(f).value.clone().unwrap_or_default();
                    if crossfoot_core::canonical::normalize_text(&fv)
                        != crossfoot_core::canonical::normalize_text(
                            of.value.as_deref().unwrap_or(""),
                        )
                    {
                        sat = Some(false);
                    }
                }
            }
            if let Some(s) = sat {
                let mut c = self.consis.borrow_mut();
                let e = c.entry(*ca).or_insert((0, 0, vec![]));
                if s {
                    e.0 += 1;
                } else {
                    e.1 += 1;
                }
            }
        }
    }

    pub fn consistency_nil(&self, _formula: ResourceId) {}

    /// Evaluation scope of a consistency assertion: its parameter arcs by name, then all
    /// parameters by their own names.
    fn consis_state(&self, ca: ResourceId) -> EvalState {
        let mut g: HashMap<xp::XQ, usize> = HashMap::new();
        let mut names: Vec<QName> = Vec::new();
        let mut vals: Vec<Option<std::rc::Rc<Seq>>> = Vec::new();
        for (rid, r) in self.dts.relationships(AR_CONSIS_PARAM, None) {
            if self.model.endpoint_res(&r.from) != Some(ca) {
                continue;
            }
            let Some(t) = self.model.endpoint_res(&r.to) else {
                continue;
            };
            let arc = self.dts.arc_node(rid);
            let Some(name) = arc
                .att("name")
                .and_then(|n| xp::resolve_qname_nodefault(arc, n))
            else {
                continue;
            };
            if !g.contains_key(&xp::xq(&name)) {
                g.insert(xp::xq(&name), names.len());
                names.push(name);
                vals.push(self.param_value(t));
            }
        }
        let params = self.params.borrow();
        for p in &self.model.params {
            if !g.contains_key(&xp::xq(&p.name)) {
                g.insert(xp::xq(&p.name), names.len());
                names.push(p.name.clone());
                vals.push(params.get(&p.name).cloned());
            }
        }
        EvalState {
            vsi: 2_000_000 + ca.0 as usize,
            scope: std::rc::Rc::new(crate::eval::Scope {
                globals: std::rc::Rc::new(g),
                names,
            }),
            vals,
            bindings: vec![],
            uaf: HashMap::new(),
            evals: vec![],
            seen: Default::default(),
            exist_count: 0,
            sat: 0,
            unsat: 0,
            messages: vec![],
        }
    }

    fn out_matches(&self, of: &OutFact, f: usize, numeric: bool) -> bool {
        let fi = &self.facts[f];
        if fi.concept != of.concept {
            return false;
        }
        let Some(ctx) = self.ctx_of(f) else {
            return false;
        };
        if *ctx.entity_scheme != *of.scheme || ctx.entity_id.trim() != of.ident {
            return false;
        }
        let pe = match (&ctx.period, &of.period) {
            (Period::Forever, OutPeriod::Forever) => true,
            (Period::Instant(i), OutPeriod::Instant(s)) => XDateTime::parse(s, true)
                .map(|x| x.secs == i.secs)
                .unwrap_or(false),
            (Period::Duration { start, end }, OutPeriod::Duration(s, e)) => {
                XDateTime::parse(s, false)
                    .map(|x| x.secs == start.secs)
                    .unwrap_or(false)
                    && XDateTime::parse(e, true)
                        .map(|x| x.secs == end.secs)
                        .unwrap_or(false)
            }
            _ => false,
        };
        if !pe {
            return false;
        }
        if numeric {
            let Some(u) = self.unit_of(f) else {
                return false;
            };
            let Some((m, d)) = &of.unit else { return false };
            let mut a = u.numerator.clone();
            let mut b = m.clone();
            a.sort_by_key(|q| q.clark());
            b.sort_by_key(|q| q.clark());
            let mut c = u.denominator.clone();
            let mut e = d.clone();
            c.sort_by_key(|q| q.clark());
            e.sort_by_key(|q| q.clark());
            if a != b || c != e {
                return false;
            }
        }
        // dimensions
        let mut fd: BTreeMap<QName, OutDim> = BTreeMap::new();
        for dv in &ctx.dims {
            match dv {
                crossfoot_core::DimValue::Explicit {
                    dimension, member, ..
                } => {
                    fd.insert(dimension.clone(), OutDim::Explicit(member.clone()));
                }
                crossfoot_core::DimValue::Typed {
                    dimension,
                    canonical,
                    ..
                } => {
                    fd.insert(
                        dimension.clone(),
                        OutDim::Typed(String::new(), canonical.clone()),
                    );
                }
            }
        }
        if fd.len() != of.dims.len() {
            return false;
        }
        for (k, (v, _)) in &of.dims {
            match (fd.get(k), v) {
                (Some(OutDim::Explicit(a)), OutDim::Explicit(b)) if a == b => {}
                (Some(OutDim::Typed(_, a)), OutDim::Typed(_, b)) if a == b => {}
                _ => return false,
            }
        }
        true
    }
}

/// A decimals/precision rule value: a number, or the string 'INF'.
fn acc_f64(a: &Atomic) -> f64 {
    match a {
        Atomic::String(s, _) | Atomic::Untyped(s) if s.trim() == "INF" => f64::INFINITY,
        _ => a.to_f64(),
    }
}

fn fmt_acc(d: f64) -> String {
    if d.is_infinite() {
        "INF".into()
    } else {
        format!("{}", d as i64)
    }
}

fn round_sig(v: f64, p: f64) -> f64 {
    if v == 0.0 || p.is_infinite() {
        return v;
    }
    let mag = v.abs().log10().floor() as i32 + 1;
    let dec = p as i32 - mag;
    let f = 10f64.powi(dec);
    (v * f).round() / f
}

pub fn out_inferred_precision(of: &OutFact) -> f64 {
    if let Some(p) = &of.precision {
        return if p == "INF" {
            f64::INFINITY
        } else {
            p.parse().unwrap_or(0.0)
        };
    }
    if let Some(d) = &of.decimals {
        if d == "INF" {
            return f64::INFINITY;
        }
        let d: f64 = d.parse().unwrap_or(0.0);
        let v = of.num.unwrap_or(0.0);
        if v == 0.0 {
            return 0.0;
        }
        return (v.abs().log10().floor() + 1.0 + d).max(0.0);
    }
    0.0
}

fn format_value(x: &Atomic, decimals: Option<f64>, precision: Option<f64>) -> String {
    match x {
        Atomic::Double(_) | Atomic::Float(_) => {
            let f = x.to_f64();
            if f.is_nan()
                || f.is_infinite()
                || matches!(precision, Some(p) if p == 0.0 || p.is_infinite())
                || matches!(decimals, Some(d) if d.is_infinite())
            {
                return shortest(f);
            }
            if let Some(d) = decimals {
                if d >= 0.0 {
                    return format!("{:.*}", d as usize, f);
                }
                let m = 10f64.powi((-d) as i32);
                return format!("{}", ((f / m).round() * m) as i64);
            }
            if let Some(p) = precision {
                let a = f.abs();
                let lg = if a != 0.0 { a.log10() } else { 0.0 };
                let digits = p as i64 - lg as i64 - if a >= 1.0 { 1 } else { 0 };
                if digits >= 0 {
                    return format!("{:.*}", digits as usize, f);
                }
            }
            shortest(f)
        }
        Atomic::Decimal(dv) => {
            if matches!(precision, Some(p) if p == 0.0 || p.is_infinite())
                || matches!(decimals, Some(d) if d.is_infinite())
            {
                return dv.to_string();
            }
            if let Some(d) = decimals {
                if d >= 0.0 {
                    return dv.round_to_scale(d as u32).to_string_fixed(d as usize);
                }
                return dv.to_string();
            }
            if let Some(p) = precision {
                let a = dv.to_f64().abs();
                let lg = if a != 0.0 { a.log10() } else { 0.0 };
                let digits = p as i64 - lg as i64 - if a >= 1.0 { 1 } else { 0 };
                if digits >= 0 {
                    return dv
                        .round_to_scale(digits as u32)
                        .to_string_fixed(digits as usize);
                }
            }
            dv.to_string()
        }
        Atomic::Integer(i, _) => i.to_string(),
        Atomic::Boolean(b) => if *b { "true" } else { "false" }.to_string(),
        _ => x.to_string_owned(),
    }
}

trait FixedStr {
    fn to_string_fixed(&self, scale: usize) -> String;
}

impl FixedStr for crossfoot_xpath::xdm::decimal::Decimal {
    fn to_string_fixed(&self, scale: usize) -> String {
        let s = self.to_string();
        if scale == 0 {
            return s;
        }
        let (int, frac) = match s.split_once('.') {
            Some((i, f)) => (i.to_string(), f.to_string()),
            None => (s.clone(), String::new()),
        };
        let mut frac = frac;
        while frac.len() < scale {
            frac.push('0');
        }
        format!("{}.{}", int, frac)
    }
}

fn shortest(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "INF" } else { "-INF" }.into()
    } else {
        let s = format!("{}", f);
        s
    }
}

/// Serialize an XPath tree element with its in-scope namespaces declared on it.
pub fn serialize_node(n: &NodeRef) -> String {
    let mut out = String::new();
    ser(n, &mut out, true);
    out
}

fn esc(s: &str, attr: bool) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' if attr => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

fn ser(n: &NodeRef, out: &mut String, top: bool) {
    match n.kind() {
        XK::Element => {
            let name = n.name().map(|q| q.lexical()).unwrap_or_default();
            out.push('<');
            out.push_str(&name);
            let decls = if top {
                n.in_scope_namespaces()
            } else {
                n.data().ns_decls.clone()
            };
            for (p, u) in decls {
                if &*p == "xml" {
                    continue;
                }
                if p.is_empty() {
                    out.push_str(&format!(" xmlns=\"{}\"", esc(&u, true)));
                } else {
                    out.push_str(&format!(" xmlns:{}=\"{}\"", p, esc(&u, true)));
                }
            }
            for a in n.attributes() {
                out.push_str(&format!(
                    " {}=\"{}\"",
                    a.name().map(|q| q.lexical()).unwrap_or_default(),
                    esc(&a.string_value(), true)
                ));
            }
            let ch: Vec<NodeRef> = n.children().collect();
            if ch.is_empty() {
                out.push_str("/>");
            } else {
                out.push('>');
                for c in ch {
                    ser(&c, out, false);
                }
                out.push_str(&format!("</{}>", name));
            }
        }
        XK::Text => out.push_str(&esc(&n.string_value(), false)),
        _ => {}
    }
}

/// Serialize output facts as an XBRL instance.
pub fn serialize(p: &Proc<'_>, facts: &[OutFact]) -> String {
    let mut prefixes: Vec<(String, String)> = vec![
        ("xbrli".into(), crossfoot_core::ns::XBRLI.into()),
        ("link".into(), crossfoot_core::ns::LINK.into()),
        ("xlink".into(), crossfoot_core::ns::XLINK.into()),
        ("xbrldi".into(), crossfoot_core::ns::XBRLDI.into()),
        ("xsi".into(), crossfoot_core::ns::XSI.into()),
    ];
    let pfx = |ns: &str, hint: &str, prefixes: &mut Vec<(String, String)>| -> String {
        if let Some((p, _)) = prefixes.iter().find(|(_, u)| u == ns) {
            return p.clone();
        }
        let mut cand = if hint.is_empty() || prefixes.iter().any(|(p, _)| p == hint) {
            format!("ns{}", prefixes.len())
        } else {
            hint.to_string()
        };
        while prefixes.iter().any(|(p, _)| *p == cand) {
            cand.push('x');
        }
        prefixes.push((cand.clone(), ns.to_string()));
        cand
    };
    let q = |qn: &QName, prefixes: &mut Vec<(String, String)>| -> String {
        if qn.ns.is_empty() {
            return qn.local.to_string();
        }
        format!("{}:{}", pfx(&qn.ns, &qn.prefix, prefixes), qn.local)
    };
    let mut body = String::new();
    for (i, f) in facts.iter().enumerate() {
        let cid = format!("c{}", i + 1);
        body.push_str(&format!("<xbrli:context id=\"{}\"><xbrli:entity><xbrli:identifier scheme=\"{}\">{}</xbrli:identifier>", cid, esc(&f.scheme, true), esc(&f.ident, false)));
        let seg_dims: Vec<_> = f.dims.iter().filter(|(_, (_, s))| *s).collect();
        let scen_dims: Vec<_> = f.dims.iter().filter(|(_, (_, s))| !*s).collect();
        let container = |dims: &Vec<(&QName, &(OutDim, bool))>,
                         frags: &Vec<String>,
                         prefixes: &mut Vec<(String, String)>|
         -> String {
            let mut s = String::new();
            for (d, (v, _)) in dims {
                match v {
                    OutDim::Explicit(m) => {
                        let dq = q(d, prefixes);
                        let mq = q(m, prefixes);
                        s.push_str(&format!(
                            "<xbrldi:explicitMember dimension=\"{}\">{}</xbrldi:explicitMember>",
                            dq, mq
                        ));
                    }
                    OutDim::Typed(xml, _) => {
                        let dq = q(d, prefixes);
                        s.push_str(&format!(
                            "<xbrldi:typedMember dimension=\"{}\">{}</xbrldi:typedMember>",
                            dq, xml
                        ));
                    }
                }
            }
            for fr in frags {
                s.push_str(fr);
            }
            s
        };
        let segs = container(&seg_dims, &f.seg, &mut prefixes);
        if !segs.is_empty() {
            body.push_str(&format!("<xbrli:segment>{}</xbrli:segment>", segs));
        }
        body.push_str("</xbrli:entity><xbrli:period>");
        match &f.period {
            OutPeriod::Instant(s) => {
                body.push_str(&format!("<xbrli:instant>{}</xbrli:instant>", s))
            }
            OutPeriod::Duration(s, e) => body.push_str(&format!(
                "<xbrli:startDate>{}</xbrli:startDate><xbrli:endDate>{}</xbrli:endDate>",
                s, e
            )),
            OutPeriod::Forever => body.push_str("<xbrli:forever/>"),
        }
        body.push_str("</xbrli:period>");
        let scens = container(&scen_dims, &f.scen, &mut prefixes);
        if !scens.is_empty() {
            body.push_str(&format!("<xbrli:scenario>{}</xbrli:scenario>", scens));
        }
        body.push_str("</xbrli:context>");
        let mut attrs = format!(" contextRef=\"{}\"", cid);
        if let Some((m, d)) = &f.unit {
            let uid = format!("u{}", i + 1);
            body.push_str(&format!("<xbrli:unit id=\"{}\">", uid));
            let ms = |v: &Vec<QName>, prefixes: &mut Vec<(String, String)>| -> String {
                v.iter()
                    .map(|x| format!("<xbrli:measure>{}</xbrli:measure>", q(x, prefixes)))
                    .collect()
            };
            if d.is_empty() {
                let s = ms(m, &mut prefixes);
                body.push_str(&s);
            } else {
                let a = ms(m, &mut prefixes);
                let b = ms(d, &mut prefixes);
                body.push_str(&format!("<xbrli:divide><xbrli:unitNumerator>{}</xbrli:unitNumerator><xbrli:unitDenominator>{}</xbrli:unitDenominator></xbrli:divide>", a, b));
            }
            body.push_str("</xbrli:unit>");
            attrs.push_str(&format!(" unitRef=\"{}\"", uid));
        }
        if let Some(d) = &f.decimals {
            attrs.push_str(&format!(" decimals=\"{}\"", d));
        }
        if let Some(pr) = &f.precision {
            attrs.push_str(&format!(" precision=\"{}\"", pr));
        }
        let cname = q(&f.concept, &mut prefixes);
        match &f.value {
            None => body.push_str(&format!("<{}{} xsi:nil=\"true\"/>", cname, attrs)),
            Some(v) => {
                let text = match &f.qname_value {
                    Some(qv) => q(qv, &mut prefixes),
                    None => esc(v, false),
                };
                body.push_str(&format!("<{}{}>{}</{}>", cname, attrs, text, cname));
            }
        }
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xbrli:xbrl");
    for (p, u) in &prefixes {
        out.push_str(&format!(" xmlns:{}=\"{}\"", p, esc(u, true)));
    }
    out.push('>');
    for s in &p.inst.schema_refs {
        out.push_str(&format!(
            "<link:schemaRef xlink:type=\"simple\" xlink:href=\"{}\"/>",
            esc(s, true)
        ));
    }
    out.push_str(&body);
    out.push_str("</xbrli:xbrl>\n");
    let _: Option<Seq> = None;
    let _ = AT::String;
    out
}
