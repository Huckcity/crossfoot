//! Build the dimensional index from a DTS.

use crossfoot_core::{arcrole, ns, ConceptKind, Dts, Endpoint, QName};

use crate::index::{Ctx, DArc, Index, Kind};

pub fn kind_of(arcrole_uri: &str) -> Option<Kind> {
    Some(match arcrole_uri {
        arcrole::ALL => Kind::All,
        arcrole::NOT_ALL => Kind::NotAll,
        arcrole::HYPERCUBE_DIMENSION => Kind::HypercubeDimension,
        arcrole::DIMENSION_DOMAIN => Kind::DimensionDomain,
        arcrole::DOMAIN_MEMBER => Kind::DomainMember,
        arcrole::DIMENSION_DEFAULT => Kind::DimensionDefault,
        _ => return None,
    })
}

/// Boolean attribute per XML Schema (whitespace collapsed); `None` if absent or invalid.
pub fn xs_bool(v: Option<&str>) -> Option<bool> {
    match v.map(|s| s.trim()) {
        Some("true") | Some("1") => Some(true),
        Some("false") | Some("0") => Some(false),
        _ => None,
    }
}

pub fn concept_index(dts: &Dts, q: &QName) -> Option<u32> {
    dts.concepts.get_index_of(q).map(|i| i as u32)
}

fn endpoint_index(dts: &Dts, e: &Endpoint) -> Option<u32> {
    match e {
        Endpoint::Concept(q) => concept_index(dts, q),
        _ => None,
    }
}

/// Classification of concepts by index.
pub struct Concepts {
    pub kind: Vec<ConceptKind>,
    /// Has an `xbrldt:typedDomainRef` attribute.
    pub typed: Vec<bool>,
}

impl Concepts {
    pub fn new(dts: &Dts) -> Concepts {
        let mut kind = Vec::with_capacity(dts.concepts.len());
        let mut typed = Vec::with_capacity(dts.concepts.len());
        for c in dts.concepts.values() {
            kind.push(c.kind);
            typed.push(
                c.attrs
                    .iter()
                    .any(|(q, _)| q.is(ns::XBRLDT, "typedDomainRef")),
            );
        }
        Concepts { kind, typed }
    }
    /// XDT primary item / domain member: an item that is neither a hypercube nor a dimension.
    pub fn is_primary(&self, c: Option<u32>) -> bool {
        c.map(|c| self.kind[c as usize] == ConceptKind::Item)
            .unwrap_or(false)
    }
    pub fn is_hypercube(&self, c: Option<u32>) -> bool {
        c.map(|c| self.kind[c as usize] == ConceptKind::Hypercube)
            .unwrap_or(false)
    }
    pub fn is_dimension(&self, c: Option<u32>) -> bool {
        c.map(|c| self.kind[c as usize] == ConceptKind::Dimension)
            .unwrap_or(false)
    }
    pub fn is_typed(&self, c: u32) -> bool {
        self.typed[c as usize]
    }
}

/// Build the index of every effective XDT relationship.
pub fn build(dts: &Dts) -> Index {
    let mut ix = Index::new();
    for (key, rels) in &dts.networks {
        let Some(kind) = kind_of(&key.arcrole) else {
            continue;
        };
        let elr = ix.role(&key.link_role);
        for &rid in rels {
            let r = dts.rel(rid);
            let n = dts.arc_node(rid);
            let target_role = n
                .attr(ns::XBRLDT, "targetRole")
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
                .map(|t| ix.role(t));
            let context = match n.attr(ns::XBRLDT, "contextElement").map(|t| t.trim()) {
                Some("segment") => Some(Ctx::Segment),
                Some("scenario") => Some(Ctx::Scenario),
                _ => None,
            };
            let closed = xs_bool(n.attr(ns::XBRLDT, "closed")).unwrap_or(false);
            let usable = xs_bool(n.attr(ns::XBRLDT, "usable")).unwrap_or(true);
            ix.push(DArc {
                rel: rid.0,
                kind,
                elr,
                from: endpoint_index(dts, &r.from),
                to: endpoint_index(dts, &r.to),
                target_role,
                context,
                closed,
                usable,
            });
        }
    }
    ix
}
