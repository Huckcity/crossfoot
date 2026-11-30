//! Formula filters used by table filters and aspect node filters (concept, period, entity,
//! unit, dimension, aspect cover, boolean). A local implementation: the formula crate's
//! filter engine is private (see Proposals).

use crossfoot_core::{Node, QName, ResourceId};
use crossfoot_xpath::xdm::atomic::Atomic;

use crate::aspects::{AVal, FactInfo};
use crate::render::Renderer;
use crate::xp;

const CF: &str = "http://xbrl.org/2008/filter/concept";
const PF: &str = "http://xbrl.org/2008/filter/period";
const EF: &str = "http://xbrl.org/2008/filter/entity";
const UF: &str = "http://xbrl.org/2008/filter/unit";
const DF: &str = "http://xbrl.org/2008/filter/dimension";
const ACF: &str = "http://xbrl.org/2010/filter/aspect-cover";
const BF: &str = "http://xbrl.org/2008/filter/boolean";
const XBRLI: &str = "http://www.xbrl.org/2003/instance";

fn qnames(r: &Renderer<'_>, n: Node<'_>, wrapper: &str, ns: &str) -> Vec<QName> {
    let mut out = Vec::new();
    for w in n.elements_named(ns, wrapper) {
        for c in w.elements() {
            match c.local() {
                "qname" => {
                    if let Some(q) = c.resolve_qname(c.string_value().trim(), true) {
                        out.push(q);
                    }
                }
                "qnameExpression" => {
                    if let Ok(s) = r.env.eval(c, &c.string_value(), &[], None) {
                        for a in xp::atomics(&s) {
                            if let Atomic::QName(q) = a {
                                out.push(xp::cq(&q));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The context sub-element of a fact as an XPath item.
fn ctx_item(
    r: &Renderer<'_>,
    f: &FactInfo,
    local: &str,
) -> Option<crossfoot_xpath::xdm::item::Item> {
    let inst = r.inst?;
    let fact = inst.fact(f.id);
    let c = inst.context_of(fact)?;
    let cn = inst.node(c.node?);
    let target = match local {
        "period" => cn.first_element_named(XBRLI, "period")?,
        "identifier" => cn
            .first_element_named(XBRLI, "entity")?
            .first_element_named(XBRLI, "identifier")?,
        _ => cn,
    };
    let tree = r.env.inst.as_ref()?;
    if c.node?.doc != 0 {
        return None;
    }
    tree.item(target.id)
}

fn test(r: &Renderer<'_>, n: Node<'_>, item: Option<crossfoot_xpath::xdm::item::Item>) -> bool {
    let Some(expr) = n.att("test") else {
        return true;
    };
    let Some(item) = item else { return false };
    match r.env.eval(n, expr, &[], Some(item)) {
        Ok(s) => xp::ebv(&s),
        Err(_) => false,
    }
}

fn date_attr(
    r: &Renderer<'_>,
    n: Node<'_>,
    end: bool,
) -> Option<crossfoot_core::datetime::XDateTime> {
    let d = n.att("date")?;
    let s = r.env.eval(n, d, &[], None).ok()?;
    let a = xp::single_atomic(&s)?;
    crossfoot_core::datetime::XDateTime::parse(&a.to_string_owned(), end)
}

pub fn matches(r: &Renderer<'_>, filter: ResourceId, f: &FactInfo) -> bool {
    let n = r.dts.resource_node(filter);
    let ns = n.ns();
    let local = n.local();
    match (ns, local) {
        (CF, "conceptName") => qnames(r, n, "concept", CF).contains(&f.concept),
        (CF, "conceptPeriodType") => {
            let want = n.att("periodType").unwrap_or("").trim();
            let pt = r.dts.concept(&f.concept).and_then(|c| c.period_type);
            matches!(
                (want, pt),
                ("instant", Some(crossfoot_core::PeriodType::Instant))
                    | ("duration", Some(crossfoot_core::PeriodType::Duration))
            )
        }
        (CF, "conceptBalance") => {
            let want = n.att("balance").unwrap_or("").trim();
            let b = r.dts.concept(&f.concept).and_then(|c| c.balance);
            match want {
                "debit" => b == Some(crossfoot_core::Balance::Debit),
                "credit" => b == Some(crossfoot_core::Balance::Credit),
                "none" => b.is_none(),
                _ => false,
            }
        }
        (PF, "period") => test(r, n, ctx_item(r, f, "period")),
        (PF, "forever") => matches!(f.period, Some(crossfoot_core::Period::Forever)),
        (PF, "periodStart") | (PF, "periodEnd") | (PF, "periodInstant") => {
            let end = local != "periodStart";
            let Some(want) = date_attr(r, n, end) else {
                return false;
            };
            match (&f.period, local) {
                (Some(crossfoot_core::Period::Duration { start, .. }), "periodStart") => {
                    start.secs == want.secs
                }
                (Some(crossfoot_core::Period::Duration { end, .. }), "periodEnd") => {
                    end.secs == want.secs
                }
                (Some(crossfoot_core::Period::Instant(i)), "periodInstant") => i.secs == want.secs,
                _ => false,
            }
        }
        (EF, "identifier") => test(r, n, ctx_item(r, f, "identifier")),
        (EF, "specificScheme") | (EF, "specificIdentifier") => {
            let Some((scheme, id)) = &f.entity else {
                return false;
            };
            let ev = |att: &str| -> Option<String> {
                let e = n.att(att)?;
                let s = r.env.eval(n, e, &[], None).ok()?;
                xp::single_atomic(&s).map(|a| a.to_string_owned())
            };
            let sch_ok = ev("scheme").map(|s| s == *scheme).unwrap_or(true);
            if local == "specificScheme" {
                sch_ok
            } else {
                sch_ok && ev("value").map(|v| v == *id).unwrap_or(true)
            }
        }
        (UF, "singleMeasure") => {
            let want = qnames(r, n, "measure", UF);
            match &f.unit {
                Some((num, den)) => den.is_empty() && num.len() == 1 && want.contains(&num[0]),
                None => false,
            }
        }
        (UF, "generalMeasures") => {
            let item = (|| {
                let inst = r.inst?;
                let fact = inst.fact(f.id);
                let u = inst.unit_of(fact)?;
                let un = u.node?;
                if un.doc != 0 {
                    return None;
                }
                r.env.inst.as_ref()?.item(un.node)
            })();
            test(r, n, item)
        }
        (DF, "explicitDimension") => {
            let dims = qnames(r, n, "dimension", DF);
            let Some(dim) = dims.first() else {
                return false;
            };
            let is_explicit = r
                .dts
                .concept(dim)
                .map(|c| {
                    c.kind == crossfoot_core::ConceptKind::Dimension && c.typed_domain.is_none()
                })
                .unwrap_or(false);
            if !is_explicit {
                r.late.borrow_mut().push(crossfoot_core::Diagnostic::error(
                    "xfie:invalidExplicitDimensionQName",
                    format!("{} is not an explicit dimension", dim),
                ));
                return false;
            }
            let got = f.value(&crate::aspects::Aspect::Dim(dim.clone()), &r.defaults);
            let AVal::QName(member) = got else {
                return false;
            };
            let members: Vec<Node<'_>> = n.elements_named(DF, "member").collect();
            if members.is_empty() {
                return true;
            }
            for m in members {
                let mut qs = Vec::new();
                for c in m.elements() {
                    match c.local() {
                        "qname" => {
                            if let Some(q) = c.resolve_qname(c.string_value().trim(), true) {
                                qs.push(q);
                            }
                        }
                        "qnameExpression" => {
                            if let Ok(s) = r.env.eval(c, &c.string_value(), &[], None) {
                                for a in xp::atomics(&s) {
                                    if let Atomic::QName(q) = a {
                                        qs.push(xp::cq(&q));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                let axis = m
                    .first_element_named(DF, "axis")
                    .map(|a| a.string_value().trim().to_string());
                let linkrole = m
                    .first_element_named(DF, "linkrole")
                    .map(|a| a.string_value().trim().to_string());
                for q in &qs {
                    match axis.as_deref() {
                        None => {
                            if *q == member {
                                return true;
                            }
                        }
                        Some(ax) => {
                            if (ax.ends_with("-or-self")) && *q == member {
                                return true;
                            }
                            if descends(r, q, &member, linkrole.as_deref(), ax.starts_with("child"))
                            {
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
        (DF, "typedDimension") => {
            let dims = qnames(r, n, "dimension", DF);
            let Some(dim) = dims.first() else {
                return false;
            };
            let is_typed = r
                .dts
                .concept(dim)
                .map(|c| {
                    c.kind == crossfoot_core::ConceptKind::Dimension && c.typed_domain.is_some()
                })
                .unwrap_or(false);
            if !is_typed {
                r.late.borrow_mut().push(crossfoot_core::Diagnostic::error(
                    "xfie:invalidTypedDimensionQName",
                    format!("{} is not a typed dimension", dim),
                ));
                return false;
            }
            if !f.dims.contains_key(dim) {
                return false;
            }
            if n.att("test").is_none() {
                return true;
            }
            let item = (|| {
                let inst = r.inst?;
                let fact = inst.fact(f.id);
                let c = inst.context_of(fact)?;
                for d in &c.dims {
                    if let crossfoot_core::DimValue::Typed {
                        dimension, value, ..
                    } = d
                    {
                        if dimension == dim && value.doc == 0 {
                            return r.env.inst.as_ref()?.item(value.node);
                        }
                    }
                }
                None
            })();
            test(r, n, item)
        }
        (ACF, _) => true,
        (BF, "andFilter") | (BF, "orFilter") => {
            let is_and = local == "andFilter";
            let mut any = false;
            for id in
                crate::defn::out_rels(r.dts, filter, "http://xbrl.org/arcrole/2008/boolean-filter")
            {
                let Some(to) = crate::defn::res_of(&r.dts.rel(id).to) else {
                    continue;
                };
                let compl = matches!(
                    r.dts.arc_node(id).att("complement").map(|s| s.trim()),
                    Some("true") | Some("1")
                );
                let m = matches(r, to, f) != compl;
                if is_and && !m {
                    return false;
                }
                any |= m;
            }
            is_and || any
        }
        _ => true,
    }
}

fn descends(
    r: &Renderer<'_>,
    from: &QName,
    target: &QName,
    linkrole: Option<&str>,
    child_only: bool,
) -> bool {
    let mut stack = vec![(from.clone(), 0usize)];
    let mut seen = 0;
    while let Some((q, d)) = stack.pop() {
        seen += 1;
        if seen > 10000 {
            return false;
        }
        let ep = crossfoot_core::Endpoint::Concept(q.clone());
        for (_, rel) in r
            .dts
            .from_rels(&ep, crossfoot_core::arcrole::DOMAIN_MEMBER, linkrole)
        {
            if let crossfoot_core::Endpoint::Concept(t) = &rel.to {
                if t == target {
                    return true;
                }
                if !child_only && d < 32 {
                    stack.push((t.clone(), d + 1));
                }
            }
        }
        if d == 0 {
            for (_, rel) in
                r.dts
                    .from_rels(&ep, crossfoot_core::arcrole::DIMENSION_DOMAIN, linkrole)
            {
                if let crossfoot_core::Endpoint::Concept(t) = &rel.to {
                    if t == target {
                        return true;
                    }
                    if !child_only {
                        stack.push((t.clone(), d + 1));
                    }
                }
            }
        }
    }
    false
}
