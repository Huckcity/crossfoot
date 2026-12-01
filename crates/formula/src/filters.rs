//! Filters (XBRL Filters 1.0 and the 2010 aspect-cover / concept-relation filters).

use std::collections::{BTreeSet, HashSet};

use crossfoot_core::xml::Node;
use crossfoot_core::{Endpoint, Period, QName, ResourceId};
use crossfoot_xpath::xdm::atomic::Atomic;
use crossfoot_xpath::xdm::item::Item;
use crossfoot_xpath::{XError, XResult};

use crate::aspects::Aspect;
use crate::eval::{EvalState, Proc, VKind, VB};
use crate::model::*;
use crate::xp;

pub const NS_CF: &str = "http://xbrl.org/2008/filter/concept";
pub const NS_BF: &str = "http://xbrl.org/2008/filter/boolean";
pub const NS_DF: &str = "http://xbrl.org/2008/filter/dimension";
pub const NS_EF: &str = "http://xbrl.org/2008/filter/entity";
pub const NS_GF: &str = "http://xbrl.org/2008/filter/general";
pub const NS_MF: &str = "http://xbrl.org/2008/filter/match";
pub const NS_PF: &str = "http://xbrl.org/2008/filter/period";
pub const NS_RF: &str = "http://xbrl.org/2008/filter/relative";
pub const NS_SSF: &str = "http://xbrl.org/2008/filter/segment-scenario";
pub const NS_TF: &str = "http://xbrl.org/2008/filter/tuple";
pub const NS_UF: &str = "http://xbrl.org/2008/filter/unit";
pub const NS_VF: &str = "http://xbrl.org/2008/filter/value";
pub const NS_ACF: &str = "http://xbrl.org/2010/filter/aspect-cover";
pub const NS_CRF: &str = "http://xbrl.org/2010/filter/concept-relation";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FType {
    Group,
    Var,
    And,
    Or,
}

pub fn is_filter(el: &QName) -> bool {
    matches!(
        &*el.ns,
        NS_CF
            | NS_BF
            | NS_DF
            | NS_EF
            | NS_GF
            | NS_MF
            | NS_PF
            | NS_RF
            | NS_SSF
            | NS_TF
            | NS_UF
            | NS_VF
            | NS_ACF
            | NS_CRF
    )
}

fn child<'a>(n: Node<'a>, ns: &str, local: &str) -> Option<Node<'a>> {
    n.elements().find(|c| c.is(ns, local))
}

fn match_aspect(local: &str) -> Option<Aspect> {
    Some(match local {
        "matchConcept" => Aspect::Concept,
        "matchLocation" => Aspect::Location,
        "matchUnit" => Aspect::Unit,
        "matchEntityIdentifier" => Aspect::Entity,
        "matchPeriod" => Aspect::Period,
        "matchSegment" => Aspect::CSeg,
        "matchScenario" => Aspect::CScen,
        "matchNonXDTSegment" => Aspect::NSeg,
        "matchNonXDTScenario" => Aspect::NScen,
        _ => return None,
    })
}

impl<'a> Proc<'a> {
    pub fn filter_facts(
        &self,
        st: &EvalState,
        vb: &mut VB,
        mut facts: Vec<usize>,
        arcs: &[FilterArc],
        ft: FType,
    ) -> XResult<Vec<usize>> {
        let mut union: Vec<usize> = Vec::new();
        for arc in arcs {
            let el = &self.dts.resource(arc.filter).element;
            if !is_filter(el) {
                continue;
            }
            let r = self.apply_filter(st, vb, arc.filter, &facts, arc.complement)?;
            if ft == FType::Or {
                let have: HashSet<usize> = union.iter().copied().collect();
                union.extend(r.into_iter().filter(|f| !have.contains(f)));
            } else {
                facts = r;
            }
            if ft != FType::Group && arc.cover {
                for a in self.filter_covers(arc.filter, vb) {
                    vb.covered.insert(a);
                }
            }
        }
        if ft == FType::Or {
            union.sort();
            Ok(union)
        } else {
            Ok(facts)
        }
    }

    pub fn filter_covers(&self, filter: ResourceId, vb: &VB) -> Vec<Aspect> {
        let n = self.res_node(filter);
        let ns = &*n.name().ns;
        let local = n.local();
        match ns {
            NS_CF | NS_CRF => vec![Aspect::Concept],
            NS_EF => vec![Aspect::Entity],
            NS_PF => vec![Aspect::Period],
            NS_TF => vec![Aspect::Location],
            NS_UF => vec![Aspect::Unit],
            NS_SSF => vec![if local == "segment" {
                Aspect::CSeg
            } else {
                Aspect::CScen
            }],
            NS_DF => match self.static_dim_qname(n) {
                Some(d) => vec![Aspect::Dim(d)],
                None => vec![],
            },
            NS_MF => {
                if local == "matchDimension" {
                    n.att("dimension")
                        .and_then(|d| xp::resolve_qname(n, d))
                        .map(|d| vec![Aspect::Dim(d)])
                        .unwrap_or_default()
                } else {
                    match_aspect(local).map(|a| vec![a]).unwrap_or_default()
                }
            }
            NS_RF => vb.defined.iter().cloned().collect(),
            NS_BF => {
                let mut out = Vec::new();
                for a in self.model.arcs_from(self.dts, filter, AR_BOOLEAN_FILTER) {
                    if a.cover {
                        out.extend(self.filter_covers(a.filter, vb));
                    }
                }
                out
            }
            NS_ACF => {
                let mut out = Vec::new();
                for a in n.elements().filter(|c| c.is(NS_ACF, "aspect")) {
                    let t = a.string_value();
                    match t.trim() {
                        "all" => out.extend([
                            Aspect::Location,
                            Aspect::Concept,
                            Aspect::Entity,
                            Aspect::Period,
                            Aspect::Unit,
                            Aspect::NSeg,
                            Aspect::NScen,
                            Aspect::CSeg,
                            Aspect::CScen,
                        ]),
                        "dimensions" => {}
                        t => {
                            if let Some(a) = Aspect::from_token(t) {
                                out.push(a);
                            }
                        }
                    }
                }
                for d in n
                    .descendants()
                    .filter(|c| c.is_element() && c.is(NS_ACF, "qname"))
                {
                    if d.parent_element()
                        .map(|p| p.local() != "excludeDimension")
                        .unwrap_or(true)
                    {
                        if let Some(q) = xp::resolve_qname(d, &d.string_value()) {
                            out.push(Aspect::Dim(q));
                        }
                    }
                }
                for d in n
                    .descendants()
                    .filter(|c| c.is_element() && c.is(NS_ACF, "qnameExpression"))
                {
                    if d.parent_element()
                        .map(|p| p.local() != "excludeDimension")
                        .unwrap_or(true)
                    {
                        if let Ok(Some(q)) =
                            self.eval_qname(self.cur_state(), d, &d.string_value(), None)
                        {
                            out.push(Aspect::Dim(q));
                        }
                    }
                }
                out
            }
            _ => vec![],
        }
    }

    fn static_dim_qname(&self, n: Node<'_>) -> Option<QName> {
        let d = child(n, NS_DF, "dimension")?;
        if let Some(q) = child(d, NS_DF, "qname") {
            return xp::resolve_qname(q, &q.string_value());
        }
        if let Some(e) = child(d, NS_DF, "qnameExpression") {
            return self
                .eval_qname(self.cur_state(), e, &e.string_value(), None)
                .ok()
                .flatten();
        }
        None
    }

    /// Aspect-cover filters covering "dimensions": cover every dimension of the aspect universe
    /// except excluded ones.
    pub fn cover_aspect_cover_dims(&self, vb: &mut VB, arcs: &[FilterArc]) {
        for arc in arcs {
            if !arc.cover {
                continue;
            }
            let n = self.res_node(arc.filter);
            if n.is(NS_ACF, "aspectCover") {
                let all = n
                    .elements()
                    .filter(|c| c.is(NS_ACF, "aspect"))
                    .any(|a| matches!(a.string_value().trim(), "all" | "dimensions"));
                if all {
                    let mut excluded: HashSet<QName> = HashSet::new();
                    for ex in n.elements().filter(|c| c.is(NS_ACF, "excludeDimension")) {
                        for q in ex.elements() {
                            if q.local() == "qname" {
                                if let Some(x) = xp::resolve_qname(q, &q.string_value()) {
                                    excluded.insert(x);
                                }
                            } else if let Ok(Some(x)) =
                                self.eval_qname(None, q, &q.string_value(), None)
                            {
                                excluded.insert(x);
                            }
                        }
                    }
                    for d in &self.dims_universe {
                        if !excluded.contains(d) {
                            vb.covered.insert(Aspect::Dim(d.clone()));
                        }
                    }
                }
            } else if n.name().ns.as_ref() == NS_BF {
                let sub = self
                    .model
                    .arcs_from(self.dts, arc.filter, AR_BOOLEAN_FILTER);
                self.cover_aspect_cover_dims(vb, &sub);
            }
        }
    }

    fn qnames_of(
        &self,
        st: &EvalState,
        parent: Node<'_>,
        ns: &str,
        f: usize,
    ) -> XResult<Vec<QName>> {
        let mut out = Vec::new();
        for c in parent.elements() {
            if c.is(ns, "qname") {
                if let Some(q) = xp::resolve_qname(c, &c.string_value()) {
                    out.push(q);
                }
            } else if c.is(ns, "qnameExpression") {
                if let Some(q) =
                    self.eval_qname(Some(st), c, &c.string_value(), Some(self.fact_item(f)))?
                {
                    out.push(q);
                }
            }
        }
        Ok(out)
    }

    fn bound_fact(&self, st: &EvalState, var: &QName) -> Option<usize> {
        st.bindings
            .iter()
            .rev()
            .find(|b| &b.name == var && b.kind == VKind::Fact && !b.fallback)
            .and_then(|b| b.fact)
    }

    pub(crate) fn apply_filter(
        &self,
        st: &EvalState,
        vb: &mut VB,
        filter: ResourceId,
        facts: &[usize],
        cmpl: bool,
    ) -> XResult<Vec<usize>> {
        let n = self.res_node(filter);
        let ns = n.name().ns.to_string();
        let local = n.local().to_string();
        if ns == NS_BF {
            let sub = self.model.arcs_from(self.dts, filter, AR_BOOLEAN_FILTER);
            let r = if sub.is_empty() {
                vec![]
            } else {
                self.filter_facts(
                    st,
                    vb,
                    facts.to_vec(),
                    &sub,
                    if local == "andFilter" {
                        FType::And
                    } else {
                        FType::Or
                    },
                )?
            };
            if cmpl {
                let s: HashSet<usize> = r.into_iter().collect();
                return Ok(facts.iter().copied().filter(|f| !s.contains(f)).collect());
            }
            return Ok(r);
        }
        if ns == NS_ACF {
            // aspect cover filters only cover; complement has no effect (61000 V-20)
            return Ok(facts.to_vec());
        }
        if ns == NS_DF && local == "explicitDimension" {
            return self.explicit_dim_filter(st, n, facts, cmpl);
        }
        let mut out = Vec::new();
        for &f in facts {
            let ok = self.filter_pred(st, vb, n, &ns, &local, f)?;
            if ok != cmpl {
                out.push(f);
            }
        }
        Ok(out)
    }

    fn filter_pred(
        &self,
        st: &EvalState,
        vb: &VB,
        n: Node<'_>,
        ns: &str,
        local: &str,
        f: usize,
    ) -> XResult<bool> {
        let fi = &self.facts[f];
        let item = || Some(self.fact_item(f));
        match (ns, local) {
            (NS_CF, "conceptName") => {
                let mut names = Vec::new();
                for c in n.elements().filter(|c| c.is(NS_CF, "concept")) {
                    names.extend(self.qnames_of(st, c, NS_CF, f)?);
                }
                Ok(names.contains(&fi.concept))
            }
            (NS_CF, "conceptPeriodType") => {
                let pt = n.att("periodType").unwrap_or("").trim();
                let c = self.dts.concept(&fi.concept);
                let cpt = c.and_then(|c| c.period_type).map(|p| match p {
                    crossfoot_core::PeriodType::Instant => "instant",
                    crossfoot_core::PeriodType::Duration => "duration",
                });
                Ok(match cpt {
                    Some(x) => x == pt || pt == "either",
                    None => false,
                })
            }
            (NS_CF, "conceptBalance") => {
                let b = n.att("balance").unwrap_or("").trim();
                let c = self.dts.concept(&fi.concept);
                let cb = c.and_then(|c| c.balance).map(|p| match p {
                    crossfoot_core::Balance::Debit => "debit",
                    crossfoot_core::Balance::Credit => "credit",
                });
                Ok(match cb {
                    Some(x) => x == b,
                    None => b == "none",
                })
            }
            (NS_CF, "conceptCustomAttribute") => {
                let Some(a) = child(n, NS_CF, "attribute") else {
                    return Ok(false);
                };
                let names = self.qnames_of(st, a, NS_CF, f)?;
                let Some(attr) = names.first() else {
                    return Ok(false);
                };
                let Some(c) = self.dts.concept(&fi.concept) else {
                    return Ok(false);
                };
                let Some((_, v)) = c.attrs.iter().find(|(q, _)| q == attr) else {
                    return Ok(false);
                };
                match n.att("value") {
                    None => Ok(true),
                    Some(expr) => {
                        let want = self.eval_atomic(Some(st), n, expr, item())?;
                        Ok(match want {
                            Some(w) => atomic_eq_lex(&w, v, self.dts.concept_node(c)),
                            None => false,
                        })
                    }
                }
            }
            (NS_CF, "conceptDataType") => {
                let Some(t) = child(n, NS_CF, "type") else {
                    return Ok(false);
                };
                let names = self.qnames_of(st, t, NS_CF, f)?;
                let strict = n.att("strict").map(|v| v.trim() == "true").unwrap_or(false);
                let Some(c) = self.dts.concept(&fi.concept) else {
                    return Ok(false);
                };
                let Some(ct) = &c.type_name else {
                    return Ok(false);
                };
                Ok(names.iter().any(|q| {
                    if strict {
                        q == ct
                    } else {
                        self.dts.schemas.derives_from(ct, q)
                    }
                }))
            }
            (NS_CF, "conceptSubstitutionGroup") => {
                let Some(t) = child(n, NS_CF, "substitutionGroup") else {
                    return Ok(false);
                };
                let names = self.qnames_of(st, t, NS_CF, f)?;
                let strict = n.att("strict").map(|v| v.trim() == "true").unwrap_or(false);
                let Some(c) = self.dts.concept(&fi.concept) else {
                    return Ok(false);
                };
                if strict {
                    Ok(c.substitution_group
                        .as_ref()
                        .map(|s| names.contains(s))
                        .unwrap_or(false))
                } else {
                    let chain = self.dts.schemas.substitution_chain(&fi.concept);
                    Ok(chain.iter().skip(1).any(|s| names.contains(s)))
                }
            }
            (NS_DF, "typedDimension") => {
                let Some(d) = self.static_dim_qname_for(st, n, f)? else {
                    return Ok(false);
                };
                if fi.tuple {
                    return Ok(false);
                }
                match self.dim_value(f, &d) {
                    Some(crate::aspects::DV::Typed(_, fr, _)) => match n.att("test") {
                        Some(t) => {
                            let x = self.map[fr.node.0 as usize];
                            self.eval_bool(Some(st), n, t, Some(Item::Node(self.tree.node(x))))
                        }
                        None => Ok(true),
                    },
                    _ => Ok(false),
                }
            }
            (NS_EF, _) => {
                let Some(ctx) = self.ctx_of(f) else {
                    return Ok(false);
                };
                if fi.tuple {
                    return Ok(false);
                }
                let scheme = &*ctx.entity_scheme;
                let ident = ctx.entity_id.trim();
                match local {
                    "identifier" => {
                        let ix = self.identifier_x(f);
                        self.eval_bool(
                            Some(st),
                            n,
                            n.att("test").unwrap_or("true()"),
                            ix.map(|x| Item::Node(self.tree.node(x))),
                        )
                    }
                    "specificScheme" => Ok(self
                        .eval_string(Some(st), n, n.att("scheme").unwrap_or("''"), item())?
                        .as_deref()
                        == Some(scheme)),
                    "specificIdentifier" => {
                        let s =
                            self.eval_string(Some(st), n, n.att("scheme").unwrap_or("''"), item())?;
                        let v =
                            self.eval_string(Some(st), n, n.att("value").unwrap_or("''"), item())?;
                        Ok(s.as_deref() == Some(scheme)
                            && v.as_deref().map(|v| v.trim()) == Some(ident))
                    }
                    "regexpScheme" => Ok(regex_search(n.att("pattern").unwrap_or(""), scheme)),
                    "regexpIdentifier" => Ok(regex_search(n.att("pattern").unwrap_or(""), ident)),
                    _ => Ok(false),
                }
            }
            (NS_GF, "general") => {
                self.eval_bool(Some(st), n, n.att("test").unwrap_or("true()"), item())
            }
            (NS_MF, _) => {
                let var = n
                    .att("variable")
                    .and_then(|v| xp::resolve_qname_nodefault(n, v));
                let Some(var) = var else { return Ok(false) };
                let Some(b) = st.bindings.iter().rev().find(|b| b.name == var) else {
                    return Ok(false);
                };
                if b.kind != VKind::Fact || b.fallback {
                    return Ok(false);
                }
                let aspect = if local == "matchDimension" {
                    match n.att("dimension").and_then(|d| xp::resolve_qname(n, d)) {
                        Some(d) => Aspect::Dim(d),
                        None => return Ok(false),
                    }
                } else {
                    match match_aspect(local) {
                        Some(a) => a,
                        None => return Ok(false),
                    }
                };
                let match_any = n
                    .att("matchAny")
                    .map(|v| v.trim() == "true")
                    .unwrap_or(false);
                if b.bind_seq && b.seq.len() > 1 {
                    if match_any {
                        return Ok(b
                            .seq
                            .iter()
                            .any(|o| self.aspect_match(Some(*o), f, &aspect)));
                    }
                    let first = b.seq[0];
                    if b.seq
                        .iter()
                        .any(|o| !self.aspect_match(Some(first), *o, &aspect))
                    {
                        return Err(crate::eval::err(
                            "xbrlmfe:inconsistentMatchedVariableSequence",
                            "matched variable sequence has inconsistent aspect values",
                        ));
                    }
                }
                if fi.tuple && !matches!(aspect, Aspect::Concept | Aspect::Location) {
                    return Ok(false);
                }
                Ok(self.aspect_match(b.fact, f, &aspect))
            }
            (NS_PF, _) => {
                if fi.tuple {
                    return Ok(false);
                }
                let Some(ctx) = self.ctx_of(f) else {
                    return Ok(false);
                };
                match local {
                    "period" => {
                        let px = self.period_x(f);
                        self.eval_bool(
                            Some(st),
                            n,
                            n.att("test").unwrap_or("true()"),
                            px.map(|x| Item::Node(self.tree.node(x))),
                        )
                    }
                    "forever" => Ok(matches!(ctx.period, Period::Forever)),
                    "periodStart" | "periodEnd" | "periodInstant" => {
                        let end = local != "periodStart";
                        let Some(want) = self.eval_filter_datetime(st, n, f, end)? else {
                            return Ok(false);
                        };
                        Ok(match (&ctx.period, local) {
                            (Period::Duration { start, .. }, "periodStart") => {
                                start.secs == want.secs && start.nanos == want.nanos
                            }
                            (Period::Duration { end, .. }, "periodEnd") => {
                                end.secs == want.secs && end.nanos == want.nanos
                            }
                            (Period::Instant(i), "periodInstant") => {
                                i.secs == want.secs && i.nanos == want.nanos
                            }
                            _ => false,
                        })
                    }
                    "instantDuration" => {
                        let Some(var) = n
                            .att("variable")
                            .and_then(|v| xp::resolve_qname_nodefault(n, v))
                        else {
                            return Ok(false);
                        };
                        let Some(of) = self.bound_fact(st, &var) else {
                            return Ok(false);
                        };
                        let Some(octx) = self.ctx_of(of) else {
                            return Ok(false);
                        };
                        let boundary = n.att("boundary").unwrap_or("end").trim();
                        match (&ctx.period, &octx.period) {
                            (Period::Instant(i), Period::Duration { start, end }) => {
                                Ok(if boundary == "start" {
                                    i.secs == start.secs
                                } else {
                                    i.secs == end.secs
                                })
                            }
                            _ => Ok(false),
                        }
                    }
                    _ => Ok(false),
                }
            }
            (NS_RF, "relativeFilter") => {
                let Some(var) = n
                    .att("variable")
                    .and_then(|v| xp::resolve_qname_nodefault(n, v))
                else {
                    return Ok(false);
                };
                let Some(ob) = st.bindings.iter().rev().find(|b| b.name == var) else {
                    return Ok(false);
                };
                if ob.kind != VKind::Fact || ob.fallback {
                    return Ok(false);
                }
                let of = ob.fact;
                let unc: Vec<Aspect> = vb
                    .defined
                    .difference(&vb.covered)
                    .filter(|a| **a != Aspect::Dims)
                    .cloned()
                    .collect();
                if !self.aspects_match(of, f, &unc) {
                    return Ok(false);
                }
                if fi.tuple {
                    return Ok(true);
                }
                for d in self.dim_aspects(f) {
                    let a = Aspect::Dim(d);
                    if !vb.covered.contains(&a)
                        && !ob.covered.contains(&a)
                        && !self.aspect_match(of, f, &a)
                    {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (NS_SSF, _) => {
                if fi.tuple {
                    return Ok(false);
                }
                let seg = local == "segment";
                let Some(ctx) = self.ctx_of(f) else {
                    return Ok(false);
                };
                let fr = if seg { ctx.segment } else { ctx.scenario };
                let Some(fr) = fr else { return Ok(false) };
                match n.att("test") {
                    Some(t) => {
                        let x = self.map[fr.node.0 as usize];
                        self.eval_bool(Some(st), n, t, Some(Item::Node(self.tree.node(x))))
                    }
                    None => Ok(true),
                }
            }
            (NS_TF, _) => match local {
                "parentFilter" | "ancestorFilter" => {
                    let c = child(
                        n,
                        NS_TF,
                        if local == "parentFilter" {
                            "parent"
                        } else {
                            "ancestor"
                        },
                    );
                    let Some(c) = c else { return Ok(false) };
                    let names = self.qnames_of(st, c, NS_TF, f)?;
                    let mut p = self.tree.node(fi.x).parent();
                    while let Some(pn) = p {
                        if let Some(nm) = pn.name() {
                            if names.iter().any(|q| xp::xq(q) == nm) {
                                return Ok(true);
                            }
                        }
                        if local == "parentFilter" {
                            break;
                        }
                        p = pn.parent();
                    }
                    Ok(false)
                }
                "siblingFilter" => {
                    let Some(var) = n
                        .att("variable")
                        .and_then(|v| xp::resolve_qname_nodefault(n, v))
                    else {
                        return Ok(false);
                    };
                    let Some(of) = self.bound_fact(st, &var) else {
                        return Ok(false);
                    };
                    Ok(self.facts[of].parent_x == fi.parent_x)
                }
                "locationFilter" => {
                    let Some(var) = n
                        .att("variable")
                        .and_then(|v| xp::resolve_qname_nodefault(n, v))
                    else {
                        return Ok(false);
                    };
                    // the location is evaluated on the candidate fact; it matches when the
                    // result contains the variable's fact(s)
                    let Some(b) = st
                        .bindings
                        .iter()
                        .rev()
                        .find(|b| b.name == var && b.kind == VKind::Fact && !b.fallback)
                    else {
                        return Ok(false);
                    };
                    let targets: Vec<u32> = b.seq.iter().map(|f| self.facts[*f].x).collect();
                    if targets.is_empty() {
                        return Ok(false);
                    }
                    let loc = n.att("location").unwrap_or(".");
                    let r = self.eval_expr(Some(st), n, loc, item())?;
                    Ok(r.iter().any(|i| matches!(i, Item::Node(x) if targets.contains(&x.idx) && std::rc::Rc::ptr_eq(&x.doc, &self.tree))))
                }
                _ => Ok(false),
            },
            (NS_UF, _) => {
                if fi.tuple {
                    return Ok(false);
                }
                match local {
                    "singleMeasure" => {
                        let Some(m) = child(n, NS_UF, "measure") else {
                            return Ok(false);
                        };
                        let names = self.qnames_of(st, m, NS_UF, f)?;
                        let Some(u) = self.unit_of(f) else {
                            return Ok(false);
                        };
                        Ok(u.denominator.is_empty()
                            && u.numerator.len() == 1
                            && names.contains(&u.numerator[0]))
                    }
                    "generalMeasures" => {
                        let Some(ui) = fi.unit else { return Ok(false) };
                        let x = self.unit_x[ui];
                        if x == xp::NONE {
                            return Ok(false);
                        }
                        self.eval_bool(
                            Some(st),
                            n,
                            n.att("test").unwrap_or("true()"),
                            Some(Item::Node(self.tree.node(x))),
                        )
                    }
                    _ => Ok(false),
                }
            }
            (NS_VF, "nil") => Ok(fi.nil),
            (NS_VF, "precision") => {
                if fi.tuple || fi.nil {
                    return Ok(false);
                }
                let min = self.eval_atomic(Some(st), n, n.att("minimum").unwrap_or("0"), item())?;
                let min = match min {
                    Some(a) => a.to_f64(),
                    None => return Ok(false),
                };
                let p = self.inferred_precision(f);
                Ok(match p {
                    None => false,
                    Some(p) => p >= min,
                })
            }
            (NS_CRF, "conceptRelation") => self.concept_relation_pred(st, n, f),
            _ => Ok(false),
        }
    }

    fn static_dim_qname_for(
        &self,
        st: &EvalState,
        n: Node<'_>,
        f: usize,
    ) -> XResult<Option<QName>> {
        let Some(d) = child(n, NS_DF, "dimension") else {
            return Ok(None);
        };
        if let Some(q) = child(d, NS_DF, "qname") {
            return Ok(xp::resolve_qname(q, &q.string_value()));
        }
        if let Some(e) = child(d, NS_DF, "qnameExpression") {
            return self.eval_qname(Some(st), e, &e.string_value(), Some(self.fact_item(f)));
        }
        Ok(None)
    }

    fn explicit_dim_filter(
        &self,
        st: &EvalState,
        n: Node<'_>,
        facts: &[usize],
        cmpl: bool,
    ) -> XResult<Vec<usize>> {
        let members: Vec<Node<'_>> = n.elements().filter(|c| c.is(NS_DF, "member")).collect();
        let static_dim = child(n, NS_DF, "dimension")
            .and_then(|d| child(d, NS_DF, "qname"))
            .is_some();
        let static_members = members
            .iter()
            .all(|m| child(*m, NS_DF, "qname").is_some() && child(*m, NS_DF, "axis").is_none());
        let mut out = Vec::new();
        for &f in facts {
            let Some(dim) = self.static_dim_qname_for(st, n, f)? else {
                continue;
            };
            let fi = &self.facts[f];
            let ok = if static_dim && static_members {
                if fi.tuple || fi.ctx.is_none() {
                    false
                } else {
                    match self.dim_value(f, &dim) {
                        None => false,
                        Some(v) => {
                            if members.is_empty() {
                                true
                            } else {
                                match v.member() {
                                    Some(m) => members.iter().any(|mm| {
                                        child(*mm, NS_DF, "qname")
                                            .and_then(|q| xp::resolve_qname(q, &q.string_value()))
                                            .as_ref()
                                            == Some(m)
                                    }),
                                    None => false,
                                }
                            }
                        }
                    }
                }
            } else if fi.tuple {
                true
            } else {
                match self.dim_value(f, &dim).and_then(|v| v.member().cloned()) {
                    None => false,
                    Some(mem) => {
                        if members.is_empty() {
                            true
                        } else {
                            let mut found = false;
                            for mm in &members {
                                let target: Option<QName> =
                                    if let Some(q) = child(*mm, NS_DF, "qname") {
                                        xp::resolve_qname(q, &q.string_value())
                                    } else if let Some(v) = child(*mm, NS_DF, "variable") {
                                        let var = xp::resolve_qname_nodefault(v, &v.string_value());
                                        var.and_then(|var| self.bound_fact(st, &var))
                                            .and_then(|of| self.dim_value(of, &dim))
                                            .and_then(|v| v.member().cloned())
                                    } else if let Some(e) = child(*mm, NS_DF, "qnameExpression") {
                                        self.eval_qname(
                                            Some(st),
                                            e,
                                            &e.string_value(),
                                            Some(self.fact_item(f)),
                                        )?
                                    } else {
                                        None
                                    };
                                let Some(target) = target else { continue };
                                let axis = child(*mm, NS_DF, "axis")
                                    .map(|a| a.string_value().trim().to_string());
                                let linkrole = child(*mm, NS_DF, "linkrole")
                                    .map(|a| a.string_value().trim().to_string());
                                let arcrole = child(*mm, NS_DF, "arcrole")
                                    .map(|a| a.string_value().trim().to_string());
                                if (axis.is_none()
                                    || axis
                                        .as_deref()
                                        .map(|a| a.ends_with("-self"))
                                        .unwrap_or(false))
                                    && target == mem
                                {
                                    found = true;
                                    break;
                                }
                                if let (Some(axis), Some(lr), Some(ar)) =
                                    (&axis, &linkrole, &arcrole)
                                {
                                    if self.is_related(&target, axis, &mem, lr, ar) {
                                        found = true;
                                        break;
                                    }
                                }
                            }
                            found
                        }
                    }
                }
            };
            if ok != cmpl {
                out.push(f);
            }
        }
        Ok(out)
    }

    pub fn is_related(
        &self,
        from: &QName,
        axis: &str,
        to: &QName,
        linkrole: &str,
        arcrole: &str,
    ) -> bool {
        let descend = axis.starts_with("descendant");
        let mut frontier = vec![from.clone()];
        let mut seen: BTreeSet<QName> = BTreeSet::new();
        while let Some(c) = frontier.pop() {
            if !seen.insert(c.clone()) {
                continue;
            }
            let ep = Endpoint::Concept(c.clone());
            for (_, r) in self.dts.from_rels(&ep, arcrole, Some(linkrole)) {
                if let Endpoint::Concept(t) = &r.to {
                    if t == to {
                        return true;
                    }
                    if descend {
                        frontier.push(t.clone());
                    }
                }
            }
        }
        false
    }

    pub fn identifier_x(&self, f: usize) -> Option<u32> {
        let ci = self.facts[f].ctx?;
        let cx = self.ctx_x[ci];
        if cx == xp::NONE {
            return None;
        }
        let c = self.tree.node(cx);
        let ent = c.children().find(|e| e.local_name().as_ref() == "entity")?;
        let id = ent
            .children()
            .find(|e| e.local_name().as_ref() == "identifier")?;
        Some(id.idx)
    }

    pub fn period_x(&self, f: usize) -> Option<u32> {
        let ci = self.facts[f].ctx?;
        let cx = self.ctx_x[ci];
        if cx == xp::NONE {
            return None;
        }
        let c = self.tree.node(cx);
        c.children()
            .find(|e| e.local_name().as_ref() == "period")
            .map(|p| p.idx)
    }

    fn eval_filter_datetime(
        &self,
        st: &EvalState,
        n: Node<'_>,
        f: usize,
        end: bool,
    ) -> XResult<Option<crossfoot_core::datetime::XDateTime>> {
        let d = self.eval_atomic(
            Some(st),
            n,
            n.att("date").unwrap_or("()"),
            Some(self.fact_item(f)),
        )?;
        let Some(d) = d else { return Ok(None) };
        let time = match n.att("time") {
            Some(t) => self.eval_atomic(Some(st), n, t, Some(self.fact_item(f)))?,
            None => None,
        };
        let ds = d.to_string_owned();
        let s = match (&d, time) {
            (Atomic::DateTime(_, at), None) if *at == crossfoot_xpath::xdm::atomic::AT::Date => {
                ds.clone()
            }
            (_, Some(t)) => {
                let date = ds.split('T').next().unwrap_or(&ds).to_string();
                format!("{}T{}", date, t.to_string_owned())
            }
            _ => ds.clone(),
        };
        Ok(crossfoot_core::datetime::XDateTime::parse(&s, end))
    }

    pub fn inferred_precision(&self, f: usize) -> Option<f64> {
        let fact = self.fact_of(f);
        match (fact.precision, fact.decimals) {
            (Some(crossfoot_core::Decimals::Inf), _) => Some(f64::INFINITY),
            (Some(crossfoot_core::Decimals::N(p)), _) => Some(p as f64),
            (None, Some(crossfoot_core::Decimals::Inf)) => Some(f64::INFINITY),
            (None, Some(crossfoot_core::Decimals::N(d))) => {
                let v: f64 = fact
                    .value
                    .as_deref()
                    .unwrap_or("0")
                    .trim()
                    .parse()
                    .unwrap_or(0.0);
                if v == 0.0 {
                    Some(0.0)
                } else {
                    let p = v.abs().log10().floor() as i64 + 1 + d as i64;
                    Some(p.max(0) as f64)
                }
            }
            _ => None,
        }
    }

    pub fn fact_of(&self, f: usize) -> &'a crossfoot_core::Fact {
        &self.inst.facts[self.facts[f].fid]
    }
}

pub fn regex_search(pattern: &str, s: &str) -> bool {
    match regex::Regex::new(pattern) {
        Ok(r) => r.is_match(s),
        Err(_) => false,
    }
}

fn atomic_eq_lex(want: &Atomic, lex: &str, ctx: Node<'_>) -> bool {
    match want {
        Atomic::QName(q) => xp::resolve_qname(ctx, lex)
            .map(|x| xp::xq(&x) == *q)
            .unwrap_or(false),
        Atomic::Decimal(_) | Atomic::Integer(..) | Atomic::Double(_) | Atomic::Float(_) => lex
            .trim()
            .parse::<f64>()
            .map(|v| v == want.to_f64())
            .unwrap_or(false),
        Atomic::Boolean(b) => matches!(
            (lex.trim(), b),
            ("true" | "1", true) | ("false" | "0", false)
        ),
        _ => want.to_string_owned().trim() == lex.trim(),
    }
}

#[allow(dead_code)]
fn unused(_: XError) {}
