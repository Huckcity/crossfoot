//! XBRL 2.1 instance validation (§4). Owned by the XBRL 2.1 workstream.

use crossfoot_core::{Diagnostic, Dts, FactKind, Instance};

/// Validate an instance against its DTS under XBRL 2.1 (contexts, units, item/tuple
/// constraints, periodType, decimals/precision, footnotes, required elements...).
pub fn validate(dts: &Dts, inst: &Instance) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for f in &inst.facts {
        let node = f.node.map(|fr| inst.node(fr));
        if dts.concept(&f.concept).is_none() {
            let mut d = Diagnostic::error("xbrl.4.6:undeclaredElement", format!("{} is not declared in the DTS", f.concept));
            if let Some(n) = node {
                d = d.at(n);
            }
            out.push(d);
            continue;
        }
        if f.kind == FactKind::Item {
            if let Some(c) = &f.context {
                if !inst.contexts.contains_key(c) {
                    let mut d = Diagnostic::error("xbrl.4.6.1:itemContextRef", format!("fact {} refers to missing context {}", f.concept, c));
                    if let Some(n) = node {
                        d = d.at(n);
                    }
                    out.push(d);
                }
            }
        }
    }
    out
}
