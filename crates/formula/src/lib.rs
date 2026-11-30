//! crossfoot-formula: XBRL Formula 1.0 — variable sets, filters, value/existence/consistency
//! assertions, formulas producing output facts, custom functions, assertion severity.
//!
//! Contract (frozen): `FormulaOptions`, `FormulaResult`, `AssertionResult`, `run`,
//! `validate_linkbases`.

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

/// Static validation of formula linkbases (`xbrlfe:*`, `xbrlve:*`, ...).
pub fn validate_linkbases(_dts: &Dts) -> Vec<Diagnostic> {
    Vec::new()
}

/// Evaluate all formulas and assertions of the DTS against an instance.
pub fn run(_dts: &Dts, _inst: &Instance, _opts: &FormulaOptions) -> FormulaResult {
    FormulaResult::default()
}
