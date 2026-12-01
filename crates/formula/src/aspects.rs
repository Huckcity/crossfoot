//! Fact aspects (XBRL Variables 1.0 §2): values, aspect matching and XML s-equality.

use std::collections::BTreeSet;

use crossfoot_core::xml::{Node, NodeKind};
use crossfoot_core::{Context, DimContainer, DimValue, Frag, QName, Unit};

use crate::eval::Proc;

#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Aspect {
    Location,
    Concept,
    Entity,
    Period,
    Unit,
    CSeg,
    CScen,
    NSeg,
    NScen,
    /// All dimensions (pseudo aspect, never matched itself).
    Dims,
    Dim(QName),
}

impl Aspect {
    pub fn from_token(t: &str) -> Option<Aspect> {
        Some(match t {
            "location" => Aspect::Location,
            "concept" => Aspect::Concept,
            "entityIdentifier" | "entity-identifier" => Aspect::Entity,
            "period" => Aspect::Period,
            "unit" => Aspect::Unit,
            "nonXDTSegment" | "non-XDT-segment" => Aspect::NSeg,
            "nonXDTScenario" | "non-XDT-scenario" => Aspect::NScen,
            "dimension" | "dimensions" => Aspect::Dims,
            "segment" | "complete-segment" => Aspect::CSeg,
            "scenario" | "complete-scenario" => Aspect::CScen,
            _ => return None,
        })
    }
}

pub fn model_aspects(dimensional: bool) -> Vec<Aspect> {
    if dimensional {
        vec![
            Aspect::Concept,
            Aspect::Period,
            Aspect::Unit,
            Aspect::Location,
            Aspect::Entity,
            Aspect::Dims,
            Aspect::NSeg,
            Aspect::NScen,
        ]
    } else {
        vec![
            Aspect::Concept,
            Aspect::Period,
            Aspect::Unit,
            Aspect::Location,
            Aspect::Entity,
            Aspect::CSeg,
            Aspect::CScen,
        ]
    }
}

#[derive(Clone, Debug)]
pub enum DV {
    Explicit(QName, DimContainer),
    Default(QName),
    Typed(String, Frag, DimContainer),
}

impl DV {
    pub fn member(&self) -> Option<&QName> {
        match self {
            DV::Explicit(q, _) | DV::Default(q) => Some(q),
            DV::Typed(..) => None,
        }
    }
}

/// Is a node ignorable for s-equality (comments, PIs, whitespace text)?
fn ignorable(n: &Node<'_>) -> bool {
    match n.kind() {
        NodeKind::Comment | NodeKind::ProcessingInstruction => true,
        NodeKind::Text => n.text().map(|t| t.trim().is_empty()).unwrap_or(true),
        _ => false,
    }
}

/// Structural equality of two XML subtrees (names, attributes, text), the way XBRL s-equal
/// compares segment/scenario content.
pub fn xml_eq(a: Node<'_>, b: Node<'_>) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    match a.kind() {
        NodeKind::Text => {
            let (x, y) = (a.text().unwrap_or("").trim(), b.text().unwrap_or("").trim());
            if x == y {
                return true;
            }
            if let (Ok(p), Ok(q)) = (x.parse::<f64>(), y.parse::<f64>()) {
                return p == q;
            }
            if x.contains(':') && y.contains(':') {
                if let (Some(pa), Some(pb)) = (a.parent_element(), b.parent_element()) {
                    if let (Some(qa), Some(qb)) = (
                        crate::xp::resolve_qname(pa, x),
                        crate::xp::resolve_qname(pb, y),
                    ) {
                        return qa == qb;
                    }
                }
            }
            false
        }
        NodeKind::Element => {
            if a.name() != b.name() {
                return false;
            }
            let aa: Vec<_> = a
                .attributes()
                .iter()
                .filter(|x| {
                    &*x.name.ns != crossfoot_core::ns::XSI || &*x.name.local != "schemaLocation"
                })
                .collect();
            let ba: Vec<_> = b
                .attributes()
                .iter()
                .filter(|x| {
                    &*x.name.ns != crossfoot_core::ns::XSI || &*x.name.local != "schemaLocation"
                })
                .collect();
            if aa.len() != ba.len() {
                return false;
            }
            for x in &aa {
                match ba.iter().find(|y| y.name == x.name) {
                    Some(y)
                        if y.value.trim() == x.value.trim()
                            || num_eq(&x.value, &y.value)
                            || qname_attr_eq(a, &x.value, b, &y.value) => {}
                    _ => return false,
                }
            }
            let ac: Vec<_> = a.children().filter(|c| !ignorable(c)).collect();
            let bc: Vec<_> = b.children().filter(|c| !ignorable(c)).collect();
            if ac.len() != bc.len() {
                // text split across nodes: compare string values of simple content
                if ac.iter().all(|c| c.kind() == NodeKind::Text)
                    && bc.iter().all(|c| c.kind() == NodeKind::Text)
                {
                    return a.string_value().trim() == b.string_value().trim();
                }
                return false;
            }
            ac.iter().zip(bc.iter()).all(|(x, y)| xml_eq(*x, *y))
        }
        _ => true,
    }
}

fn num_eq(a: &str, b: &str) -> bool {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => x == y && !x.is_nan(),
        _ => false,
    }
}

fn qname_attr_eq(a: Node<'_>, av: &str, b: Node<'_>, bv: &str) -> bool {
    match (
        crate::xp::resolve_qname(a, av),
        crate::xp::resolve_qname(b, bv),
    ) {
        (Some(x), Some(y)) => av.contains(':') && bv.contains(':') && x == y,
        _ => false,
    }
}

pub fn units_equal(a: Option<&Unit>, b: Option<&Unit>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let mut an = a.numerator.clone();
            let mut bn = b.numerator.clone();
            let mut ad = a.denominator.clone();
            let mut bd = b.denominator.clone();
            an.sort_by_key(|q| q.clark());
            bn.sort_by_key(|q| q.clark());
            ad.sort_by_key(|q| q.clark());
            bd.sort_by_key(|q| q.clark());
            an == bn && ad == bd
        }
        _ => false,
    }
}

impl<'a> Proc<'a> {
    pub fn ctx_of(&self, f: usize) -> Option<&'a Context> {
        let fi = &self.facts[f];
        fi.ctx.map(|i| &self.inst.contexts[i])
    }
    pub fn unit_of(&self, f: usize) -> Option<&'a Unit> {
        let fi = &self.facts[f];
        fi.unit.map(|i| &self.inst.units[i])
    }

    pub fn dim_value(&self, f: usize, dim: &QName) -> Option<DV> {
        let ctx = self.ctx_of(f)?;
        for d in &ctx.dims {
            match d {
                DimValue::Explicit {
                    dimension,
                    member,
                    container,
                } if dimension == dim => return Some(DV::Explicit(member.clone(), *container)),
                DimValue::Typed {
                    dimension,
                    value,
                    canonical,
                    container,
                } if dimension == dim => {
                    return Some(DV::Typed(canonical.clone(), *value, *container))
                }
                _ => {}
            }
        }
        self.dim_defaults.get(dim).map(|m| DV::Default(m.clone()))
    }

    /// Dimension aspects of an item fact: dimensions in its context plus defaulted ones.
    pub fn dim_aspects(&self, f: usize) -> BTreeSet<QName> {
        let mut s: BTreeSet<QName> = self.dim_defaults.keys().cloned().collect();
        if let Some(ctx) = self.ctx_of(f) {
            for d in &ctx.dims {
                s.insert(d.dimension().clone());
            }
        }
        s
    }

    /// Non-dimensional children of the segment (`seg`) or scenario.
    pub fn non_dim_nodes(&self, f: usize, seg: bool) -> Vec<Node<'a>> {
        let Some(ctx) = self.ctx_of(f) else {
            return vec![];
        };
        let frag = if seg { ctx.segment } else { ctx.scenario };
        let Some(fr) = frag else { return vec![] };
        self.inst
            .node(fr)
            .elements()
            .filter(|e| &*e.name().ns != crossfoot_core::ns::XBRLDI)
            .collect()
    }

    pub fn container_node(&self, f: usize, seg: bool) -> Option<Node<'a>> {
        let ctx = self.ctx_of(f)?;
        let frag = if seg { ctx.segment } else { ctx.scenario };
        frag.map(|fr| self.inst.node(fr))
    }

    pub fn is_tuple(&self, f: usize) -> bool {
        self.facts[f].tuple
    }

    pub fn aspect_match(&self, f1: Option<usize>, f2: usize, a: &Aspect) -> bool {
        let Some(f1) = f1 else { return false };
        if f1 == f2 {
            return true;
        }
        match a {
            Aspect::Location => return self.facts[f1].parent_x == self.facts[f2].parent_x,
            Aspect::Concept => return self.facts[f1].concept == self.facts[f2].concept,
            _ => {}
        }
        if self.is_tuple(f1) || self.is_tuple(f2) {
            return self.is_tuple(f1) && self.is_tuple(f2);
        }
        if *a == Aspect::Unit {
            return units_equal(self.unit_of(f1), self.unit_of(f2));
        }
        let (Some(c1), Some(c2)) = (self.ctx_of(f1), self.ctx_of(f2)) else {
            return false;
        };
        if std::ptr::eq(c1, c2) {
            return true;
        }
        match a {
            Aspect::Period => c1.period == c2.period,
            Aspect::Entity => {
                c1.entity_scheme == c2.entity_scheme && c1.entity_id.trim() == c2.entity_id.trim()
            }
            Aspect::CSeg | Aspect::CScen => {
                let seg = *a == Aspect::CSeg;
                match (self.container_node(f1, seg), self.container_node(f2, seg)) {
                    (None, None) => true,
                    (Some(x), Some(y)) => xml_eq(x, y),
                    (Some(x), None) | (None, Some(x)) => x.elements().next().is_none(),
                }
            }
            Aspect::NSeg | Aspect::NScen => {
                let seg = *a == Aspect::NSeg;
                let x = self.non_dim_nodes(f1, seg);
                let y = self.non_dim_nodes(f2, seg);
                x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| xml_eq(*p, *q))
            }
            Aspect::Dim(d) => self.dv_eq(self.dim_value(f1, d), self.dim_value(f2, d)),
            Aspect::Dims => true,
            _ => true,
        }
    }

    pub fn aspects_match(&self, f1: Option<usize>, f2: usize, aspects: &[Aspect]) -> bool {
        if f1 == Some(f2) {
            return true;
        }
        aspects.iter().all(|a| self.aspect_match(f1, f2, a))
    }
}

impl<'a> Proc<'a> {
    pub fn dv_eq(&self, a: Option<DV>, b: Option<DV>) -> bool {
        match (&a, &b) {
            (Some(DV::Typed(x, fa, _)), Some(DV::Typed(y, fb, _))) => {
                if x == y {
                    return true;
                }
                let na = self.inst.node(*fa).elements().next();
                let nb = self.inst.node(*fb).elements().next();
                match (na, nb) {
                    (Some(p), Some(q)) => xml_eq(p, q),
                    _ => false,
                }
            }
            _ => dv_match(a, b),
        }
    }
}

pub fn dv_match(a: Option<DV>, b: Option<DV>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(DV::Typed(x, ..)), Some(DV::Typed(y, ..))) => x == y,
        (Some(DV::Typed(..)), _) | (_, Some(DV::Typed(..))) => false,
        (Some(x), Some(y)) => x.member() == y.member(),
        _ => false,
    }
}
