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
    validate_fact_values(dts, inst, &mut out); // xsd-stream block, see below
    out
}

// ---- BEGIN xsd-stream block (added by the XSD workstream; xbrl21 owns this file) ----
/// Schema-validate the lexical value of every non-nil item fact against its concept's type.
fn validate_fact_values(dts: &Dts, inst: &Instance, out: &mut Vec<Diagnostic>) {
    for f in &inst.facts {
        if f.kind != FactKind::Item || f.is_nil {
            continue;
        }
        let (Some(c), Some(fr)) = (dts.concept(&f.concept), f.node) else { continue };
        let Some(ty) = &c.type_name else { continue };
        let n = inst.node(fr);
        if c.is_fraction {
            continue;
        }
        // inline facts: validate the transformed value, not the displayed text
        let mut text = if f.inline.is_some() {
            f.value.clone().unwrap_or_default()
        } else {
            if n.elements().next().is_some() {
                continue; // element content (mixed text items) is validated by content models
            }
            n.string_value()
        };
        if text.is_empty() {
            // an empty element takes the declaration's default/fixed value
            if let Some(d) = dts.schemas.element(&f.concept).and_then(|d| d.default.as_ref().or(d.fixed.as_ref())) {
                text = d.to_string();
            }
        }
        if let Err(e) = dts.schemas.validate_simple(ty, &text, Some(n)) {
            out.push(Diagnostic::error(&e.code, format!("fact {}: {}", f.concept, e.message)).at(n));
        }
    }
}
// ---- END xsd-stream block ----
