//! The formula linkbase model: variable sets, variables, parameters, filters, preconditions,
//! consistency assertions, custom functions and messages, read from DTS resources and arcs.

use std::collections::HashMap;

use crossfoot_core::{DocId, Dts, Endpoint, NodeId, QName, RelId, ResourceId};

use crate::xp;

pub const NS_VARIABLE: &str = "http://xbrl.org/2008/variable";
pub const NS_FORMULA: &str = "http://xbrl.org/2008/formula";
pub const NS_VA: &str = "http://xbrl.org/2008/assertion/value";
pub const NS_EA: &str = "http://xbrl.org/2008/assertion/existence";
pub const NS_CFI: &str = "http://xbrl.org/2010/custom-function";
pub const NS_MSG: &str = "http://xbrl.org/2010/message";

pub const AR_VARIABLE_SET: &str = "http://xbrl.org/arcrole/2008/variable-set";
pub const AR_VARIABLE_FILTER: &str = "http://xbrl.org/arcrole/2008/variable-filter";
pub const AR_VARIABLE_SET_FILTER: &str = "http://xbrl.org/arcrole/2008/variable-set-filter";
pub const AR_PRECONDITION: &str = "http://xbrl.org/arcrole/2008/variable-set-precondition";
pub const AR_CONSIS_FORMULA: &str = "http://xbrl.org/arcrole/2008/consistency-assertion-formula";
pub const AR_CONSIS_PARAM: &str = "http://xbrl.org/arcrole/2008/consistency-assertion-parameter";
pub const AR_BOOLEAN_FILTER: &str = "http://xbrl.org/arcrole/2008/boolean-filter";
pub const AR_SATISFIED_MSG: &str = "http://xbrl.org/arcrole/2010/assertion-satisfied-message";
pub const AR_UNSATISFIED_MSG: &str = "http://xbrl.org/arcrole/2010/assertion-unsatisfied-message";
pub const AR_UNSAT_SEVERITY: &str = "http://xbrl.org/arcrole/2016/assertion-unsatisfied-severity";
pub const AR_UNSAT_SEVERITY_2022: &str =
    "http://xbrl.org/arcrole/2022/assertion-unsatisfied-severity";
pub const AR_FUNCTION_IMPL: &str = "http://xbrl.org/arcrole/2010/function-implementation";
pub const AR_EQUALITY_DEF: &str = "http://xbrl.org/arcrole/2008/equality-definition";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SetKind {
    Formula,
    Value,
    Existence,
}

#[derive(Clone, Debug)]
pub struct FilterArc {
    pub filter: ResourceId,
    pub complement: bool,
    pub cover: bool,
}

#[derive(Clone, Debug)]
pub struct VarArc {
    pub name: QName,
    pub target: ResourceId,
    pub rel: RelId,
}

#[derive(Clone, Debug)]
pub struct VarSet {
    pub res: ResourceId,
    pub kind: SetKind,
    pub dimensional: bool,
    pub aspect_model: String,
    pub implicit: bool,
    pub vars: Vec<VarArc>,
    pub group_filters: Vec<FilterArc>,
    pub preconditions: Vec<ResourceId>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub res: ResourceId,
    pub name: QName,
    pub select: Option<String>,
    pub required: bool,
    pub as_type: Option<QName>,
}

#[derive(Clone, Debug)]
pub struct CustomFn {
    pub res: ResourceId,
    pub name: QName,
    pub inputs: Vec<String>,
    pub output: String,
    pub implementation: Option<ResourceId>,
}

pub struct Model {
    pub res_index: HashMap<(DocId, NodeId), ResourceId>,
    pub var_sets: Vec<VarSet>,
    pub params: Vec<Param>,
    pub custom_fns: Vec<CustomFn>,
    /// consistency assertion → formulas
    pub consistency: Vec<(ResourceId, Vec<ResourceId>)>,
    /// Outgoing relationships by (source resource, arcrole), built once: evaluation asks for
    /// a variable's filters on every binding.
    out_arcs: HashMap<(ResourceId, String), Vec<(crossfoot_core::Decimal, RelId, ResourceId)>>,
}

pub fn is_formula_ns(ns: &str) -> bool {
    ns.starts_with("http://xbrl.org/2008/")
        || ns.starts_with("http://xbrl.org/2010/")
        || ns.starts_with("http://xbrl.org/2016/")
        || ns.starts_with("http://xbrl.org/2022/")
}

impl Model {
    pub fn endpoint_res(&self, e: &Endpoint) -> Option<ResourceId> {
        match e {
            Endpoint::Resource(r) => Some(*r),
            Endpoint::Element(d, n) => self.res_index.get(&(*d, *n)).copied(),
            Endpoint::Concept(_) => None,
        }
    }

    pub fn load(dts: &Dts) -> Model {
        let mut res_index = HashMap::new();
        for (i, r) in dts.resources.iter().enumerate() {
            res_index.insert((r.doc, r.node), ResourceId(i as u32));
        }
        let mut m = Model {
            res_index,
            var_sets: vec![],
            params: vec![],
            custom_fns: vec![],
            consistency: vec![],
            out_arcs: HashMap::new(),
        };
        for (k, rels) in dts.networks.iter() {
            for &rid in rels {
                let r = &dts.arcs[rid.0 as usize];
                let (Some(f), Some(t)) = (m.endpoint_res(&r.from), m.endpoint_res(&r.to)) else {
                    continue;
                };
                m.out_arcs
                    .entry((f, k.arcrole.to_string()))
                    .or_default()
                    .push((r.order.clone(), rid, t));
            }
        }
        for (i, r) in dts.resources.iter().enumerate() {
            let rid = ResourceId(i as u32);
            let node = dts.resource_node(rid);
            let el = &r.element;
            let kind = if el.is(NS_FORMULA, "formula") {
                Some(SetKind::Formula)
            } else if el.is(NS_VA, "valueAssertion") {
                Some(SetKind::Value)
            } else if el.is(NS_EA, "existenceAssertion") {
                Some(SetKind::Existence)
            } else {
                None
            };
            if let Some(kind) = kind {
                let aspect_model = node
                    .att("aspectModel")
                    .unwrap_or("dimensional")
                    .trim()
                    .to_string();
                let implicit = node
                    .att("implicitFiltering")
                    .map(|v| v.trim() == "true")
                    .unwrap_or(true);
                m.var_sets.push(VarSet {
                    res: rid,
                    kind,
                    dimensional: aspect_model != "non-dimensional",
                    aspect_model,
                    implicit,
                    vars: vec![],
                    group_filters: vec![],
                    preconditions: vec![],
                });
            } else if el.is(NS_VARIABLE, "parameter") {
                // parameter names are ordinary QNames: an unprefixed name takes the default
                // namespace (conformance 22020 V-06)
                let name = node
                    .att("name")
                    .and_then(|n| xp::resolve_qname(node, n))
                    .unwrap_or_else(|| QName::new("", ""));
                m.params.push(Param {
                    res: rid,
                    name,
                    select: node.att("select").map(|s| s.to_string()),
                    required: node
                        .att("required")
                        .map(|v| v.trim() == "true")
                        .unwrap_or(false),
                    as_type: node.att("as").and_then(|t| xp::resolve_qname(node, t)),
                });
            } else if el.is(NS_VARIABLE, "function") {
                let name = node
                    .att("name")
                    .and_then(|n| xp::resolve_qname_nodefault(node, n))
                    .unwrap_or_else(|| QName::new("", ""));
                let inputs = node
                    .elements()
                    .filter(|c| c.is(NS_VARIABLE, "input"))
                    .map(|c| c.att("type").unwrap_or("item()*").trim().to_string())
                    .collect();
                m.custom_fns.push(CustomFn {
                    res: rid,
                    name,
                    inputs,
                    output: node.att("output").unwrap_or("item()*").trim().to_string(),
                    implementation: None,
                });
            }
        }
        let vs_index: HashMap<ResourceId, usize> = m
            .var_sets
            .iter()
            .enumerate()
            .map(|(i, v)| (v.res, i))
            .collect();
        for (rid, r) in dts.relationships(AR_VARIABLE_SET, None) {
            let (Some(f), Some(t)) = (m.endpoint_res(&r.from), m.endpoint_res(&r.to)) else {
                continue;
            };
            let Some(&vi) = vs_index.get(&f) else {
                continue;
            };
            // only arcs to variables and parameters define variables (21291 V-01)
            let te = &dts.resource(t).element;
            if !(te.is(NS_VARIABLE, "factVariable")
                || te.is(NS_VARIABLE, "generalVariable")
                || te.is(NS_VARIABLE, "parameter"))
            {
                continue;
            }
            let arc = dts.arc_node(rid);
            let name = arc
                .att("name")
                .and_then(|n| xp::resolve_qname_nodefault(arc, n))
                .unwrap_or_else(|| QName::new("", ""));
            m.var_sets[vi].vars.push(VarArc {
                name,
                target: t,
                rel: rid,
            });
        }
        for (rid, r) in dts.relationships(AR_VARIABLE_SET_FILTER, None) {
            let (Some(f), Some(t)) = (m.endpoint_res(&r.from), m.endpoint_res(&r.to)) else {
                continue;
            };
            let Some(&vi) = vs_index.get(&f) else {
                continue;
            };
            let arc = dts.arc_node(rid);
            let complement = arc
                .att("complement")
                .map(|v| v.trim() == "true")
                .unwrap_or(false);
            m.var_sets[vi].group_filters.push(FilterArc {
                filter: t,
                complement,
                cover: false,
            });
        }
        for (_, r) in dts.relationships(AR_PRECONDITION, None) {
            let (Some(f), Some(t)) = (m.endpoint_res(&r.from), m.endpoint_res(&r.to)) else {
                continue;
            };
            let Some(&vi) = vs_index.get(&f) else {
                continue;
            };
            m.var_sets[vi].preconditions.push(t);
        }
        let mut cons: Vec<(ResourceId, Vec<ResourceId>)> = Vec::new();
        for (_, r) in dts.relationships(AR_CONSIS_FORMULA, None) {
            let (Some(f), Some(t)) = (m.endpoint_res(&r.from), m.endpoint_res(&r.to)) else {
                continue;
            };
            match cons.iter_mut().find(|c| c.0 == f) {
                Some(c) => c.1.push(t),
                None => cons.push((f, vec![t])),
            }
        }
        m.consistency = cons;
        let fn_index: HashMap<ResourceId, usize> = m
            .custom_fns
            .iter()
            .enumerate()
            .map(|(i, v)| (v.res, i))
            .collect();
        for (_, r) in dts.relationships(AR_FUNCTION_IMPL, None) {
            let (Some(f), Some(t)) = (m.endpoint_res(&r.from), m.endpoint_res(&r.to)) else {
                continue;
            };
            if let Some(&i) = fn_index.get(&f) {
                m.custom_fns[i].implementation = Some(t);
            }
        }
        m
    }

    /// Filters attached to a variable (variable-filter arcs), in arc order.
    pub fn var_filters(&self, dts: &Dts, var: ResourceId) -> Vec<FilterArc> {
        self.arcs_from(dts, var, AR_VARIABLE_FILTER)
    }

    pub fn arcs_from(&self, dts: &Dts, from: ResourceId, arcrole: &str) -> Vec<FilterArc> {
        let Some(v) = self.out_arcs.get(&(from, arcrole.to_string())) else {
            return Vec::new();
        };
        v.iter()
            .map(|(_, rid, t)| {
                let arc = dts.arc_node(*rid);
                FilterArc {
                    filter: *t,
                    complement: arc
                        .att("complement")
                        .map(|v| v.trim() == "true")
                        .unwrap_or(false),
                    cover: arc
                        .att("cover")
                        .map(|v| v.trim() == "true")
                        .unwrap_or(false),
                }
            })
            .collect()
    }

    pub fn targets(&self, _dts: &Dts, from: ResourceId, arcrole: &str) -> Vec<ResourceId> {
        self.out_arcs
            .get(&(from, arcrole.to_string()))
            .map(|v| v.iter().map(|x| x.2).collect())
            .unwrap_or_default()
    }
}
