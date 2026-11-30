//! crossfoot-dimensions: XBRL Dimensions 1.0 — taxonomy constraints (`xbrldte:*`) and
//! instance dimensional validity (`xbrldie:*`), plus dimension defaults.
//!
//! Contract (frozen): `validate_dts`, `validate_instance`, `defaults`.

use std::collections::HashMap;

use crossfoot_core::{arcrole, Diagnostic, Dts, Endpoint, Instance, QName};

/// Taxonomy-level dimensional constraints.
pub fn validate_dts(_dts: &Dts) -> Vec<Diagnostic> {
    Vec::new()
}

/// Instance dimensional validity of every item fact.
pub fn validate_instance(_dts: &Dts, _inst: &Instance) -> Vec<Diagnostic> {
    Vec::new()
}

/// Dimension → default member, from effective dimension-default relationships.
pub fn defaults(dts: &Dts) -> HashMap<QName, QName> {
    let mut out = HashMap::new();
    for (_, r) in dts.relationships(arcrole::DIMENSION_DEFAULT, None) {
        if let (Endpoint::Concept(d), Endpoint::Concept(m)) = (&r.from, &r.to) {
            out.insert(d.clone(), m.clone());
        }
    }
    out
}
