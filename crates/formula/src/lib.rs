//! crossfoot-formula: XBRL Formula 1.0 — variable sets, filters, value/existence/consistency
//! assertions, formulas producing output facts, custom functions, assertion severity.
//!
//! Contract (frozen): `FormulaOptions`, `FormulaResult`, `AssertionResult`, `run`,
//! `validate_linkbases`.

#![allow(clippy::map_entry, clippy::type_complexity, clippy::too_many_arguments)]

mod aspects;
mod deps;
mod eval;
mod filters;
mod functions;
mod messages;
mod model;
mod output;
mod relations;
mod statics;
mod xp;

use crossfoot_core::{Diagnostic, Dts, Instance};

#[derive(Clone, Debug, Default)]
pub struct FormulaOptions {
    /// Parameter overrides: Clark name → XPath expression value.
    pub parameters: Vec<(String, String)>,
    /// Stop after this many assertion evaluations (0 = unlimited).
    pub max_evaluations: usize,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct AssertionResult {
    pub assertion: String,
    pub id: Option<String>,
    pub satisfied: usize,
    pub not_satisfied: usize,
    pub messages: Vec<String>,
}

#[derive(Default)]
pub struct FormulaResult {
    pub diags: Vec<Diagnostic>,
    pub assertions: Vec<AssertionResult>,
    /// Output instance from formulas (serialized XBRL), when any formula produced facts.
    pub output_instance: Option<String>,
}

/// Does the DTS contain any formula linkbase resources?
fn has_formula(dts: &Dts) -> bool {
    dts.resources.iter().any(|r| {
        model::is_formula_ns(&r.element.ns)
            && !matches!(
                &*r.element.ns,
                crossfoot_core::ns::GEN_LABEL | crossfoot_core::ns::GEN_REFERENCE
            )
    })
}

/// Static validation of formula linkbases (`xbrlfe:*`, `xbrlve:*`, ...).
pub fn validate_linkbases(dts: &Dts) -> Vec<Diagnostic> {
    if !has_formula(dts) {
        return Vec::new();
    }
    statics::validate(dts)
}

/// Evaluate all formulas and assertions of the DTS against an instance.
pub fn run(dts: &Dts, inst: &Instance, _opts: &FormulaOptions) -> FormulaResult {
    if !has_formula(dts) {
        return FormulaResult::default();
    }
    if statics::validate(dts).iter().any(|d| d.is_error()) {
        return FormulaResult::default();
    }
    let p = eval::Proc::new(dts, inst);
    p.run();
    let mut res = FormulaResult {
        diags: p.diags.borrow().clone(),
        ..Default::default()
    };
    for (r, s, n, msgs) in p.results.borrow().iter() {
        let rr = dts.resource(*r);
        res.assertions.push(AssertionResult {
            assertion: rr.xlabel.to_string(),
            id: rr.id.as_ref().map(|s| s.to_string()),
            satisfied: *s,
            not_satisfied: *n,
            messages: msgs.clone(),
        });
    }
    for (ca, _) in &p.model.consistency {
        let c = p.consis.borrow();
        let (s, n, m) = c.get(ca).cloned().unwrap_or((0, 0, vec![]));
        let rr = dts.resource(*ca);
        res.assertions.push(AssertionResult {
            assertion: rr.xlabel.to_string(),
            id: rr.id.as_ref().map(|s| s.to_string()),
            satisfied: s,
            not_satisfied: n,
            messages: m,
        });
    }
    let out = p.out.borrow();
    if !out.is_empty() {
        res.output_instance = Some(output::serialize(&p, &out));
    }
    res
}
