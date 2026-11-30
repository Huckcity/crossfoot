//! The definition model: tables, breakdowns and definition nodes read from the DTS.

use std::collections::HashMap;

use crossfoot_core::{Dts, Endpoint, Node, QName, ResourceId};

use crate::layout::Axis;

pub const TABLE_NS: &str = "http://xbrl.org/2014/table";
pub const FORMULA_NS: &str = "http://xbrl.org/2008/formula";
pub const VARIABLE_NS: &str = "http://xbrl.org/2008/variable";

pub const AR_TABLE_BREAKDOWN: &str = "http://xbrl.org/arcrole/2014/table-breakdown";
pub const AR_BREAKDOWN_TREE: &str = "http://xbrl.org/arcrole/2014/breakdown-tree";
pub const AR_NODE_SUBTREE: &str = "http://xbrl.org/arcrole/2014/definition-node-subtree";
pub const AR_ASPECT_FILTER: &str = "http://xbrl.org/arcrole/2014/aspect-node-filter";
pub const AR_TABLE_FILTER: &str = "http://xbrl.org/arcrole/2014/table-filter";
pub const AR_TABLE_PARAMETER: &str = "http://xbrl.org/arcrole/2014/table-parameter";
pub const ELEMENT_LABEL: &str = "http://xbrl.org/arcrole/2008/element-label";
pub const GEN_STD_LABEL: &str = "http://www.xbrl.org/2008/role/label";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefKind {
    Rule,
    ConceptRel,
    DimRel,
    Aspect,
}

#[derive(Clone, Debug)]
pub struct DefNode {
    pub res: ResourceId,
    pub kind: DefKind,
    pub tag_selector: Option<String>,
    pub parent_child_order: Option<String>,
    pub is_abstract: bool,
    pub merge: bool,
    /// Children through definition-node-subtree arcs, in arc order.
    pub children: Vec<ResourceId>,
}

#[derive(Clone, Debug)]
pub struct Breakdown {
    pub res: ResourceId,
    pub parent_child_order: Option<String>,
    pub children: Vec<ResourceId>,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub res: ResourceId,
    pub link_role: String,
    pub parent_child_order: Option<String>,
    /// (axis, breakdown resource), in arc order.
    pub breakdowns: Vec<(Axis, ResourceId)>,
    /// (filter resource, complement)
    pub filters: Vec<(ResourceId, bool)>,
    /// (parameter name, parameter resource)
    pub params: Vec<(QName, ResourceId)>,
}

pub struct Model {
    pub tables: Vec<Table>,
    pub breakdowns: HashMap<ResourceId, Breakdown>,
    pub nodes: HashMap<ResourceId, DefNode>,
    /// Aspect node filters: node → (filter, complement).
    pub aspect_filters: HashMap<ResourceId, Vec<(ResourceId, bool)>>,
}

pub fn is_table_el(dts: &Dts, r: ResourceId, local: &str) -> bool {
    let e = &dts.resource(r).element;
    &*e.ns == TABLE_NS && &*e.local == local
}

pub fn res_of(e: &Endpoint) -> Option<ResourceId> {
    match e {
        Endpoint::Resource(r) => Some(*r),
        _ => None,
    }
}

/// Outgoing effective relationships of a resource with an arcrole, sorted by order.
pub fn out_rels(dts: &Dts, from: ResourceId, arcrole: &str) -> Vec<crossfoot_core::RelId> {
    let ep = Endpoint::Resource(from);
    let mut v: Vec<_> = dts
        .from_rels(&ep, arcrole, None)
        .map(|(id, _)| id)
        .collect();
    v.sort_by(|a, b| {
        dts.rel(*a)
            .order
            .partial_cmp(&dts.rel(*b).order)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    v
}

fn bool_att(n: Node<'_>, name: &str) -> bool {
    matches!(n.att(name).map(|s| s.trim()), Some("true") | Some("1"))
}

pub fn build(dts: &Dts) -> Model {
    let mut m = Model {
        tables: Vec::new(),
        breakdowns: HashMap::new(),
        nodes: HashMap::new(),
        aspect_filters: HashMap::new(),
    };
    for (i, r) in dts.resources.iter().enumerate() {
        if &*r.element.ns != TABLE_NS {
            continue;
        }
        let rid = ResourceId(i as u32);
        let n = dts.resource_node(rid);
        let pco = n.att("parentChildOrder").map(|s| s.trim().to_string());
        match &*r.element.local {
            "table" => {
                let mut t = Table {
                    res: rid,
                    link_role: r.link_role.to_string(),
                    parent_child_order: pco,
                    breakdowns: Vec::new(),
                    filters: Vec::new(),
                    params: Vec::new(),
                };
                for id in out_rels(dts, rid, AR_TABLE_BREAKDOWN) {
                    let rel = dts.rel(id);
                    let axis = dts
                        .arc_node(id)
                        .att("axis")
                        .and_then(Axis::parse)
                        .unwrap_or(Axis::X);
                    if let Some(to) = res_of(&rel.to) {
                        t.breakdowns.push((axis, to));
                    }
                }
                for id in out_rels(dts, rid, AR_TABLE_FILTER) {
                    if let Some(to) = res_of(&dts.rel(id).to) {
                        t.filters
                            .push((to, bool_att(dts.arc_node(id), "complement")));
                    }
                }
                for id in out_rels(dts, rid, AR_TABLE_PARAMETER) {
                    let an = dts.arc_node(id);
                    if let (Some(to), Some(name)) = (res_of(&dts.rel(id).to), an.att("name")) {
                        if let Some(q) = an.resolve_qname(name.trim(), false) {
                            t.params.push((q, to));
                        }
                    }
                }
                m.tables.push(t);
            }
            "breakdown" => {
                let children = out_rels(dts, rid, AR_BREAKDOWN_TREE)
                    .into_iter()
                    .filter_map(|id| res_of(&dts.rel(id).to))
                    .collect();
                m.breakdowns.insert(
                    rid,
                    Breakdown {
                        res: rid,
                        parent_child_order: pco,
                        children,
                    },
                );
            }
            "ruleNode" | "conceptRelationshipNode" | "dimensionRelationshipNode" | "aspectNode" => {
                let kind = match &*r.element.local {
                    "ruleNode" => DefKind::Rule,
                    "conceptRelationshipNode" => DefKind::ConceptRel,
                    "dimensionRelationshipNode" => DefKind::DimRel,
                    _ => DefKind::Aspect,
                };
                let children = out_rels(dts, rid, AR_NODE_SUBTREE)
                    .into_iter()
                    .filter_map(|id| res_of(&dts.rel(id).to))
                    .collect();
                if kind == DefKind::Aspect {
                    let f = out_rels(dts, rid, AR_ASPECT_FILTER)
                        .into_iter()
                        .filter_map(|id| {
                            res_of(&dts.rel(id).to)
                                .map(|to| (to, bool_att(dts.arc_node(id), "complement")))
                        })
                        .collect();
                    m.aspect_filters.insert(rid, f);
                }
                m.nodes.insert(
                    rid,
                    DefNode {
                        res: rid,
                        kind,
                        tag_selector: n.att("tagSelector").map(|s| s.trim().to_string()),
                        parent_child_order: pco,
                        is_abstract: bool_att(n, "abstract"),
                        merge: bool_att(n, "merge"),
                        children,
                    },
                );
            }
            _ => {}
        }
    }
    m
}

/// Generic labels of a resource: (role, lang, text) in arc order.
pub fn labels(dts: &Dts, r: ResourceId) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for id in out_rels(dts, r, ELEMENT_LABEL) {
        if let Some(to) = res_of(&dts.rel(id).to) {
            let res = dts.resource(to);
            out.push((
                res.role.as_deref().unwrap_or(GEN_STD_LABEL).to_string(),
                res.lang.as_deref().unwrap_or("").to_string(),
                dts.resource_node(to).string_value().trim().to_string(),
            ));
        }
    }
    out
}

fn lang_ok(l: &str) -> bool {
    l.is_empty() || l.to_ascii_lowercase().starts_with("en")
}

/// The standard-role label (English preferred).
pub fn std_label(dts: &Dts, r: ResourceId) -> Option<String> {
    let ls = labels(dts, r);
    ls.iter()
        .find(|(role, lang, _)| role == GEN_STD_LABEL && lang_ok(lang))
        .or_else(|| ls.iter().find(|(role, _, _)| role == GEN_STD_LABEL))
        .map(|l| l.2.clone())
}

/// Header labels of a definition node: the standard label, then other roles (roles with
/// "code" in their name last).
pub fn header_labels(dts: &Dts, r: ResourceId) -> Vec<String> {
    let ls = labels(dts, r);
    let mut out = Vec::new();
    if let Some(l) = std_label(dts, r) {
        out.push(l);
    }
    let mut others: Vec<&(String, String, String)> = ls
        .iter()
        .filter(|(role, lang, _)| role != GEN_STD_LABEL && (lang_ok(lang) || role.contains("code")))
        .collect();
    others.sort_by_key(|(role, _, _)| {
        role.rsplit('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .contains("code")
    });
    let mut seen: Vec<&str> = Vec::new();
    for (role, _, text) in others {
        if seen.contains(&role.as_str()) {
            continue;
        }
        seen.push(role);
        out.push(text.clone());
    }
    out
}
