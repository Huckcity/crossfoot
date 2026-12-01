//! Public helpers for other crates (the table linkbase processor): evaluate formula filters
//! on facts and XPath expressions with the full XBRL function registry (`xfi:`, `xff:`,
//! custom functions), against an instance.
//!
//! `Evaluator` keeps the XPath view of the instance and the evaluated parameters, so build
//! it once per instance; `filter_matches` and `eval_xpath` are one-shot conveniences.

use std::collections::HashMap;
use std::rc::Rc;

use crossfoot_core::xml::Node;
use crossfoot_core::{Diagnostic, Dts, FactId, Instance, InstanceSource, QName, ResourceId};
use crossfoot_xpath::xdm::atomic::Atomic;
use crossfoot_xpath::xdm::item::Item;
use crossfoot_xpath::XError;

use crate::eval::{EvalState, Proc, Scope, VKind, VB};
use crate::xp;

/// A formula evaluation context over one instance.
pub struct Evaluator<'a> {
    p: Box<Proc<'a>>,
    fid_to_f: HashMap<usize, usize>,
}

fn diag(e: &XError, what: &str) -> Diagnostic {
    Diagnostic::error(&xp::err_code(e), format!("{}: {}", what, e.msg))
}

impl<'a> Evaluator<'a> {
    /// `params`: parameter values supplied by the application, (Clark name, datatype Clark
    /// name, lexical value), overriding the parameters' `select` (as `FormulaOptions`).
    /// Errors from evaluating the DTS's parameters are in `diags()`.
    pub fn new(dts: &'a Dts, inst: &'a Instance, params: &[(String, String, String)]) -> Self {
        let mut p = Proc::new(dts, inst);
        p.overrides = crate::FormulaOptions::with_typed_parameters(params)
            .parameters
            .into_iter()
            .collect();
        p.eval_params();
        let fid_to_f = p
            .facts
            .iter()
            .enumerate()
            .map(|(i, f)| (f.fid, i))
            .collect();
        Evaluator { p, fid_to_f }
    }

    /// Diagnostics raised so far (parameter evaluation, ...).
    pub fn diags(&self) -> Vec<Diagnostic> {
        self.p.diags.borrow().clone()
    }

    fn state(&self, vars: &[(QName, Vec<Item>)]) -> EvalState {
        let mut g = HashMap::new();
        let mut names: Vec<QName> = Vec::new();
        let mut vals: Vec<Option<Rc<Vec<Item>>>> = Vec::new();
        for (n, v) in vars {
            if !g.contains_key(&xp::xq(n)) {
                g.insert(xp::xq(n), names.len());
                names.push(n.clone());
                vals.push(Some(Rc::new(v.clone())));
            }
        }
        let params = self.p.params.borrow();
        for prm in &self.p.model.params {
            if !g.contains_key(&xp::xq(&prm.name)) {
                g.insert(xp::xq(&prm.name), names.len());
                names.push(prm.name.clone());
                vals.push(params.get(&prm.name).cloned());
            }
        }
        EvalState {
            vsi: 5_000_000,
            scope: Rc::new(Scope {
                globals: Rc::new(g),
                names,
            }),
            vals,
            bindings: Vec::new(),
            uaf: HashMap::new(),
            evals: Vec::new(),
            seen: Default::default(),
            exist_count: 0,
            sat: 0,
            unsat: 0,
            messages: Vec::new(),
        }
    }

    /// Facts of the instance that the XPath view covers (items and tuples of the instance
    /// document; for inline instances, of the target document), in document order.
    pub fn facts(&self) -> Vec<FactId> {
        self.p.facts.iter().map(|f| FactId(f.fid as u32)).collect()
    }

    /// Does the filter resource (any XBRL Filters 1.0 / aspect-cover / concept-relation
    /// filter, boolean filters included) accept the fact? Filters that refer to other
    /// variables (matching, relative, sibling, location) never match here.
    pub fn filter_matches(&self, filter: ResourceId, fact: FactId) -> Result<bool, Diagnostic> {
        Ok(!self.filter_facts(filter, &[fact], false)?.is_empty())
    }

    /// The facts among `facts` that the filter accepts (or rejects, when `complement`).
    pub fn filter_facts(
        &self,
        filter: ResourceId,
        facts: &[FactId],
        complement: bool,
    ) -> Result<Vec<FactId>, Diagnostic> {
        let st = self.state(&[]);
        let mut vb = VB {
            name: QName::new("", "filter"),
            slot: usize::MAX,
            kind: VKind::Fact,
            res: filter,
            bind_seq: false,
            fallback: false,
            defined: crate::aspects::model_aspects(true).into_iter().collect(),
            covered: Default::default(),
            fact: None,
            seq: vec![],
        };
        let fs: Vec<usize> = facts
            .iter()
            .filter_map(|f| self.fid_to_f.get(&(f.0 as usize)).copied())
            .collect();
        let r = self
            .p
            .apply_filter(&st, &mut vb, filter, &fs, complement)
            .map_err(|e| diag(&e, "filter"))?;
        Ok(r.into_iter()
            .map(|f| FactId(self.p.facts[f].fid as u32))
            .collect())
    }

    /// Evaluate an XPath 2.0 expression in the static context of `node` (its in-scope
    /// namespaces and base URI) with the XBRL function registry and the DTS's parameters in
    /// scope. `vars` binds further variables; `context` is the context item (default: the
    /// instance's `xbrli:xbrl` element).
    pub fn eval(
        &self,
        node: Node<'_>,
        expr: &str,
        vars: &[(QName, Vec<Item>)],
        context: Option<FactId>,
    ) -> Result<Vec<Item>, Diagnostic> {
        let st = self.state(vars);
        let sc = xp::static_ctx(node, &st.scope.globals, &self.p.fns);
        let x = xp::compile(expr, &sc).map_err(|e| diag(&e, expr))?;
        let item = context
            .and_then(|f| self.fid_to_f.get(&(f.0 as usize)).copied())
            .map(|f| self.p.fact_item(f));
        self.p
            .run_xpath(Some(&st), &x, item)
            .map_err(|e| diag(&e, expr))
    }

    /// `eval` with string results: atomized items' string values.
    pub fn eval_strings(
        &self,
        node: Node<'_>,
        expr: &str,
        vars: &[(QName, Vec<Item>)],
        context: Option<FactId>,
    ) -> Result<Vec<String>, Diagnostic> {
        let v = self.eval(node, expr, vars, context)?;
        let a = crossfoot_xpath::xpath::eval::atomize(&v).map_err(|e| diag(&e, expr))?;
        Ok(a.iter().map(|x| x.to_string_owned()).collect())
    }
}

/// One-shot `Evaluator::filter_matches`. `params`: parameter values by Clark name, each a
/// sequence of `xs:string` values.
pub fn filter_matches(
    dts: &Dts,
    inst: &Instance,
    filter: ResourceId,
    fact: FactId,
    params: &[(String, Vec<String>)],
) -> Result<bool, Diagnostic> {
    let mut e = Evaluator::new(dts, inst, &[]);
    if !params.is_empty() {
        let mut p = Proc::new(dts, inst);
        p.overrides = params
            .iter()
            .map(|(n, vs)| {
                let lits: Vec<String> = vs
                    .iter()
                    .map(|v| format!("'{}'", v.replace('\'', "''")))
                    .collect();
                (n.clone(), format!("({})", lits.join(",")))
            })
            .collect();
        p.eval_params();
        e.p = p;
    }
    e.filter_matches(filter, fact)
}

/// One-shot `Evaluator::eval_strings`. `vars` bind variables to `xs:untypedAtomic` values;
/// with no instance the expression runs against an empty instance.
pub fn eval_xpath(
    dts: &Dts,
    inst: Option<&Instance>,
    node: Node<'_>,
    expr: &str,
    vars: &[(QName, String)],
    context: Option<FactId>,
) -> Result<Vec<String>, Diagnostic> {
    let vars: Vec<(QName, Vec<Item>)> = vars
        .iter()
        .map(|(q, v)| {
            (
                q.clone(),
                vec![Item::Atomic(Atomic::Untyped(Rc::from(&**v)))],
            )
        })
        .collect();
    match inst {
        Some(i) => Evaluator::new(dts, i, &[]).eval_strings(node, expr, &vars, context),
        None => {
            let empty = Instance::new("", InstanceSource::Xml);
            Evaluator::new(dts, &empty, &[]).eval_strings(node, expr, &vars, context)
        }
    }
}
