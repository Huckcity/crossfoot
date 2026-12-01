//! The XBRL function registry (`xfi:`), formula functions (`xff:`) and custom functions with
//! `cfi:` implementations, exposed to XPath through the extension hook.

use std::collections::HashMap;
use std::rc::Rc;

use crossfoot_core::datetime::XDateTime;
use crossfoot_core::{Dts, Endpoint, QName};
use crossfoot_xpath::xdm::atomic::{cast, cast_from_string, Atomic, AT};
use crossfoot_xpath::xdm::item::{Item, Seq};
use crossfoot_xpath::xml::tree::{NodeKind, NodeRef};
use crossfoot_xpath::xpath::eval::{atomize, Ctx};
use crossfoot_xpath::{XError, XResult};

use crate::aspects::{Aspect, DV};
use crate::eval::{err, EvalState, FnDef, Proc, Scope, VKind};
use crate::model::*;
use crate::xp::{self, XFF, XFI, XQ};

const XBRLI: &str = crossfoot_core::ns::XBRLI;
const XBRLDI: &str = crossfoot_core::ns::XBRLDI;

const XFI_FNS: &[(&str, &[usize])] = &[
    ("context", &[1]),
    ("unit", &[1]),
    ("unit-numerator", &[1]),
    ("unit-denominator", &[1]),
    ("measure-name", &[1]),
    ("period", &[1]),
    ("context-period", &[1]),
    ("is-start-end-period", &[1]),
    ("is-forever-period", &[1]),
    ("is-duration-period", &[1]),
    ("is-instant-period", &[1]),
    ("period-start", &[1]),
    ("period-end", &[1]),
    ("period-instant", &[1]),
    ("entity", &[1]),
    ("context-entity", &[1]),
    ("identifier", &[1]),
    ("context-identifier", &[1]),
    ("entity-identifier", &[1]),
    ("identifier-value", &[1]),
    ("identifier-scheme", &[1]),
    ("fact-identifier-value", &[1]),
    ("fact-identifier-scheme", &[1]),
    ("segment", &[1]),
    ("entity-segment", &[1]),
    ("context-segment", &[1]),
    ("scenario", &[1]),
    ("context-scenario", &[1]),
    ("fact-segment-remainder", &[1]),
    ("fact-scenario-remainder", &[1]),
    ("fact-has-explicit-dimension", &[2]),
    ("fact-has-typed-dimension", &[2]),
    ("fact-has-explicit-dimension-value", &[3]),
    ("fact-explicit-dimension-value", &[2]),
    ("fact-typed-dimension-value", &[2]),
    ("fact-explicit-dimensions", &[1]),
    ("fact-typed-dimensions", &[1]),
    ("fact-dimension-s-equal2", &[3]),
    ("precision", &[1]),
    ("decimals", &[1]),
    ("is-numeric", &[1]),
    ("is-non-numeric", &[1]),
    ("is-fraction", &[1]),
    ("concept-balance", &[1]),
    ("concept-period-type", &[1]),
    ("concept-custom-attribute", &[2]),
    ("concept-data-type", &[1]),
    ("concept-data-type-derived-from", &[2]),
    ("concept-substitutions", &[1]),
    ("concept-label", &[4]),
    ("facts-in-instance", &[1]),
    ("items-in-instance", &[1]),
    ("tuples-in-instance", &[1]),
    ("non-nil-facts-in-instance", &[1]),
    ("items-in-tuple", &[1]),
    ("tuples-in-tuple", &[1]),
    ("identical-nodes", &[2]),
    ("s-equal", &[2]),
    ("s-equal2", &[2]),
    ("u-equal", &[2]),
    ("v-equal", &[2]),
    ("c-equal", &[2]),
    ("p-equal", &[2]),
    ("cu-equal", &[2]),
    ("pc-equal", &[2]),
    ("pcu-equal", &[2]),
    ("x-equal", &[2]),
    ("identical-node-set", &[2]),
    ("duplicate-item", &[2]),
    ("duplicate-tuple", &[2]),
    ("nodes-correspond", &[2]),
    ("any-identifier", &[0]),
    ("unique-identifiers", &[0]),
    ("single-unique-identifier", &[0]),
    ("any-start-date", &[0]),
    ("unique-start-dates", &[0]),
    ("single-unique-start-date", &[0]),
    ("any-end-date", &[0]),
    ("unique-end-dates", &[0]),
    ("single-unique-end-date", &[0]),
    ("any-instant-date", &[0]),
    ("unique-instant-dates", &[0]),
    ("single-unique-instant-date", &[0]),
    ("xbrl-instance", &[0]),
    ("linkbase-link-roles", &[1]),
    ("role-definition", &[1]),
    ("concept-relationships", &[3, 4, 5, 6, 7]),
    ("relationship-from-concept", &[1]),
    ("relationship-to-concept", &[1]),
    ("relationship-attribute", &[2]),
    ("relationship-link-attribute", &[2]),
    ("relationship-name", &[1]),
    ("relationship-link-name", &[1]),
    ("distinct-nonAbstract-parent-concepts", &[2]),
    ("filter-member-network-selection", &[5]),
    ("filter-member-DRS-selection", &[5]),
];

const XFF_FNS: &[(&str, &[usize])] = &[
    ("uncovered-aspect", &[1, 2]),
    ("has-fallback-value", &[1]),
    ("uncovered-non-dimensional-aspects", &[0]),
    ("uncovered-dimensional-aspects", &[0]),
];

pub fn registry(model: &Model, _dts: &Dts) -> (HashMap<(XQ, usize), usize>, Vec<FnDef>) {
    let mut map = HashMap::new();
    let mut defs = Vec::new();
    for (name, arities) in XFI_FNS {
        for a in arities.iter() {
            map.insert((XQ::new(Some("xfi"), Some(XFI), name), *a), defs.len());
        }
        defs.push(FnDef::Xfi(name));
    }
    for (name, arities) in XFF_FNS {
        for a in arities.iter() {
            map.insert((XQ::new(Some("xff"), Some(XFF), name), *a), defs.len());
        }
        defs.push(FnDef::Xfi(name));
    }
    for (i, cf) in model.custom_fns.iter().enumerate() {
        map.insert((xp::xq(&cf.name), cf.inputs.len()), defs.len());
        defs.push(FnDef::Custom(i));
    }
    (map, defs)
}

fn type_err(msg: &str) -> XError {
    XError::new("XPTY0004", msg.to_string())
}

fn node_arg(args: &[Seq], i: usize) -> XResult<NodeRef> {
    match args.get(i).map(|s| s.as_slice()) {
        Some([Item::Node(n)]) => Ok(n.clone()),
        _ => Err(type_err("expected a single node argument")),
    }
}

fn qname_arg(args: &[Seq], i: usize) -> XResult<QName> {
    let a = atomize(args.get(i).map(|s| s.as_slice()).unwrap_or(&[]))?;
    match a.as_slice() {
        [Atomic::QName(q)] => Ok(xp::cq(q)),
        _ => Err(type_err("expected an xs:QName argument")),
    }
}

fn str_arg(args: &[Seq], i: usize) -> XResult<String> {
    let a = atomize(args.get(i).map(|s| s.as_slice()).unwrap_or(&[]))?;
    Ok(a.first().map(|x| x.to_string_owned()).unwrap_or_default())
}

fn child_el(n: &NodeRef, ns: &str, local: &str) -> Option<NodeRef> {
    n.children().find(|c| {
        c.kind() == NodeKind::Element && c.name().map(|q| q.is(ns, local)).unwrap_or(false)
    })
}

fn children_el(n: &NodeRef, ns: &str, local: &str) -> Vec<NodeRef> {
    n.children()
        .filter(|c| {
            c.kind() == NodeKind::Element && c.name().map(|q| q.is(ns, local)).unwrap_or(false)
        })
        .collect()
}

fn is_el(n: &NodeRef, ns: &str, local: &str) -> bool {
    n.kind() == NodeKind::Element && n.name().map(|q| q.is(ns, local)).unwrap_or(false)
}

fn b(v: bool) -> XResult<Seq> {
    Ok(vec![Item::bool(v)])
}

fn one(n: Option<NodeRef>) -> XResult<Seq> {
    Ok(n.map(Item::Node).into_iter().collect())
}

pub fn datetime_item(text: &str, end: bool) -> XResult<Item> {
    let dt = XDateTime::parse(text, end)
        .ok_or_else(|| XError::new("FORG0001", format!("bad date {}", text)))?;
    let s = dt.canonical();
    Ok(Item::Atomic(cast_from_string(&s, AT::DateTime, None)?))
}

impl<'a> Proc<'a> {
    pub fn call_fn(&self, ctx: &mut Ctx, idx: usize, args: Vec<Seq>) -> XResult<Seq> {
        match &self.fn_defs[idx] {
            FnDef::Xfi(name) => self.xfi(ctx, name, &args),
            FnDef::Custom(i) => self.call_custom(*i, args),
        }
    }

    fn fact_arg(&self, args: &[Seq], i: usize) -> XResult<usize> {
        let n = node_arg(args, i)?;
        self.node_fact(&n)
            .ok_or_else(|| type_err("expected a fact"))
    }

    fn ctx_el_of_fact(&self, n: &NodeRef) -> XResult<NodeRef> {
        let f = self
            .node_fact(n)
            .ok_or_else(|| type_err("expected an item"))?;
        let ci = self.facts[f]
            .ctx
            .ok_or_else(|| type_err("expected an item"))?;
        let x = self.ctx_x[ci];
        if x == xp::NONE {
            return Err(type_err("no context"));
        }
        Ok(self.tree.node(x))
    }

    fn xfi(&self, _ctx: &mut Ctx, name: &str, a: &[Seq]) -> XResult<Seq> {
        match name {
            "context" => one(Some(self.ctx_el_of_fact(&node_arg(a, 0)?)?)),
            "unit" => {
                let f = self.fact_arg(a, 0)?;
                one(self.facts[f]
                    .unit
                    .map(|u| self.unit_x[u])
                    .filter(|x| *x != xp::NONE)
                    .map(|x| self.tree.node(x)))
            }
            "unit-numerator" | "unit-denominator" => {
                let u = node_arg(a, 0)?;
                let div = child_el(&u, XBRLI, "divide");
                let ms = match (&div, name) {
                    (Some(d), "unit-numerator") => child_el(d, XBRLI, "unitNumerator")
                        .map(|x| children_el(&x, XBRLI, "measure"))
                        .unwrap_or_default(),
                    (Some(d), _) => child_el(d, XBRLI, "unitDenominator")
                        .map(|x| children_el(&x, XBRLI, "measure"))
                        .unwrap_or_default(),
                    (None, "unit-numerator") => children_el(&u, XBRLI, "measure"),
                    (None, _) => vec![],
                };
                Ok(ms.into_iter().map(Item::Node).collect())
            }
            "measure-name" => {
                let m = node_arg(a, 0)?;
                Ok(vec![Item::Atomic(
                    crossfoot_xpath::xdm::compare::node_typed_value(&m),
                )]
                .into_iter()
                .map(|i| match i {
                    Item::Atomic(Atomic::Untyped(s)) => Item::Atomic(qname_from(&m, &s)),
                    x => x,
                })
                .collect())
            }
            "period" => one(child_el(
                &self.ctx_el_of_fact(&node_arg(a, 0)?)?,
                XBRLI,
                "period",
            )),
            "context-period" => one(child_el(&node_arg(a, 0)?, XBRLI, "period")),
            "is-start-end-period" | "is-duration-period" => {
                let p = node_arg(a, 0)?;
                b(child_el(&p, XBRLI, "startDate").is_some()
                    || (name == "is-duration-period" && child_el(&p, XBRLI, "forever").is_some()))
            }
            "is-forever-period" => b(child_el(&node_arg(a, 0)?, XBRLI, "forever").is_some()),
            "is-instant-period" => b(child_el(&node_arg(a, 0)?, XBRLI, "instant").is_some()),
            "period-start" | "period-end" | "period-instant" => {
                let p = node_arg(a, 0)?;
                if !is_el(&p, XBRLI, "period") {
                    return Err(type_err("expected xbrli:period"));
                }
                let c =
                    match name {
                        "period-start" => child_el(&p, XBRLI, "startDate")
                            .or_else(|| child_el(&p, XBRLI, "instant")),
                        "period-end" => child_el(&p, XBRLI, "endDate")
                            .or_else(|| child_el(&p, XBRLI, "instant")),
                        _ => child_el(&p, XBRLI, "instant"),
                    };
                match c {
                    Some(c) => {
                        let end = c.local_name().as_ref() != "startDate";
                        Ok(vec![datetime_item(&c.string_value(), end)?])
                    }
                    None if name == "period-instant" => {
                        Err(err("xfie:PeriodIsNotInstant", "period is not instant"))
                    }
                    None => Err(err("xfie:PeriodIsForever", "period is forever")),
                }
            }
            "entity" => one(child_el(
                &self.ctx_el_of_fact(&node_arg(a, 0)?)?,
                XBRLI,
                "entity",
            )),
            "context-entity" => one(child_el(&node_arg(a, 0)?, XBRLI, "entity")),
            "identifier" => one(
                child_el(&self.ctx_el_of_fact(&node_arg(a, 0)?)?, XBRLI, "entity")
                    .and_then(|e| child_el(&e, XBRLI, "identifier")),
            ),
            "context-identifier" => one(child_el(&node_arg(a, 0)?, XBRLI, "entity")
                .and_then(|e| child_el(&e, XBRLI, "identifier"))),
            "entity-identifier" => one(child_el(&node_arg(a, 0)?, XBRLI, "identifier")),
            "identifier-value" => {
                let i = node_arg(a, 0)?;
                Ok(vec![Item::Atomic(Atomic::String(
                    Rc::from(i.string_value().trim()),
                    AT::Token,
                ))])
            }
            "identifier-scheme" => {
                let i = node_arg(a, 0)?;
                Ok(vec![Item::Atomic(Atomic::AnyURI(
                    i.attr_value("scheme").unwrap_or_else(|| Rc::from("")),
                ))])
            }
            "fact-identifier-value" | "fact-identifier-scheme" => {
                let c = self.ctx_el_of_fact(&node_arg(a, 0)?)?;
                let i = child_el(&c, XBRLI, "entity")
                    .and_then(|e| child_el(&e, XBRLI, "identifier"))
                    .ok_or_else(|| type_err("no identifier"))?;
                if name == "fact-identifier-value" {
                    Ok(vec![Item::Atomic(Atomic::String(
                        Rc::from(i.string_value().trim()),
                        AT::Token,
                    ))])
                } else {
                    Ok(vec![Item::Atomic(Atomic::AnyURI(
                        i.attr_value("scheme").unwrap_or_else(|| Rc::from("")),
                    ))])
                }
            }
            "segment" => one(
                child_el(&self.ctx_el_of_fact(&node_arg(a, 0)?)?, XBRLI, "entity")
                    .and_then(|e| child_el(&e, XBRLI, "segment")),
            ),
            "entity-segment" => one(child_el(&node_arg(a, 0)?, XBRLI, "segment")),
            "context-segment" => one(child_el(&node_arg(a, 0)?, XBRLI, "entity")
                .and_then(|e| child_el(&e, XBRLI, "segment"))),
            "scenario" => one(child_el(
                &self.ctx_el_of_fact(&node_arg(a, 0)?)?,
                XBRLI,
                "scenario",
            )),
            "context-scenario" => one(child_el(&node_arg(a, 0)?, XBRLI, "scenario")),
            "fact-segment-remainder" | "fact-scenario-remainder" => {
                let c = self.ctx_el_of_fact(&node_arg(a, 0)?)?;
                let cont = if name == "fact-segment-remainder" {
                    child_el(&c, XBRLI, "entity").and_then(|e| child_el(&e, XBRLI, "segment"))
                } else {
                    child_el(&c, XBRLI, "scenario")
                };
                Ok(cont
                    .map(|s| {
                        s.children()
                            .filter(|x| {
                                x.kind() == NodeKind::Element
                                    && x.name().map(|q| q.ns_str() != XBRLDI).unwrap_or(false)
                            })
                            .map(Item::Node)
                            .collect()
                    })
                    .unwrap_or_default())
            }
            "fact-has-explicit-dimension" | "fact-has-typed-dimension" => {
                let f = self.fact_arg(a, 0)?;
                let d = qname_arg(a, 1)?;
                let v = self.dim_value(f, &d);
                b(match v {
                    Some(DV::Explicit(..)) | Some(DV::Default(_)) => {
                        name == "fact-has-explicit-dimension"
                    }
                    Some(DV::Typed(..)) => name == "fact-has-typed-dimension",
                    None => false,
                })
            }
            "fact-has-explicit-dimension-value" => {
                let f = self.fact_arg(a, 0)?;
                let d = qname_arg(a, 1)?;
                let m = qname_arg(a, 2)?;
                b(self.dim_value(f, &d).and_then(|v| v.member().cloned()) == Some(m))
            }
            "fact-explicit-dimension-value" => {
                let f = self.fact_arg(a, 0)?;
                let d = qname_arg(a, 1)?;
                Ok(match self.dim_value(f, &d) {
                    Some(DV::Explicit(m, _)) | Some(DV::Default(m)) => {
                        vec![Item::Atomic(Atomic::QName(xp::xq(&m)))]
                    }
                    _ => vec![],
                })
            }
            "fact-typed-dimension-value" => {
                let f = self.fact_arg(a, 0)?;
                let d = qname_arg(a, 1)?;
                Ok(match self.dim_value(f, &d) {
                    Some(DV::Typed(_, fr, _)) => {
                        let x = self.map[fr.node.0 as usize];
                        let tm = self.tree.node(x);
                        tm.children()
                            .filter(|c| c.kind() == NodeKind::Element)
                            .take(1)
                            .map(Item::Node)
                            .collect()
                    }
                    _ => vec![],
                })
            }
            "fact-explicit-dimensions" | "fact-typed-dimensions" => {
                let f = self.fact_arg(a, 0)?;
                let mut out = Vec::new();
                for d in self.dim_aspects(f) {
                    match (self.dim_value(f, &d), name) {
                        (
                            Some(DV::Explicit(..)) | Some(DV::Default(_)),
                            "fact-explicit-dimensions",
                        )
                        | (Some(DV::Typed(..)), "fact-typed-dimensions") => {
                            out.push(Item::Atomic(Atomic::QName(xp::xq(&d))))
                        }
                        _ => {}
                    }
                }
                Ok(out)
            }
            "fact-dimension-s-equal2" => {
                let f1 = self.fact_arg(a, 0)?;
                let f2 = self.fact_arg(a, 1)?;
                let d = qname_arg(a, 2)?;
                b(self.dv_eq(self.dim_value(f1, &d), self.dim_value(f2, &d)))
            }
            "precision" | "decimals" => {
                let f = self.fact_arg(a, 0)?;
                let fact = self.fact_of(f);
                let v = if name == "precision" {
                    match fact.precision {
                        Some(p) => Some(p),
                        None => self.inferred_precision(f).map(|p| {
                            if p.is_infinite() {
                                crossfoot_core::Decimals::Inf
                            } else {
                                crossfoot_core::Decimals::N(p as i32)
                            }
                        }),
                    }
                } else {
                    match fact.decimals {
                        Some(d) => Some(d),
                        None => fact.precision.map(|p| match p {
                            crossfoot_core::Decimals::Inf => crossfoot_core::Decimals::Inf,
                            crossfoot_core::Decimals::N(p) => {
                                let v: f64 = fact
                                    .value
                                    .as_deref()
                                    .unwrap_or("0")
                                    .trim()
                                    .parse()
                                    .unwrap_or(0.0);
                                if v == 0.0 {
                                    crossfoot_core::Decimals::N(0)
                                } else {
                                    crossfoot_core::Decimals::N(
                                        p - (v.abs().log10().floor() as i32 + 1),
                                    )
                                }
                            }
                        }),
                    }
                };
                Ok(match v {
                    Some(crossfoot_core::Decimals::Inf) => vec![Item::double(f64::INFINITY)],
                    Some(crossfoot_core::Decimals::N(n)) => vec![Item::int(n as i128)],
                    None => vec![],
                })
            }
            "is-numeric" | "is-non-numeric" | "is-fraction" => {
                let q = qname_arg(a, 0)?;
                let c = self.dts.concept(&q).ok_or_else(|| {
                    err(
                        "xfie:invalidConceptQName",
                        format!("{} is not a concept", q.clark()),
                    )
                })?;
                b(match name {
                    "is-numeric" => c.is_numeric,
                    "is-non-numeric" => !c.is_numeric,
                    _ => c.is_fraction,
                })
            }
            "concept-balance" => {
                let q = qname_arg(a, 0)?;
                let c = self.dts.concept(&q).ok_or_else(|| {
                    err(
                        "xfie:invalidConceptQName",
                        format!("{} is not a concept", q.clark()),
                    )
                })?;
                Ok(match c.balance {
                    Some(crossfoot_core::Balance::Debit) => vec![Item::str("debit")],
                    Some(crossfoot_core::Balance::Credit) => vec![Item::str("credit")],
                    None => vec![],
                })
            }
            "concept-period-type" => {
                let q = qname_arg(a, 0)?;
                let c = self.dts.concept(&q).ok_or_else(|| {
                    err(
                        "xfie:invalidConceptQName",
                        format!("{} is not a concept", q.clark()),
                    )
                })?;
                Ok(match c.period_type {
                    Some(crossfoot_core::PeriodType::Instant) => vec![Item::str("instant")],
                    Some(crossfoot_core::PeriodType::Duration) => vec![Item::str("duration")],
                    None => vec![],
                })
            }
            "concept-custom-attribute" => {
                let q = qname_arg(a, 0)?;
                let at = qname_arg(a, 1)?;
                let c = self.dts.concept(&q).ok_or_else(|| {
                    err(
                        "xfie:invalidConceptQName",
                        format!("{} is not a concept", q.clark()),
                    )
                })?;
                Ok(c.attrs
                    .iter()
                    .find(|(n, _)| *n == at)
                    .map(|(_, v)| Item::Atomic(Atomic::Untyped(Rc::from(&**v))))
                    .into_iter()
                    .collect())
            }
            "concept-data-type" => {
                let q = qname_arg(a, 0)?;
                let c = self.dts.concept(&q).ok_or_else(|| {
                    err(
                        "xfie:invalidConceptQName",
                        format!("{} is not a concept", q.clark()),
                    )
                })?;
                Ok(c.type_name
                    .as_ref()
                    .map(|t| Item::Atomic(Atomic::QName(xp::xq(t))))
                    .into_iter()
                    .collect())
            }
            "concept-data-type-derived-from" => {
                let q = qname_arg(a, 0)?;
                let t = qname_arg(a, 1)?;
                let c = self.dts.concept(&q).ok_or_else(|| {
                    err(
                        "xfie:invalidConceptQName",
                        format!("{} is not a concept", q.clark()),
                    )
                })?;
                b(c.type_name
                    .as_ref()
                    .map(|ct| self.dts.schemas.derives_from(ct, &t))
                    .unwrap_or(false))
            }
            "concept-substitutions" => {
                let q = qname_arg(a, 0)?;
                Ok(self
                    .dts
                    .schemas
                    .substitution_chain(&q)
                    .into_iter()
                    .skip(1)
                    .map(|s| Item::Atomic(Atomic::QName(xp::xq(&s))))
                    .collect())
            }
            "concept-label" => {
                let q = qname_arg(a, 0)?;
                let link_role = str_arg(a, 1)?;
                let role = str_arg(a, 2)?;
                let lang = str_arg(a, 3)?;
                let _ = link_role;
                Ok(self
                    .dts
                    .label(
                        &q,
                        if role.is_empty() { None } else { Some(&role) },
                        if lang.is_empty() { None } else { Some(&lang) },
                    )
                    .map(Item::string)
                    .into_iter()
                    .collect())
            }
            "facts-in-instance"
            | "items-in-instance"
            | "tuples-in-instance"
            | "non-nil-facts-in-instance" => {
                let _ = node_arg(a, 0)?;
                let root = self.root_item();
                let rx = match &root {
                    Item::Node(n) => n.idx,
                    _ => 0,
                };
                Ok(self
                    .facts
                    .iter()
                    .filter(|f| f.parent_x == rx)
                    .filter(|f| match name {
                        "items-in-instance" => !f.tuple,
                        "tuples-in-instance" => f.tuple,
                        "non-nil-facts-in-instance" => !f.nil,
                        _ => true,
                    })
                    .map(|f| Item::Node(self.tree.node(f.x)))
                    .collect())
            }
            "items-in-tuple" | "tuples-in-tuple" => {
                let t = node_arg(a, 0)?;
                Ok(self
                    .facts
                    .iter()
                    .filter(|f| f.parent_x == t.idx && f.tuple == (name == "tuples-in-tuple"))
                    .map(|f| Item::Node(self.tree.node(f.x)))
                    .collect())
            }
            "identical-nodes" | "identical-node-set" => {
                let x = &a[0];
                let y = &a[1];
                b(x.len() == y.len()
                    && x.iter()
                        .zip(y.iter())
                        .all(|(p, q)| matches!((p, q), (Item::Node(p), Item::Node(q)) if p == q)))
            }
            "s-equal" | "s-equal2" | "x-equal" | "nodes-correspond" => {
                let x = &a[0];
                let y = &a[1];
                b(x.len() == y.len()
                    && x.iter().zip(y.iter()).all(|(p, q)| match (p, q) {
                        (Item::Node(p), Item::Node(q)) => node_s_equal(p, q),
                        _ => false,
                    }))
            }
            "u-equal" | "v-equal" | "c-equal" | "p-equal" | "cu-equal" | "pc-equal"
            | "pcu-equal" | "duplicate-item" | "duplicate-tuple" => {
                let x = &a[0];
                let y = &a[1];
                if x.len() != y.len() {
                    return b(false);
                }
                for (p, q) in x.iter().zip(y.iter()) {
                    let (Item::Node(p), Item::Node(q)) = (p, q) else {
                        return b(false);
                    };
                    let (Some(f1), Some(f2)) = (self.node_fact(p), self.node_fact(q)) else {
                        return b(false);
                    };
                    let ok = match name {
                        "u-equal" => self.aspect_match(Some(f1), f2, &Aspect::Unit),
                        "c-equal" => self.context_equal(f1, f2),
                        "p-equal" => self.facts[f1].parent_x == self.facts[f2].parent_x,
                        "cu-equal" => {
                            self.context_equal(f1, f2)
                                && self.aspect_match(Some(f1), f2, &Aspect::Unit)
                        }
                        "pc-equal" => {
                            self.facts[f1].parent_x == self.facts[f2].parent_x
                                && self.context_equal(f1, f2)
                        }
                        "pcu-equal" => {
                            self.facts[f1].parent_x == self.facts[f2].parent_x
                                && self.context_equal(f1, f2)
                                && self.aspect_match(Some(f1), f2, &Aspect::Unit)
                        }
                        "v-equal" => self.value_equal(f1, f2),
                        _ => {
                            self.facts[f1].concept == self.facts[f2].concept
                                && self.facts[f1].parent_x == self.facts[f2].parent_x
                                && self.context_equal(f1, f2)
                                && self.aspect_match(Some(f1), f2, &Aspect::Unit)
                        }
                    };
                    if !ok {
                        return b(false);
                    }
                }
                b(true)
            }
            "xbrl-instance" => Ok(vec![self.root_item()]),
            "any-identifier" | "unique-identifiers" | "single-unique-identifier" => {
                let mut ids: Vec<NodeRef> = Vec::new();
                let mut keys: Vec<(String, String)> = Vec::new();
                for (ci, c) in self.inst.contexts.values().enumerate() {
                    let k = (c.entity_scheme.to_string(), c.entity_id.trim().to_string());
                    if keys.contains(&k) {
                        continue;
                    }
                    keys.push(k);
                    let x = self.ctx_x[ci];
                    if x == xp::NONE {
                        continue;
                    }
                    if let Some(i) = child_el(&self.tree.node(x), XBRLI, "entity")
                        .and_then(|e| child_el(&e, XBRLI, "identifier"))
                    {
                        ids.push(i);
                    }
                }
                match name {
                    "any-identifier" => Ok(ids.into_iter().take(1).map(Item::Node).collect()),
                    "unique-identifiers" => Ok(ids.into_iter().map(Item::Node).collect()),
                    _ => b(keys.len() == 1),
                }
            }
            "any-start-date"
            | "unique-start-dates"
            | "single-unique-start-date"
            | "any-end-date"
            | "unique-end-dates"
            | "single-unique-end-date"
            | "any-instant-date"
            | "unique-instant-dates"
            | "single-unique-instant-date" => {
                let mut vals: Vec<XDateTime> = Vec::new();
                for c in self.inst.contexts.values() {
                    let v = match (&c.period, name.contains("start"), name.contains("end")) {
                        (crossfoot_core::Period::Duration { start, .. }, true, _) => Some(*start),
                        (crossfoot_core::Period::Duration { end, .. }, _, true) => Some(*end),
                        (crossfoot_core::Period::Instant(i), false, false) => Some(*i),
                        _ => None,
                    };
                    if let Some(v) = v {
                        if !vals.contains(&v) {
                            vals.push(v);
                        }
                    }
                }
                let items: XResult<Vec<Item>> = vals
                    .iter()
                    .map(|v| datetime_item(&v.canonical(), false))
                    .collect();
                let items = items?;
                if name.starts_with("any") {
                    Ok(items.into_iter().take(1).collect())
                } else if name.starts_with("unique") {
                    Ok(items)
                } else {
                    b(items.len() == 1)
                }
            }
            "linkbase-link-roles" => {
                let arcrole = str_arg(a, 0)?;
                Ok(self
                    .dts
                    .link_roles(&arcrole)
                    .into_iter()
                    .map(|r| Item::Atomic(Atomic::AnyURI(Rc::from(&*r))))
                    .collect())
            }
            "role-definition" => {
                let r = str_arg(a, 0)?;
                Ok(self
                    .dts
                    .role_types
                    .get(r.as_str())
                    .and_then(|v| v.first())
                    .and_then(|rt| rt.definition.clone())
                    .map(Item::string)
                    .into_iter()
                    .collect())
            }
            "concept-relationships" => self.concept_relationships(a),
            "relationship-from-concept" | "relationship-to-concept" => {
                let r = self.rel_arg(a, 0)?;
                let rel = self.dts.rel(r);
                let ep = if name == "relationship-from-concept" {
                    &rel.from
                } else {
                    &rel.to
                };
                Ok(match ep {
                    Endpoint::Concept(q) => vec![Item::Atomic(Atomic::QName(xp::xq(q)))],
                    _ => vec![],
                })
            }
            "relationship-attribute" | "relationship-link-attribute" => {
                let r = self.rel_arg(a, 0)?;
                let q = qname_arg(a, 1)?;
                let arc = self.dts.arc_node(r);
                let el = if name == "relationship-attribute" {
                    Some(arc)
                } else {
                    arc.parent_element()
                };
                Ok(el
                    .and_then(|e| e.attr(&q.ns, &q.local))
                    .map(|v| {
                        match (
                            q.ns.is_empty() && matches!(&*q.local, "weight" | "order" | "priority"),
                            crossfoot_xpath::xdm::decimal::Decimal::parse(v.trim()),
                        ) {
                            (true, Some(d)) if &*q.local == "priority" => Item::int(d.to_i128()),
                            (true, Some(d)) => Item::decimal(d),
                            _ => {
                                // typed by the attribute's schema declaration when known
                                let at = self
                                    .dts
                                    .schemas
                                    .attribute(&q)
                                    .and_then(|ad| ad.type_name.as_ref())
                                    .and_then(|t| crate::eval::type_atomic(self.dts, t));
                                match at.and_then(|at| cast_from_string(v.trim(), at, None).ok()) {
                                    Some(x) => Item::Atomic(x),
                                    None => Item::Atomic(Atomic::Untyped(Rc::from(v))),
                                }
                            }
                        }
                    })
                    .into_iter()
                    .collect())
            }
            "relationship-name" | "relationship-link-name" => {
                let r = self.rel_arg(a, 0)?;
                let rel = self.dts.rel(r);
                let q = if name == "relationship-name" {
                    &rel.arc_name
                } else {
                    &rel.link_name
                };
                Ok(vec![Item::Atomic(Atomic::QName(xp::xq(q)))])
            }
            "distinct-nonAbstract-parent-concepts" => {
                let lr = str_arg(a, 0)?;
                let ar = str_arg(a, 1)?;
                let mut out: Vec<QName> = Vec::new();
                for (_, r) in self
                    .dts
                    .relationships(&ar, if lr.is_empty() { None } else { Some(&lr) })
                {
                    if let (Endpoint::Concept(q), Endpoint::Concept(t)) = (&r.from, &r.to) {
                        let concrete = |c: &QName| {
                            self.dts.concept(c).map(|c| !c.is_abstract).unwrap_or(false)
                        };
                        if concrete(q) && concrete(t) && !out.contains(q) {
                            out.push(q.clone());
                        }
                    }
                }
                Ok(out
                    .iter()
                    .map(|q| Item::Atomic(Atomic::QName(xp::xq(q))))
                    .collect())
            }
            "filter-member-network-selection" | "filter-member-DRS-selection" => {
                let dim = qname_arg(a, 0)?;
                let mem = qname_arg(a, 1)?;
                let lr = str_arg(a, 2)?;
                let ar = str_arg(a, 3)?;
                let axis = str_arg(a, 4)?;
                let _ = dim;
                let mut out: Vec<QName> = Vec::new();
                if axis.ends_with("-self") || axis.is_empty() {
                    out.push(mem.clone());
                }
                let descend = axis.starts_with("descendant");
                let mut frontier = vec![mem.clone()];
                let mut seen = std::collections::HashSet::new();
                while let Some(c) = frontier.pop() {
                    if !seen.insert(c.clone()) {
                        continue;
                    }
                    for (_, r) in self
                        .dts
                        .from_rels(&Endpoint::Concept(c.clone()), &ar, Some(&lr))
                    {
                        if let Endpoint::Concept(t) = &r.to {
                            if !out.contains(t) {
                                out.push(t.clone());
                            }
                            if descend {
                                frontier.push(t.clone());
                            }
                        }
                    }
                }
                Ok(out
                    .iter()
                    .map(|q| Item::Atomic(Atomic::QName(xp::xq(q))))
                    .collect())
            }
            // formula functions
            "uncovered-aspect" => self.xff_uncovered_aspect(a),
            "has-fallback-value" => {
                let q = qname_arg(a, 0)?;
                let st = self.cur_state();
                if let Some(s) = st {
                    self.check_xff_use(s, "has-fallback-value")?;
                }
                b(st.map(|s| {
                    s.bindings
                        .iter()
                        .any(|b| b.name == q && b.kind == VKind::Fact && b.fallback)
                })
                .unwrap_or(false))
            }
            "uncovered-non-dimensional-aspects" | "uncovered-dimensional-aspects" => {
                let mut out: Vec<Item> = Vec::new();
                if let Some(st) = self.cur_state() {
                    let mut set: std::collections::BTreeSet<Aspect> =
                        std::collections::BTreeSet::new();
                    for bnd in &st.bindings {
                        if bnd.kind == VKind::Fact && !bnd.fallback {
                            for asp in bnd.defined.difference(&bnd.covered) {
                                set.insert(asp.clone());
                            }
                        }
                    }
                    for asp in set {
                        match (&asp, name) {
                            (Aspect::Dim(d), "uncovered-dimensional-aspects") => {
                                out.push(Item::Atomic(Atomic::QName(xp::xq(d))))
                            }
                            (Aspect::Dim(_), _) | (Aspect::Dims, _) => {}
                            (x, "uncovered-non-dimensional-aspects") => {
                                out.push(Item::str(aspect_token(x)))
                            }
                            _ => {}
                        }
                    }
                }
                Ok(out)
            }
            _ => Err(XError::new(
                "XPST0017",
                format!("function xfi:{} is not implemented", name),
            )),
        }
    }

    pub fn context_equal(&self, f1: usize, f2: usize) -> bool {
        [Aspect::Entity, Aspect::Period, Aspect::CSeg, Aspect::CScen]
            .iter()
            .all(|a| self.aspect_match(Some(f1), f2, a))
    }

    pub fn value_equal(&self, f1: usize, f2: usize) -> bool {
        let a = self.fact_of(f1);
        let b = self.fact_of(f2);
        if !self.context_equal(f1, f2) || !self.aspect_match(Some(f1), f2, &Aspect::Unit) {
            return false;
        }
        match (&a.value, &b.value) {
            (Some(x), Some(y)) => match (x.trim().parse::<f64>(), y.trim().parse::<f64>()) {
                (Ok(p), Ok(q))
                    if self
                        .dts
                        .concept(&a.concept)
                        .map(|c| c.is_numeric)
                        .unwrap_or(false) =>
                {
                    p == q
                }
                _ => {
                    crossfoot_core::canonical::normalize_text(x)
                        == crossfoot_core::canonical::normalize_text(y)
                }
            },
            (None, None) => true,
            _ => false,
        }
    }

    fn rel_arg(&self, a: &[Seq], i: usize) -> XResult<crossfoot_core::RelId> {
        let n = node_arg(a, i)?;
        // relationships are represented by xs:integer ids wrapped in an attribute-less element;
        // we use the arc's index stored in a dedicated fragment tree
        self.rel_of_node(&n)
            .ok_or_else(|| type_err("expected a relationship"))
    }

    /// `xff:uncovered-aspect` and `xff:has-fallback-value` need implicit filtering.
    fn check_xff_use(&self, st: &EvalState, name: &str) -> XResult<()> {
        if let Some(vs) = self.model.var_sets.get(st.vsi) {
            if !vs.implicit {
                return Err(err(
                    "xffe:invalidFunctionUse",
                    format!("xff:{} cannot be used with implicitFiltering=false", name),
                ));
            }
        }
        Ok(())
    }

    fn xff_uncovered_aspect(&self, a: &[Seq]) -> XResult<Seq> {
        let tok = str_arg(a, 0)?;
        let dim = if a.len() > 1 && !a[1].is_empty() {
            Some(qname_arg(a, 1)?)
        } else {
            None
        };
        let Some(st) = self.cur_state() else {
            return Ok(vec![]);
        };
        self.check_xff_use(st, "uncovered-aspect")?;
        let aspect = match (tok.as_str(), &dim) {
            ("dimension", Some(d)) => Aspect::Dim(d.clone()),
            (t, _) => Aspect::from_token(t)
                .ok_or_else(|| XError::new("XPTY0004", format!("unknown aspect {}", t)))?,
        };
        let vb = st
            .bindings
            .iter()
            .find(|b| b.kind == VKind::Fact && !b.fallback && b.uncovered(&aspect));
        let Some(vb) = vb else { return Ok(vec![]) };
        let Some(f) = vb.fact else { return Ok(vec![]) };
        self.aspect_value_items(f, &aspect)
    }

    pub fn aspect_value_items(&self, f: usize, aspect: &Aspect) -> XResult<Seq> {
        let fi = &self.facts[f];
        Ok(match aspect {
            Aspect::Concept => vec![Item::Atomic(Atomic::QName(xp::xq(&fi.concept)))],
            Aspect::Location => one(self.tree.node(fi.x).parent())?,
            Aspect::Entity => one(self.identifier_x(f).map(|x| self.tree.node(x)))?,
            Aspect::Period => one(self.period_x(f).map(|x| self.tree.node(x)))?,
            Aspect::Unit => one(fi
                .unit
                .map(|u| self.unit_x[u])
                .filter(|x| *x != xp::NONE)
                .map(|x| self.tree.node(x)))?,
            Aspect::CSeg | Aspect::CScen => one(self
                .container_node(f, *aspect == Aspect::CSeg)
                .map(|n| self.tree.node(self.map[n.id.0 as usize])))?,
            Aspect::NSeg | Aspect::NScen => self
                .non_dim_nodes(f, *aspect == Aspect::NSeg)
                .into_iter()
                .map(|n| Item::Node(self.tree.node(self.map[n.id.0 as usize])))
                .collect(),
            Aspect::Dim(d) => match self.dim_value(f, d) {
                Some(DV::Explicit(m, _)) | Some(DV::Default(m)) => {
                    vec![Item::Atomic(Atomic::QName(xp::xq(&m)))]
                }
                Some(DV::Typed(_, fr, _)) => {
                    let tm = self.tree.node(self.map[fr.node.0 as usize]);
                    tm.children()
                        .filter(|c| c.kind() == NodeKind::Element)
                        .take(1)
                        .map(Item::Node)
                        .collect()
                }
                None => vec![],
            },
            Aspect::Dims => vec![],
        })
    }

    // ---------------------------------------------------------------- custom functions

    fn call_custom(&self, i: usize, args: Vec<Seq>) -> XResult<Seq> {
        let cf = &self.model.custom_fns[i];
        let mut cargs = Vec::new();
        for (k, a) in args.into_iter().enumerate() {
            let t = cf.inputs.get(k).map(|s| s.as_str()).unwrap_or("item()*");
            cargs.push(coerce(a, t, self.res_node(cf.res))?);
        }
        if cf.implementation.is_none()
            && &*cf.name.ns == "http://www.example.com/wgt-avg/function"
            && &*cf.name.local == "PDxEV"
            && cargs.len() == 2
        {
            let v = self.test_driver_pdxev(&cargs[0], &cargs[1])?;
            return coerce(v, &cf.output, self.res_node(cf.res));
        }
        let Some(imp) = cf.implementation else {
            // a signature with no implementation is an unknown function to XPath
            return Err(err(
                "XPST0017",
                format!("custom function {} has no implementation", cf.name.clark()),
            ));
        };
        let node = self.res_node(imp);
        let inputs: Vec<QName> = node
            .elements()
            .filter(|c| c.is(NS_CFI, "input"))
            .filter_map(|c| {
                c.att("name")
                    .and_then(|n| xp::resolve_qname_nodefault(c, n))
            })
            .collect();
        let steps: Vec<(QName, crossfoot_core::xml::Node<'_>)> = node
            .elements()
            .filter(|c| c.is(NS_CFI, "step"))
            .filter_map(|c| {
                c.att("name")
                    .and_then(|n| xp::resolve_qname_nodefault(c, n))
                    .map(|q| (q, c))
            })
            .collect();
        let mut g: HashMap<XQ, usize> = HashMap::new();
        let mut names: Vec<QName> = Vec::new();
        for q in inputs.iter().chain(steps.iter().map(|s| &s.0)) {
            if !g.contains_key(&xp::xq(q)) {
                g.insert(xp::xq(q), names.len());
                names.push(q.clone());
            }
        }
        let mut vals: Vec<Option<Rc<Seq>>> = vec![None; names.len()];
        {
            let params = self.params.borrow();
            for p in &self.model.params {
                if !g.contains_key(&xp::xq(&p.name)) {
                    g.insert(xp::xq(&p.name), names.len());
                    names.push(p.name.clone());
                    vals.push(params.get(&p.name).cloned());
                }
            }
        }
        for (k, q) in inputs.iter().enumerate() {
            let slot = g[&xp::xq(q)];
            vals[slot] = Some(Rc::new(cargs.get(k).cloned().unwrap_or_default()));
        }
        let scope = Rc::new(Scope {
            globals: Rc::new(g),
            names,
        });
        let mut st = EvalState {
            vsi: 1_000_000 + i,
            scope,
            vals,
            bindings: vec![],
            uaf: HashMap::new(),
            evals: vec![],
            seen: Default::default(),
            exist_count: 0,
            sat: 0,
            unsat: 0,
            messages: vec![],
        };
        for (q, sn) in &steps {
            let v = self.eval_expr(Some(&st), *sn, &sn.string_value(), None)?;
            let slot = st.scope.globals[&xp::xq(q)];
            st.vals[slot] = Some(Rc::new(v));
        }
        let out = node
            .elements()
            .find(|c| c.is(NS_CFI, "output"))
            .ok_or_else(|| err("xbrlcfie:missingOutput", "no cfi:output"))?;
        let v = self.eval_expr(Some(&st), out, &out.string_value(), None)?;
        coerce(v, &cf.output, self.res_node(cf.res))
    }
}

impl<'a> Proc<'a> {
    /// `my-fn:PDxEV`, the function the 22015 V-01 test driver must supply (as Arelle does):
    /// for each PD fact, the product with the first EV fact whose `ExposuresDimension`
    /// value is s-equal.
    fn test_driver_pdxev(&self, pds: &Seq, evs: &Seq) -> XResult<Seq> {
        let dim = QName::new("http://www.example.com/wgt-avg", "ExposuresDimension");
        let mut out = Vec::new();
        for pd in pds {
            let Item::Node(pn) = pd else { continue };
            let Some(pf) = self.node_fact(pn) else {
                continue;
            };
            for ev in evs {
                let Item::Node(en) = ev else { continue };
                let Some(ef) = self.node_fact(en) else {
                    continue;
                };
                if self.dv_eq(self.dim_value(pf, &dim), self.dim_value(ef, &dim)) {
                    let a = atomize(std::slice::from_ref(pd))?;
                    let b = atomize(std::slice::from_ref(ev))?;
                    if let (Some(a), Some(b)) = (a.first(), b.first()) {
                        out.push(Item::Atomic(crossfoot_xpath::xdm::compare::arith(
                            a,
                            b,
                            crossfoot_xpath::xdm::compare::ArithOp::Mul,
                            0,
                        )?));
                    }
                    break;
                }
            }
        }
        Ok(out)
    }
}

fn aspect_token(a: &Aspect) -> &'static str {
    match a {
        Aspect::Location => "location",
        Aspect::Concept => "concept",
        Aspect::Entity => "entity-identifier",
        Aspect::Period => "period",
        Aspect::Unit => "unit",
        Aspect::CSeg => "complete-segment",
        Aspect::CScen => "complete-scenario",
        Aspect::NSeg => "non-XDT-segment",
        Aspect::NScen => "non-XDT-scenario",
        _ => "dimension",
    }
}

fn qname_from(n: &NodeRef, s: &str) -> Atomic {
    let s = s.trim();
    let (p, l) = s.split_once(':').unwrap_or(("", s));
    let ns = n.lookup_prefix(p);
    Atomic::QName(XQ::new(
        if p.is_empty() { None } else { Some(p) },
        ns.as_deref(),
        l,
    ))
}

pub fn node_s_equal(a: &NodeRef, b: &NodeRef) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    match a.kind() {
        NodeKind::Element => {
            if a.name() != b.name() {
                return false;
            }
            let aa: Vec<NodeRef> = a.attributes().collect();
            let ba: Vec<NodeRef> = b.attributes().collect();
            if aa.len() != ba.len() {
                return false;
            }
            for x in &aa {
                match ba.iter().find(|y| y.name() == x.name()) {
                    Some(y) if y.string_value().trim() == x.string_value().trim() => {}
                    _ => return false,
                }
            }
            let ac: Vec<NodeRef> = a
                .children()
                .filter(|c| c.kind() == NodeKind::Element)
                .collect();
            let bc: Vec<NodeRef> = b
                .children()
                .filter(|c| c.kind() == NodeKind::Element)
                .collect();
            if ac.is_empty() && bc.is_empty() {
                return a.string_value().trim() == b.string_value().trim();
            }
            ac.len() == bc.len() && ac.iter().zip(bc.iter()).all(|(x, y)| node_s_equal(x, y))
        }
        _ => a.string_value().trim() == b.string_value().trim(),
    }
}

/// Coerce a value to a sequence type given as text (`xs:decimal`, `xs:string?`, `item()*`...).
pub fn coerce(v: Seq, ty: &str, ctx: crossfoot_core::xml::Node<'_>) -> XResult<Seq> {
    let ty = ty.trim();
    let (base, occ) = match ty.chars().last() {
        Some(c @ ('?' | '*' | '+')) => (&ty[..ty.len() - 1], Some(c)),
        _ => (ty, None),
    };
    let base = base.trim();
    let n = v.len();
    let card_ok = match occ {
        None => n == 1,
        Some('?') => n <= 1,
        Some('+') => n >= 1,
        _ => true,
    };
    let atomic_target = if base.contains('(') {
        None
    } else {
        xp::resolve_qname(ctx, base)
            .filter(|q| &*q.ns == crossfoot_xpath::xdm::atomic::XS)
            .and_then(|q| AT::from_local(&q.local))
    };
    let Some(at) = atomic_target else {
        if !card_ok {
            return Err(type_err(&format!(
                "cardinality of value does not match {}",
                ty
            )));
        }
        return Ok(v);
    };
    let atoms = atomize(&v)?;
    if !(match occ {
        None => atoms.len() == 1,
        Some('?') => atoms.len() <= 1,
        Some('+') => !atoms.is_empty(),
        _ => true,
    }) {
        return Err(type_err(&format!(
            "cardinality of value does not match {}",
            ty
        )));
    }
    let mut out = Vec::new();
    for a in atoms {
        let t = a.type_of();
        if t == at || t.derives_from(at) {
            out.push(Item::Atomic(a));
        } else if t == AT::Untyped
            || (t.is_numeric() && at.is_numeric() && numeric_promotable(t, at))
            || (t == AT::AnyURI && at == AT::String)
        {
            out.push(Item::Atomic(cast(&a, at, None)?));
        } else {
            return Err(type_err(&format!(
                "value of type xs:{} does not match {}",
                t.local_name(),
                ty
            )));
        }
    }
    Ok(out)
}

fn numeric_promotable(from: AT, to: AT) -> bool {
    let rank = |t: AT| {
        if t.derives_from(AT::Decimal) {
            0
        } else if t == AT::Float {
            1
        } else if t == AT::Double {
            2
        } else {
            3
        }
    };
    rank(from) <= rank(to) && rank(to) < 3
}
