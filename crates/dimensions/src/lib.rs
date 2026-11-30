//! crossfoot-dimensions: XBRL Dimensions 1.0 — taxonomy constraints (`xbrldte:*`) and
//! instance dimensional validity (`xbrldie:*`), plus dimension defaults.
//!
//! Contract (frozen): `validate_dts`, `validate_instance`, `defaults`.

use std::collections::HashMap;

use crossfoot_core::{arcrole, Diagnostic, Dts, Endpoint, Instance, QName};

pub mod build;
mod fx;
pub mod index;
mod instance;
mod taxonomy;

/// Taxonomy-level dimensional constraints.
pub fn validate_dts(dts: &Dts) -> Vec<Diagnostic> {
    let ix = build::build(dts);
    let cs = build::Concepts::new(dts);
    taxonomy::validate(dts, &ix, &cs)
}

/// Instance dimensional validity of every item fact.
pub fn validate_instance(dts: &Dts, inst: &Instance) -> Vec<Diagnostic> {
    let ix = build::build(dts);
    let cs = build::Concepts::new(dts);
    instance::validate(dts, inst, &ix, &cs)
}

/// Dimension → default member, from effective dimension-default relationships (the first
/// one wins when a dimension has several, which `validate_dts` reports).
pub fn defaults(dts: &Dts) -> HashMap<QName, QName> {
    let mut out = HashMap::new();
    for (_, r) in dts.relationships(arcrole::DIMENSION_DEFAULT, None) {
        if let (Endpoint::Concept(d), Endpoint::Concept(m)) = (&r.from, &r.to) {
            out.entry(d.clone()).or_insert_with(|| m.clone());
        }
    }
    out
}
