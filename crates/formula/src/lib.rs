//! crossfoot-formula: XBRL Formula 1.0 — variable sets, filters, value/existence/consistency
//! assertions, formulas producing output facts, custom functions, assertion severity.
//!
//! Contract (frozen): `FormulaOptions`, `FormulaResult`, `AssertionResult`, `run`,
//! `validate_linkbases`.

#![allow(clippy::map_entry, clippy::type_complexity, clippy::too_many_arguments)]

mod api;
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
mod target;
mod xp;

pub use api::{eval_xpath, filter_matches, Evaluator};
use crossfoot_core::{Diagnostic, Dts, Instance};

#[derive(Clone, Debug, Default)]
pub struct FormulaOptions {
    /// Parameter overrides: Clark name → XPath expression value.
    pub parameters: Vec<(String, String)>,
    /// Stop after this many assertion evaluations (0 = unlimited).
    pub max_evaluations: usize,
}

impl FormulaOptions {
    /// Options carrying typed parameter values supplied by an application: (Clark name,
    /// datatype Clark name, lexical value). Each becomes a constructor call
    /// (`Q{ns}type('value')`) evaluated in place of the parameter's `select`.
    pub fn with_typed_parameters(params: &[(String, String, String)]) -> FormulaOptions {
        FormulaOptions {
            parameters: params
                .iter()
                .map(|(n, t, v)| (n.clone(), typed_parameter_expr(t, v)))
                .collect(),
            ..Default::default()
        }
    }
}

/// XPath expression for a typed external parameter value.
pub fn typed_parameter_expr(datatype: &str, value: &str) -> String {
    let lit = format!("'{}'", value.replace('\'', "''"));
    let t = datatype.trim();
    if t.is_empty() {
        return lit;
    }
    match t.strip_prefix('{').and_then(|r| r.split_once('}')) {
        Some((ns, local)) => format!("Q{{{}}}{}({})", ns, local, lit),
        None => format!("{}({})", t, lit),
    }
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
pub fn run(dts: &Dts, inst: &Instance, opts: &FormulaOptions) -> FormulaResult {
    if !has_formula(dts) {
        return FormulaResult::default();
    }
    if statics::validate(dts).iter().any(|d| d.is_error()) {
        return FormulaResult::default();
    }
    let mut p = eval::Proc::new(dts, inst);
    p.overrides = opts.parameters.iter().cloned().collect();
    p.max_evaluations = opts.max_evaluations;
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

#[cfg(test)]
mod tests {
    #[test]
    fn typed_parameter_expressions() {
        assert_eq!(
            super::typed_parameter_expr("{http://www.w3.org/2001/XMLSchema}date", "1984-02-29"),
            "Q{http://www.w3.org/2001/XMLSchema}date('1984-02-29')"
        );
        assert_eq!(super::typed_parameter_expr("", "it's"), "'it''s'");
        let o = super::FormulaOptions::with_typed_parameters(&[(
            "p".into(),
            "{http://www.w3.org/2001/XMLSchema}string".into(),
            "hello".into(),
        )]);
        assert_eq!(o.parameters[0].0, "p");
    }
}
