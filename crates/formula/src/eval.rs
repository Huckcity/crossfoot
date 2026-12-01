//! The formula processor: parameters, variable-set evaluation (binding, filtering, implicit
//! filtering, fallback, preconditions), value/existence assertions and formulas.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crossfoot_core::xml::Node;
use crossfoot_core::{Diagnostic, Dts, FactKind, Instance, QName, ResourceId};
use crossfoot_xpath::xdm::atomic::{Atomic, AT};
use crossfoot_xpath::xdm::item::{Item, Seq};
use crossfoot_xpath::xml::tree::{self as xt, NodeRef};
use crossfoot_xpath::xpath::eval::{Ctx, DynEnv, Extension, GlobalSlot};
use crossfoot_xpath::xpath::XPath;
use crossfoot_xpath::{XError, XResult};

use crate::aspects::{model_aspects, Aspect};
use crate::model::*;
use crate::output::OutFact;
use crate::xp::{self, XQ};

pub struct FInfo {
    pub fid: usize,
    pub x: u32,
    pub concept: QName,
    pub tuple: bool,
    pub nil: bool,
    pub ctx: Option<usize>,
    pub unit: Option<usize>,
    pub parent_x: u32,
}

pub struct Scope {
    pub globals: Rc<HashMap<XQ, usize>>,
    pub names: Vec<QName>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VKind {
    Fact,
    General,
    Param,
}

#[derive(Clone, Debug)]
pub struct VB {
    pub name: QName,
    pub slot: usize,
    pub kind: VKind,
    pub res: ResourceId,
    pub bind_seq: bool,
    pub fallback: bool,
    pub defined: HashSet<Aspect>,
    pub covered: HashSet<Aspect>,
    pub fact: Option<usize>,
    pub seq: Vec<usize>,
}

impl VB {
    pub fn uncovered(&self, a: &Aspect) -> bool {
        self.defined.contains(a) && !self.covered.contains(a)
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Matchable {
    F(usize),
    S(Vec<usize>),
}

pub enum Yield {
    Fact(usize),
    Seq(Vec<usize>),
    Value(Seq),
}

pub struct EvalState {
    pub vsi: usize,
    pub scope: Rc<Scope>,
    pub vals: Vec<Option<Rc<Seq>>>,
    pub bindings: Vec<VB>,
    pub uaf: HashMap<Aspect, Option<usize>>,
    pub evals: Vec<Vec<(usize, Option<Matchable>)>>,
    /// Every (slot, bound value) of `evals`, for a quick "not a duplicate" answer.
    pub seen: HashSet<(usize, Matchable)>,
    pub exist_count: usize,
    pub sat: usize,
    pub unsat: usize,
    pub messages: Vec<String>,
}

pub enum FnDef {
    Xfi(&'static str),
    Custom(usize),
}

pub struct Proc<'a> {
    pub dts: &'a Dts,
    pub inst: &'a Instance,
    pub model: Model,
    pub tree: Rc<xt::Document>,
    pub map: Vec<u32>,
    pub facts: Vec<FInfo>,
    pub x2fact: HashMap<u32, usize>,
    pub ctx_x: Vec<u32>,
    pub unit_x: Vec<u32>,
    pub dim_defaults: HashMap<QName, QName>,
    pub dims_universe: BTreeSet<QName>,
    pub env: Rc<DynEnv>,
    pub ext: RefCell<Option<Rc<dyn Extension>>>,
    pub fns: Rc<HashMap<(XQ, usize), usize>>,
    pub fn_defs: Vec<FnDef>,
    pub params: RefCell<HashMap<QName, Rc<Seq>>>,
    pub param_scope: Rc<Scope>,
    pub diags: RefCell<Vec<Diagnostic>>,
    pub results: RefCell<Vec<(ResourceId, usize, usize, Vec<String>)>>,
    pub out: RefCell<Vec<OutFact>>,
    pub consis: RefCell<HashMap<ResourceId, (usize, usize, Vec<String>)>>,
    pub rel_tree: RefCell<Option<Rc<xt::Document>>>,
    pub cache: RefCell<HashMap<(usize, usize, u32, String), Rc<XPath>>>,
    pub cur: Cell<*const EvalState>,
    pub depth: Cell<usize>,
    /// Externally supplied parameter values: Clark name → XPath expression.
    pub overrides: HashMap<String, String>,
    /// Facts by concept.
    pub by_concept: HashMap<QName, Vec<usize>>,
    /// Variables (by variable set) whose filters reference no other variable.
    pub no_deps: RefCell<HashMap<(usize, ResourceId), bool>>,
    pub res_refs: RefCell<HashMap<ResourceId, Rc<BTreeSet<QName>>>>,
    /// Filter results of variables with no dependencies: facts, aspects defined, covered.
    pub filtered:
        RefCell<HashMap<(usize, ResourceId), (Rc<Vec<usize>>, HashSet<Aspect>, HashSet<Aspect>)>>,
    /// Implicit-filter indexes over cached filter results: aspect-value signature → facts.
    pub implicit_index:
        RefCell<HashMap<(usize, ResourceId, Vec<Aspect>), Rc<HashMap<Vec<u32>, Vec<usize>>>>>,
    /// Interned aspect values (see `aspect_id`).
    pub aspect_ids: RefCell<HashMap<(usize, Aspect), u32>>,
    /// Typed dimensions with a custom equality definition (via their typed domain element).
    pub eq_defs: HashMap<QName, ResourceId>,
    pub interned: RefCell<HashMap<String, u32>>,
    pub max_evaluations: usize,
}

/// Extension hook: dispatches XPath extension-function calls to the processor.
pub struct FormulaExt {
    pub p: *const (),
}

impl Extension for FormulaExt {
    fn call(&self, ctx: &mut Ctx, idx: usize, args: Vec<Seq>) -> XResult<Seq> {
        // SAFETY: the processor outlives every XPath evaluation it starts (see `Proc::run_xpath`).
        let p = unsafe { &*(self.p as *const Proc<'_>) };
        p.call_fn(ctx, idx, args)
    }
    fn lookup(&self, q: &XQ, arity: usize) -> Option<usize> {
        let p = unsafe { &*(self.p as *const Proc<'_>) };
        p.fns.get(&(q.clone(), arity)).copied()
    }
}

pub fn err(code: &str, msg: impl Into<String>) -> XError {
    let (p, l) = code.split_once(':').unwrap_or(("err", code));
    let ns = match p {
        "xbrlfe" => "http://xbrl.org/2008/formula/error",
        "xbrlve" => "http://xbrl.org/2008/variable/error",
        "xfie" => "http://www.xbrl.org/2008/function/instance/error",
        "xffe" => "http://www.xbrl.org/2010/function/formula/error",
        _ => "http://xbrl.org/error",
    };
    if p == "err" {
        return XError::new(l, msg);
    }
    XError::with_qname(xt::QName::new(Some(p), Some(ns), l), msg)
}

impl<'a> Proc<'a> {
    pub fn new(dts: &'a Dts, inst: &'a Instance) -> Box<Proc<'a>> {
        let model = Model::load(dts);
        let default_text = |n: Node<'_>| {
            if n.attr(crossfoot_core::ns::XSI, "nil").is_some() {
                return None;
            }
            let e = dts.schemas.element(n.name())?;
            e.default
                .as_ref()
                .or(e.fixed.as_ref())
                .map(|v| v.to_string())
        };
        let inline = matches!(inst.source, crossfoot_core::InstanceSource::Inline { .. });
        let (tree, map, fact_x) = match inst.docs.first() {
            Some(_) if inline => crate::target::build(inst, &default_text),
            Some(d) => {
                let (t, m) = xp::build_tree_with(d, &default_text);
                (t, m, HashMap::new())
            }
            None => {
                let mut b = xt::TreeBuilder::new();
                b.start_document();
                b.end_document();
                (b.finish(), vec![0], HashMap::new())
            }
        };
        let mut facts = Vec::new();
        let mut x2fact = HashMap::new();
        for (fid, f) in inst.facts.iter().enumerate() {
            let x = if inline {
                fact_x.get(&fid).copied().unwrap_or(xp::NONE)
            } else {
                let Some(fr) = f.node else { continue };
                if fr.doc != 0 {
                    continue;
                }
                map.get(fr.node.0 as usize).copied().unwrap_or(xp::NONE)
            };
            if x == xp::NONE {
                continue;
            }
            let parent_x = tree.node(x).parent().map(|p| p.idx).unwrap_or(xp::NONE);
            x2fact.insert(x, facts.len());
            facts.push(FInfo {
                fid,
                x,
                concept: f.concept.clone(),
                tuple: f.kind == FactKind::Tuple,
                nil: f.is_nil,
                ctx: f
                    .context
                    .as_ref()
                    .and_then(|c| inst.contexts.get_index_of(c)),
                unit: f.unit.as_ref().and_then(|u| inst.units.get_index_of(u)),
                parent_x,
            });
        }
        let ctx_x = inst
            .contexts
            .values()
            .map(|c| {
                c.node
                    .filter(|f| f.doc == 0)
                    .map(|f| map[f.node.0 as usize])
                    .unwrap_or(xp::NONE)
            })
            .collect();
        let unit_x = inst
            .units
            .values()
            .map(|c| {
                c.node
                    .filter(|f| f.doc == 0)
                    .map(|f| map[f.node.0 as usize])
                    .unwrap_or(xp::NONE)
            })
            .collect();
        let mut dim_defaults = HashMap::new();
        for (_, r) in dts.relationships(crossfoot_core::arcrole::DIMENSION_DEFAULT, None) {
            if let (crossfoot_core::Endpoint::Concept(d), crossfoot_core::Endpoint::Concept(m)) =
                (&r.from, &r.to)
            {
                dim_defaults.insert(d.clone(), m.clone());
            }
        }
        let mut dims_universe: BTreeSet<QName> = dim_defaults.keys().cloned().collect();
        for c in inst.contexts.values() {
            for d in &c.dims {
                dims_universe.insert(d.dimension().clone());
            }
        }
        // type annotations so facts and QName-valued elements atomize to their schema types
        {
            let mut types = tree.types.borrow_mut();
            for (fi, f) in facts.iter().enumerate() {
                if f.tuple {
                    types.insert(f.x, AT::AnyType);
                    continue;
                }
                let _ = fi;
                let at = concept_atomic_type(dts, &f.concept).or_else(|| {
                    let t = dts.concept(&f.concept)?.type_name.clone()?;
                    let v = inst.facts[f.fid].value.as_deref()?;
                    union_member_atomic(dts, &t, v.trim(), 0)
                });
                if let Some(at) = at {
                    types.insert(f.x, at);
                }
            }
            for (i, n) in tree.nodes.iter().enumerate() {
                if let Some(name) = &n.name {
                    if n.kind == xt::NodeKind::Element {
                        let ns = name.ns_str();
                        if (ns == crossfoot_core::ns::XBRLI && &*name.local == "measure")
                            || (ns == crossfoot_core::ns::XBRLDI
                                && &*name.local == "explicitMember")
                        {
                            types.insert(i as u32, AT::QName);
                        }
                    } else if n.kind == xt::NodeKind::Attribute
                        && &*name.local == "dimension"
                        && name.ns_str().is_empty()
                    {
                        let p = n.parent as usize;
                        if let Some(pn) = tree.nodes.get(p).and_then(|x| x.name.as_ref()) {
                            if pn.ns_str() == crossfoot_core::ns::XBRLDI {
                                types.insert(i as u32, AT::QName);
                            }
                        }
                    }
                }
            }
            // typed dimension member values
            for c in inst.contexts.values() {
                for d in &c.dims {
                    if let crossfoot_core::DimValue::Typed { value, .. } = d {
                        if value.doc != 0 {
                            continue;
                        }
                        let n = inst.node(*value);
                        for ch in n.descendants().filter(|d| d.is_element()) {
                            if ch.id == n.id {
                                continue;
                            }
                            let at = element_atomic_type(dts, ch.name()).or_else(|| {
                                let t = dts.schemas.element(ch.name())?.type_name.clone()?;
                                union_member_atomic(dts, &t, ch.string_value().trim(), 0)
                            });
                            if let Some(at) = at {
                                let x = map[ch.id.0 as usize];
                                if x != xp::NONE {
                                    types.insert(x, at);
                                }
                            }
                        }
                    }
                }
            }
        }
        // custom equality definitions: typed domain element -> equalityDefinition
        let mut by_domain: HashMap<QName, ResourceId> = HashMap::new();
        for (_, r) in dts.relationships(AR_EQUALITY_DEF, None) {
            let dom = match &r.from {
                crossfoot_core::Endpoint::Concept(q) => Some(q.clone()),
                crossfoot_core::Endpoint::Element(d, n) => {
                    let el = dts.node(*d, *n);
                    let tns = el
                        .ancestors()
                        .find(|a| a.local() == "schema")
                        .and_then(|s| s.att("targetNamespace"))
                        .unwrap_or("");
                    el.att("name").map(|nm| QName::new(tns, nm.trim()))
                }
                _ => None,
            };
            let to = match &r.to {
                crossfoot_core::Endpoint::Resource(t) => Some(*t),
                crossfoot_core::Endpoint::Element(d, n) => model.res_index.get(&(*d, *n)).copied(),
                _ => None,
            };
            if let (Some(dom), Some(to)) = (dom, to) {
                by_domain.entry(dom).or_insert(to);
            }
        }
        let mut eq_defs: HashMap<QName, ResourceId> = HashMap::new();
        if !by_domain.is_empty() {
            for (q, c) in dts.concepts.iter() {
                if let Some(t) = c.typed_domain.as_ref().and_then(|d| by_domain.get(d)) {
                    eq_defs.insert(q.clone(), *t);
                }
            }
        }
        let mut by_concept: HashMap<QName, Vec<usize>> = HashMap::new();
        for (i, f) in facts.iter().enumerate() {
            by_concept.entry(f.concept.clone()).or_default().push(i);
        }
        let env = Rc::new(DynEnv::new());
        let (fns, fn_defs) = crate::functions::registry(&model, dts);
        let mut pg = HashMap::new();
        let mut names = Vec::new();
        for p in &model.params {
            if !pg.contains_key(&xp::xq(&p.name)) {
                pg.insert(xp::xq(&p.name), names.len());
                names.push(p.name.clone());
            }
        }
        let p = Box::new(Proc {
            dts,
            inst,
            model,
            tree,
            map,
            facts,
            x2fact,
            ctx_x,
            unit_x,
            dim_defaults,
            dims_universe,
            env,
            ext: RefCell::new(None),
            fns: Rc::new(fns),
            fn_defs,
            params: RefCell::new(HashMap::new()),
            param_scope: Rc::new(Scope {
                globals: Rc::new(pg),
                names,
            }),
            diags: RefCell::new(Vec::new()),
            results: RefCell::new(Vec::new()),
            out: RefCell::new(Vec::new()),
            consis: RefCell::new(HashMap::new()),
            rel_tree: RefCell::new(None),
            cache: RefCell::new(HashMap::new()),
            cur: Cell::new(std::ptr::null()),
            depth: Cell::new(0),
            overrides: HashMap::new(),
            max_evaluations: 0,
            by_concept,
            no_deps: RefCell::new(HashMap::new()),
            res_refs: RefCell::new(HashMap::new()),
            filtered: RefCell::new(HashMap::new()),
            implicit_index: RefCell::new(HashMap::new()),
            aspect_ids: RefCell::new(HashMap::new()),
            eq_defs,
            interned: RefCell::new(HashMap::new()),
        });
        let ptr = &*p as *const Proc<'_> as *const ();
        *p.ext.borrow_mut() = Some(Rc::new(FormulaExt { p: ptr }));
        p
    }

    pub fn error(&self, code: &str, msg: impl Into<String>) {
        self.diags.borrow_mut().push(Diagnostic::error(code, msg));
    }

    pub fn xerror(&self, e: &XError, what: &str) {
        let code = xp::err_code(e);
        self.error(&code, format!("{}: {}", what, e.msg));
    }

    pub fn res_node(&self, r: ResourceId) -> Node<'a> {
        self.dts.resource_node(r)
    }

    pub fn res_label(&self, r: ResourceId) -> String {
        let res = self.dts.resource(r);
        res.id
            .as_deref()
            .map(|s| s.to_string())
            .unwrap_or_else(|| res.xlabel.to_string())
    }

    pub fn fact_item(&self, f: usize) -> Item {
        Item::Node(self.tree.node(self.facts[f].x))
    }

    pub fn node_fact(&self, n: &NodeRef) -> Option<usize> {
        if !Rc::ptr_eq(&n.doc, &self.tree) || n.sub != 0 {
            return None;
        }
        self.x2fact.get(&n.idx).copied()
    }

    pub fn root_item(&self) -> Item {
        let root = self.tree.root();
        let el = root
            .children()
            .find(|c| c.kind() == xt::NodeKind::Element)
            .unwrap_or(root);
        Item::Node(el)
    }

    // ---------------------------------------------------------------- XPath plumbing

    pub fn compile_in(
        &self,
        scope_id: usize,
        scope: &Scope,
        node: Node<'_>,
        expr: &str,
    ) -> XResult<Rc<XPath>> {
        let key = (
            scope_id,
            node.doc as *const _ as usize,
            node.id.0,
            expr.to_string(),
        );
        if let Some(x) = self.cache.borrow().get(&key) {
            return Ok(x.clone());
        }
        let sc = xp::static_ctx(node, &scope.globals, &self.fns);
        let x = xp::compile(expr, &sc)?;
        self.cache.borrow_mut().insert(key, x.clone());
        Ok(x)
    }

    /// Evaluate an expression on a resource node in the scope of the current evaluation state
    /// (or the parameter scope when `st` is `None`).
    pub fn eval_expr(
        &self,
        st: Option<&EvalState>,
        node: Node<'_>,
        expr: &str,
        item: Option<Item>,
    ) -> XResult<Seq> {
        let (sid, scope) = match st {
            Some(s) => (s.vsi + 1, s.scope.clone()),
            None => (0, self.param_scope.clone()),
        };
        let x = self.compile_in(sid, &scope, node, expr)?;
        self.run_xpath(st, &x, item)
    }

    pub fn run_xpath(&self, st: Option<&EvalState>, x: &XPath, item: Option<Item>) -> XResult<Seq> {
        let depth = self.depth.get();
        if depth > 200 {
            return Err(XError::new("XPDY0130", "recursion too deep"));
        }
        self.depth.set(depth + 1);
        let mut ctx = Ctx::new(self.env.clone());
        ctx.ext = self.ext.borrow().clone();
        match st {
            Some(s) => {
                ctx.globals = s
                    .vals
                    .iter()
                    .map(|v| match v {
                        Some(v) => GlobalSlot::Done(v.clone()),
                        None => GlobalSlot::Pending,
                    })
                    .collect();
            }
            None => {
                let params = self.params.borrow();
                ctx.globals = self
                    .param_scope
                    .names
                    .iter()
                    .map(|n| match params.get(n) {
                        Some(v) => GlobalSlot::Done(v.clone()),
                        None => GlobalSlot::Pending,
                    })
                    .collect();
            }
        }
        let prev = self.cur.get();
        if let Some(s) = st {
            self.cur.set(s as *const EvalState);
        }
        // the default context item is the input instance's xbrli:xbrl element (as Arelle)
        let item = item.or_else(|| Some(self.root_item()));
        let r = x.evaluate(&mut ctx, item);
        self.cur.set(prev);
        self.depth.set(depth);
        r
    }

    pub fn cur_state(&self) -> Option<&EvalState> {
        let p = self.cur.get();
        if p.is_null() {
            None
        } else {
            // SAFETY: set only for the duration of `run_xpath` while the state is borrowed.
            Some(unsafe { &*p })
        }
    }

    pub fn eval_bool(
        &self,
        st: Option<&EvalState>,
        node: Node<'_>,
        expr: &str,
        item: Option<Item>,
    ) -> XResult<bool> {
        let v = self.eval_expr(st, node, expr, item)?;
        crossfoot_xpath::xpath::eval::ebv_seq(&v)
    }

    pub fn eval_atomic(
        &self,
        st: Option<&EvalState>,
        node: Node<'_>,
        expr: &str,
        item: Option<Item>,
    ) -> XResult<Option<Atomic>> {
        let v = self.eval_expr(st, node, expr, item)?;
        let a = crossfoot_xpath::xpath::eval::atomize(&v)?;
        Ok(a.into_iter().next())
    }

    pub fn eval_qname(
        &self,
        st: Option<&EvalState>,
        node: Node<'_>,
        expr: &str,
        item: Option<Item>,
    ) -> XResult<Option<QName>> {
        match self.eval_atomic(st, node, expr, item)? {
            Some(Atomic::QName(q)) => Ok(Some(xp::cq(&q))),
            Some(Atomic::Untyped(s)) | Some(Atomic::String(s, _)) => {
                Ok(xp::resolve_qname(node, &s))
            }
            Some(_) => Err(XError::new("XPTY0004", "expected an xs:QName")),
            None => Ok(None),
        }
    }

    pub fn eval_string(
        &self,
        st: Option<&EvalState>,
        node: Node<'_>,
        expr: &str,
        item: Option<Item>,
    ) -> XResult<Option<String>> {
        Ok(self
            .eval_atomic(st, node, expr, item)?
            .map(|a| a.to_string_owned()))
    }

    // ---------------------------------------------------------------- run

    pub fn run(&self) {
        self.eval_params();
        for vsi in 0..self.model.var_sets.len() {
            self.eval_var_set(vsi);
        }
        // consistency assertions with no evaluations still report 0/0
    }

    pub(crate) fn eval_params(&self) {
        // evaluate in dependency order: repeat until no progress
        let mut pending: Vec<usize> = (0..self.model.params.len()).collect();
        let mut progress = true;
        while progress && !pending.is_empty() {
            progress = false;
            let mut still = Vec::new();
            for i in pending {
                let p = &self.model.params[i];
                let node = self.res_node(p.res);
                let refs = crate::deps::var_refs(node);
                let params = self.params.borrow();
                let ready = refs.iter().all(|r| {
                    params.contains_key(r) || !self.model.params.iter().any(|q| &q.name == r)
                });
                drop(params);
                if !ready {
                    still.push(i);
                    continue;
                }
                progress = true;
                if self.params.borrow().contains_key(&p.name) {
                    continue;
                }
                let over = self.overrides.get(&p.name.clark()).cloned();
                let sel = over.as_ref().or(p.select.as_ref());
                let v = match sel {
                    Some(sel) => match self.eval_expr(None, node, sel, Some(self.root_item())) {
                        Ok(v) => v,
                        Err(e) => {
                            self.xerror(&e, &format!("parameter {}", p.name.clark()));
                            continue;
                        }
                    },
                    None => {
                        if p.required {
                            self.error(
                                "xbrlve:missingParameterValue",
                                format!("parameter {} requires a value", p.name.clark()),
                            );
                        }
                        continue;
                    }
                };
                let v = match &p.as_type {
                    Some(t) if &*t.ns == crossfoot_xpath::xdm::atomic::XS => {
                        match AT::from_local(&t.local) {
                            Some(at) => {
                                let mut out = Vec::new();
                                let mut bad = false;
                                for a in
                                    crossfoot_xpath::xpath::eval::atomize(&v).unwrap_or_default()
                                {
                                    match crossfoot_xpath::xdm::atomic::cast(&a, at, None) {
                                        Ok(c) => out.push(Item::Atomic(c)),
                                        Err(_) => bad = true,
                                    }
                                }
                                if bad {
                                    self.error(
                                        "xbrlve:parameterTypeMismatch",
                                        format!(
                                            "parameter {} is not of type {}",
                                            p.name.clark(),
                                            t.lexical()
                                        ),
                                    );
                                    continue;
                                }
                                out
                            }
                            None => v,
                        }
                    }
                    _ => v,
                };
                self.params.borrow_mut().insert(p.name.clone(), Rc::new(v));
            }
            pending = still;
        }
        for i in pending {
            self.error(
                "xbrlve:parameterCyclicDependencies",
                format!(
                    "parameter {} has cyclic dependencies",
                    self.model.params[i].name.clark()
                ),
            );
        }
    }

    pub fn param_value(&self, res: ResourceId) -> Option<Rc<Seq>> {
        let p = self.model.params.iter().find(|p| p.res == res)?;
        self.params.borrow().get(&p.name).cloned()
    }

    fn eval_var_set(&self, vsi: usize) {
        let vs = &self.model.var_sets[vsi];
        // scope: variable names, then parameters by their own names
        let mut g: HashMap<XQ, usize> = HashMap::new();
        let mut names: Vec<QName> = Vec::new();
        for va in &vs.vars {
            if !g.contains_key(&xp::xq(&va.name)) {
                g.insert(xp::xq(&va.name), names.len());
                names.push(va.name.clone());
            }
        }
        let mut vals: Vec<Option<Rc<Seq>>> = vec![None; names.len()];
        {
            let params = self.params.borrow();
            // variables naming parameters (and parameter arcs) start with the parameter value
            for (i, n) in names.iter().enumerate() {
                if let Some(v) = params.get(n) {
                    vals[i] = Some(v.clone());
                }
            }
            for va in &vs.vars {
                if self
                    .dts
                    .resource(va.target)
                    .element
                    .is(NS_VARIABLE, "parameter")
                {
                    if let Some(v) = self.param_value(va.target) {
                        vals[g[&xp::xq(&va.name)]] = Some(v);
                    }
                }
            }
            for p in &self.model.params {
                if !g.contains_key(&xp::xq(&p.name)) {
                    g.insert(xp::xq(&p.name), names.len());
                    names.push(p.name.clone());
                    vals.push(params.get(&p.name).cloned());
                }
            }
        }
        // assertion test expression variables for messages
        let node = self.res_node(vs.res);
        for (ns, kind) in [
            ("http://xbrl.org/2008/assertion/value", SetKind::Value),
            (
                "http://xbrl.org/2008/assertion/existence",
                SetKind::Existence,
            ),
        ] {
            let q = QName::new(ns, "test-expression");
            if vs.kind == kind && !g.contains_key(&xp::xq(&q)) {
                g.insert(xp::xq(&q), names.len());
                names.push(q);
                vals.push(Some(Rc::new(vec![Item::str(
                    node.att("test").unwrap_or(""),
                )])));
            }
        }
        let scope = Rc::new(Scope {
            globals: Rc::new(g),
            names,
        });
        let order = match crate::deps::order_vars(&self.model, self.dts, vs) {
            Some(o) => o,
            None => return,
        };
        let mut st = EvalState {
            vsi,
            scope,
            vals,
            bindings: Vec::new(),
            uaf: HashMap::new(),
            evals: Vec::new(),
            seen: HashSet::new(),
            exist_count: 0,
            sat: 0,
            unsat: 0,
            messages: Vec::new(),
        };
        let r = self.bind(&mut st, &order, 0);
        if let Err(e) = r {
            self.xerror(&e, &format!("variable set {}", self.res_label(vs.res)));
            if vs.kind != SetKind::Formula {
                self.results.borrow_mut().push((
                    vs.res,
                    st.sat,
                    st.unsat,
                    std::mem::take(&mut st.messages),
                ));
            }
            return;
        }
        match vs.kind {
            SetKind::Existence => {
                let node = self.res_node(vs.res);
                // the test and messages see parameters only, not the variable-set variables
                let mut g: HashMap<XQ, usize> = HashMap::new();
                let mut names: Vec<QName> = Vec::new();
                let mut vals: Vec<Option<Rc<Seq>>> = Vec::new();
                for (i, n) in st.scope.names.iter().enumerate() {
                    if vs.vars.iter().any(|v| {
                        &v.name == n
                            && !self
                                .dts
                                .resource(v.target)
                                .element
                                .is(NS_VARIABLE, "parameter")
                    }) {
                        continue;
                    }
                    g.insert(xp::xq(n), names.len());
                    names.push(n.clone());
                    vals.push(st.vals[i].clone());
                }
                let mut st = EvalState {
                    vsi: 3_000_000 + vsi,
                    scope: Rc::new(Scope {
                        globals: Rc::new(g),
                        names,
                    }),
                    vals,
                    bindings: Vec::new(),
                    uaf: HashMap::new(),
                    evals: Vec::new(),
                    seen: HashSet::new(),
                    exist_count: st.exist_count,
                    sat: st.sat,
                    unsat: st.unsat,
                    messages: std::mem::take(&mut st.messages),
                };
                let result = match node.att("test") {
                    Some(t) => {
                        match self.eval_bool(
                            Some(&st),
                            node,
                            t,
                            Some(Item::int(st.exist_count as i128)),
                        ) {
                            Ok(b) => b,
                            Err(e) => {
                                self.xerror(&e, "existence assertion test");
                                false
                            }
                        }
                    }
                    None => st.exist_count > 0,
                };
                self.assertion_message(&mut st, vs.res, result);
                if result {
                    st.sat += 1;
                } else {
                    st.unsat += 1;
                }
                self.results.borrow_mut().push((
                    vs.res,
                    st.sat,
                    st.unsat,
                    std::mem::take(&mut st.messages),
                ));
            }
            SetKind::Value => {
                self.results.borrow_mut().push((
                    vs.res,
                    st.sat,
                    st.unsat,
                    std::mem::take(&mut st.messages),
                ));
            }
            SetKind::Formula => {}
        }
    }

    fn bind(&self, st: &mut EvalState, order: &[usize], k: usize) -> XResult<()> {
        if k == order.len() {
            return self.eval_bindings(st);
        }
        let vs = &self.model.var_sets[st.vsi];
        let va = &vs.vars[order[k]];
        let el = self.dts.resource(va.target).element.clone();
        let node = self.res_node(va.target);
        let slot = st.scope.globals[&xp::xq(&va.name)];
        let mut vb = VB {
            name: va.name.clone(),
            slot,
            kind: VKind::Param,
            res: va.target,
            bind_seq: node
                .att("bindAsSequence")
                .map(|v| v.trim() == "true")
                .unwrap_or(false),
            fallback: false,
            defined: HashSet::new(),
            covered: HashSet::new(),
            fact: None,
            seq: vec![],
        };
        let yields: Vec<Yield> = if el.is(NS_VARIABLE, "factVariable") {
            vb.kind = VKind::Fact;
            self.bind_fact_var(st, &mut vb, node)?
        } else if el.is(NS_VARIABLE, "generalVariable") {
            vb.kind = VKind::General;
            let sel = node.att("select").unwrap_or("()");
            let v = self.eval_expr(Some(st), node, sel, Some(self.root_item()))?;
            if vb.bind_seq {
                vec![Yield::Value(v)]
            } else {
                v.into_iter().map(|i| Yield::Value(vec![i])).collect()
            }
        } else if el.is(NS_VARIABLE, "parameter") {
            vb.kind = VKind::Param;
            match self.param_value(va.target) {
                Some(v) => vec![Yield::Value((*v).clone())],
                None => vec![Yield::Value(vec![])],
            }
        } else {
            return Ok(());
        };
        let prev_val = st.vals[slot].clone();
        st.bindings.push(vb);
        let bi = st.bindings.len() - 1;
        for y in yields {
            {
                let b = &mut st.bindings[bi];
                match &y {
                    Yield::Fact(f) => {
                        b.fact = Some(*f);
                        b.seq = vec![*f];
                        b.fallback = false;
                    }
                    Yield::Seq(s) => {
                        b.fact = s.first().copied();
                        b.seq = s.clone();
                        b.fallback = false;
                    }
                    Yield::Value(_) => {
                        b.fact = None;
                        b.seq = vec![];
                        b.fallback = b.kind == VKind::Fact;
                    }
                }
            }
            let v: Seq = match &y {
                Yield::Fact(f) => vec![self.fact_item(*f)],
                Yield::Seq(s) => s.iter().map(|f| self.fact_item(*f)).collect(),
                Yield::Value(v) => v.clone(),
            };
            st.vals[slot] = Some(Rc::new(v));
            // uncovered aspect facts for nested evaluations
            let mut contributed: Vec<(Aspect, Option<Option<usize>>)> = Vec::new();
            {
                let b = &st.bindings[bi];
                if b.kind == VKind::Fact && !b.fallback {
                    let mut aspects: Vec<Aspect> = b.defined.union(&b.covered).cloned().collect();
                    aspects.sort();
                    for a in aspects {
                        let cur = st.uaf.get(&a).cloned();
                        if cur.flatten().is_none() {
                            contributed.push((a.clone(), cur));
                            let v = if b.covered.contains(&a) { None } else { b.fact };
                            st.uaf.insert(a, v);
                        }
                    }
                }
            }
            let r = self.bind(st, order, k + 1);
            for (a, prior) in contributed {
                match prior {
                    None => {
                        st.uaf.remove(&a);
                    }
                    Some(p) => {
                        st.uaf.insert(a, p);
                    }
                }
            }
            r?;
        }
        st.bindings.pop();
        st.vals[slot] = prev_val;
        Ok(())
    }

    fn bind_fact_var(
        &self,
        st: &mut EvalState,
        vb: &mut VB,
        node: Node<'_>,
    ) -> XResult<Vec<Yield>> {
        let vs = &self.model.var_sets[st.vsi];
        vb.defined = model_aspects(vs.dimensional).into_iter().collect();
        let nils = node
            .att("nils")
            .map(|v| v.trim() == "true")
            .unwrap_or(false);
        let matches = node
            .att("matches")
            .map(|v| v.trim() == "true")
            .unwrap_or(false);
        let groups = vs.group_filters.clone();
        let farcs = self.model.var_filters(self.dts, vb.res);
        let no_deps = self.var_no_deps(st.vsi, vb.res);
        let cached = if no_deps {
            self.filtered.borrow().get(&(st.vsi, vb.res)).cloned()
        } else {
            None
        };
        let mut facts: Rc<Vec<usize>> = match cached {
            Some((facts, defined, covered)) => {
                vb.defined = defined;
                vb.covered = covered;
                facts
            }
            None => {
                let mut facts = self.initial_candidates(&groups, &farcs, nils);
                facts = self.filter_facts(st, vb, facts, &groups, crate::filters::FType::Group)?;
                vb.covered.clear();
                facts = self.filter_facts(st, vb, facts, &farcs, crate::filters::FType::Var)?;
                let mut dims: BTreeSet<QName> = BTreeSet::new();
                let mut seen_ctx: HashSet<usize> = HashSet::new();
                for &f in &facts {
                    if let (false, Some(c)) = (self.facts[f].tuple, self.facts[f].ctx) {
                        if seen_ctx.insert(c) {
                            dims.extend(self.dim_aspects(f));
                        }
                    }
                }
                for d in dims {
                    vb.defined.insert(Aspect::Dim(d));
                }
                self.cover_aspect_cover_dims(vb, &farcs);
                let facts = Rc::new(facts);
                if no_deps {
                    self.filtered.borrow_mut().insert(
                        (st.vsi, vb.res),
                        (facts.clone(), vb.defined.clone(), vb.covered.clone()),
                    );
                }
                facts
            }
        };
        let fallback = node.att("fallbackValue");
        let mut consider_fallback = fallback.is_some();
        if vs.implicit
            && st
                .bindings
                .iter()
                .any(|b| b.kind == VKind::Fact && !b.fallback)
        {
            let count = facts.len();
            facts = Rc::new(self.implicit_filter(st, vb, &facts, no_deps));
            let no_deps = self.var_only_no_deps(vb.res);
            if consider_fallback
                && no_deps
                && count > 0
                && !facts.is_empty()
                && !st.bindings.is_empty()
            {
                let n = vb.defined.len();
                let mut not_complete = 0;
                for b in &st.bindings {
                    let m = b.defined.len();
                    if m != n {
                        if n > m {
                            if !b.defined.is_subset(&vb.defined) {
                                not_complete += 1;
                                break;
                            }
                        } else {
                            not_complete += 1;
                            break;
                        }
                    }
                }
                if not_complete == 0 || st.bindings.iter().all(|b| b.defined.len() == n) {
                    consider_fallback = false;
                }
            }
        }
        let mut yields: Vec<Yield> = Vec::new();
        if vb.bind_seq && !facts.is_empty() {
            let mut aspects: Vec<Aspect> = vb
                .defined
                .difference(&vb.covered)
                .filter(|a| **a != Aspect::Dims)
                .cloned()
                .collect();
            aspects.sort();
            let mut parts: Vec<Vec<usize>> = Vec::new();
            if self.hashable(&aspects) {
                let mut part_of: HashMap<Vec<u32>, usize> = HashMap::new();
                for &f in facts.iter() {
                    let sig = self.aspect_sig(f, &aspects);
                    match part_of.get(&sig) {
                        Some(&i) => parts[i].push(f),
                        None => {
                            part_of.insert(sig, parts.len());
                            parts.push(vec![f]);
                        }
                    }
                }
            } else {
                for &f in facts.iter() {
                    match parts
                        .iter_mut()
                        .find(|p| self.aspects_match(Some(f), p[0], &aspects))
                    {
                        Some(p) => p.push(f),
                        None => parts.push(vec![f]),
                    }
                }
            }
            let all: Vec<Aspect> = vb
                .defined
                .iter()
                .filter(|a| **a != Aspect::Dims)
                .cloned()
                .collect();
            for p in parts {
                if matches {
                    yields.push(Yield::Seq(p));
                } else {
                    // group into aspect-match equivalence classes; product over groups
                    let mut groups: Vec<Vec<usize>> = Vec::new();
                    for &f in &p {
                        match groups
                            .iter_mut()
                            .find(|g| self.aspects_match(Some(f), g[0], &all))
                        {
                            Some(g) => g.push(f),
                            None => groups.push(vec![f]),
                        }
                    }
                    let mut combos: Vec<Vec<usize>> = vec![vec![]];
                    for g in &groups {
                        let mut next = Vec::new();
                        for c in &combos {
                            for &f in g {
                                let mut c2 = c.clone();
                                c2.push(f);
                                next.push(c2);
                            }
                        }
                        combos = next;
                        if combos.len() > 10000 {
                            break;
                        }
                    }
                    for c in combos {
                        yields.push(Yield::Seq(c));
                    }
                }
            }
        } else {
            yields.extend(facts.iter().map(|&f| Yield::Fact(f)));
        }
        if consider_fallback {
            let v = self.eval_expr(Some(st), node, fallback.unwrap(), None)?;
            // an empty fallback value still binds (to the empty sequence)
            yields.push(Yield::Value(v));
        }
        Ok(yields)
    }

    fn implicit_filter(
        &self,
        st: &EvalState,
        vb: &VB,
        facts: &Rc<Vec<usize>>,
        indexable: bool,
    ) -> Vec<usize> {
        let mut aspects: BTreeSet<Aspect> = vb.defined.iter().cloned().collect();
        aspects.extend(st.uaf.keys().cloned());
        let aspects: Vec<Aspect> = aspects
            .into_iter()
            .filter(|a| !vb.covered.contains(a) && *a != Aspect::Dims)
            .collect();
        if aspects.is_empty() {
            if self.vb_tuple_only_uncovered_dim(vb, facts) {
                return vec![];
            }
            return facts.to_vec();
        }
        if st.bindings.len() == 1 {
            if let Some(Some(f)) = st.uaf.get(&Aspect::Dims) {
                if self.facts[*f].tuple
                    && st
                        .uaf
                        .iter()
                        .all(|(a, v)| *a == Aspect::Dims || v.is_none())
                {
                    if self.vb_tuple_only_uncovered_dim(&st.bindings[0], &[*f]) {
                        return vec![];
                    }
                    return facts.to_vec();
                }
            }
        }
        let mut testable: Vec<(Option<usize>, Vec<Aspect>)> = Vec::new();
        for a in aspects {
            let v = match st.uaf.get(&a) {
                Some(None) => continue,
                Some(Some(f)) => Some(*f),
                None => None,
            };
            match testable.iter_mut().find(|t| t.0 == v) {
                Some(t) => t.1.push(a),
                None => testable.push((v, vec![a])),
            }
        }
        if testable.is_empty() {
            return facts.to_vec();
        }
        // index the cached candidates by the aspect values of the largest group
        if indexable
            && facts.len() > 8
            && testable.iter().all(|t| t.0.is_some())
            && testable.iter().all(|t| self.hashable(&t.1))
        {
            testable.sort_by_key(|t| std::cmp::Reverse(t.1.len()));
            let (u, asp) = (testable[0].0.unwrap(), testable[0].1.clone());
            let key = (st.vsi, vb.res, asp.clone());
            let idx = self.implicit_index.borrow().get(&key).cloned();
            let idx = match idx {
                Some(i) => i,
                None => {
                    let mut m: HashMap<Vec<u32>, Vec<usize>> = HashMap::new();
                    for &f in facts.iter() {
                        m.entry(self.aspect_sig(f, &asp)).or_default().push(f);
                    }
                    let m = Rc::new(m);
                    self.implicit_index.borrow_mut().insert(key, m.clone());
                    m
                }
            };
            let sig = self.aspect_sig(u, &asp);
            let mut out: Vec<usize> = idx.get(&sig).cloned().unwrap_or_default();
            // `aspects_match` treats a fact as matching itself whatever its aspects
            if !out.contains(&u) && facts.binary_search(&u).is_ok() {
                out.push(u);
                out.sort();
            }
            return out
                .into_iter()
                .filter(|&f| {
                    testable[1..]
                        .iter()
                        .all(|(u, asp)| self.aspects_match(*u, f, asp))
                })
                .collect();
        }
        facts
            .iter()
            .copied()
            .filter(|&f| {
                testable
                    .iter()
                    .all(|(u, asp)| self.aspects_match(*u, f, asp))
            })
            .collect()
    }

    /// Does the variable (and its variable set's group filters) reference no other variable?
    pub fn var_no_deps(&self, vsi: usize, var: ResourceId) -> bool {
        if let Some(b) = self.no_deps.borrow().get(&(vsi, var)) {
            return *b;
        }
        let params: HashSet<&QName> = self.model.params.iter().map(|x| &x.name).collect();
        let mut ok = self.var_only_no_deps(var);
        if ok {
            for g in &self.model.var_sets[vsi].group_filters {
                let mut refs = crate::deps::var_refs(self.res_node(g.filter));
                for f in crate::deps::filters_of(&self.model, self.dts, g.filter) {
                    refs.extend(crate::deps::var_refs(self.res_node(f)));
                }
                if !refs.iter().all(|r| params.contains(r)) {
                    ok = false;
                }
            }
        }
        self.no_deps.borrow_mut().insert((vsi, var), ok);
        ok
    }

    pub fn var_only_no_deps(&self, var: ResourceId) -> bool {
        let params: HashSet<&QName> = self.model.params.iter().map(|x| &x.name).collect();
        self.var_refs_cached(var).iter().all(|r| params.contains(r))
    }

    pub fn var_refs_cached(&self, var: ResourceId) -> Rc<BTreeSet<QName>> {
        if let Some(r) = self.res_refs.borrow().get(&var) {
            return r.clone();
        }
        let r = Rc::new(crate::deps::var_res_refs(&self.model, self.dts, var));
        self.res_refs.borrow_mut().insert(var, r.clone());
        r
    }

    /// Starting facts for a fact variable: the facts of the concepts named by a static,
    /// non-complemented concept-name filter (every fact otherwise), in document order.
    fn initial_candidates(
        &self,
        groups: &[FilterArc],
        farcs: &[FilterArc],
        nils: bool,
    ) -> Vec<usize> {
        let mut names: Option<Vec<QName>> = None;
        for arc in groups.iter().chain(farcs.iter()) {
            if arc.complement {
                continue;
            }
            let n = self.res_node(arc.filter);
            if !n.is(crate::filters::NS_CF, "conceptName") {
                continue;
            }
            let mut qs: Vec<QName> = Vec::new();
            let mut is_static = true;
            for c in n.elements() {
                for q in c.elements() {
                    if q.is(crate::filters::NS_CF, "qname") {
                        match xp::resolve_qname(q, &q.string_value()) {
                            Some(x) => qs.push(x),
                            None => is_static = false,
                        }
                    } else {
                        is_static = false;
                    }
                }
            }
            if !is_static {
                continue;
            }
            names = Some(match names {
                None => qs,
                Some(prev) => prev.into_iter().filter(|q| qs.contains(q)).collect(),
            });
        }
        let keep = |f: &usize| nils || !self.facts[*f].nil;
        match names {
            None => (0..self.facts.len()).filter(keep).collect(),
            Some(qs) => {
                let mut v: Vec<usize> = qs
                    .iter()
                    .filter_map(|q| self.by_concept.get(q))
                    .flatten()
                    .copied()
                    .filter(keep)
                    .collect();
                v.sort();
                v.dedup();
                v
            }
        }
    }

    fn vb_tuple_only_uncovered_dim(&self, vb: &VB, facts: &[usize]) -> bool {
        let mut unc: BTreeSet<Aspect> = vb.defined.iter().cloned().collect();
        unc.extend(self.dims_universe.iter().map(|d| Aspect::Dim(d.clone())));
        let unc: Vec<Aspect> = unc
            .into_iter()
            .filter(|a| !vb.covered.contains(a) && *a != Aspect::Dims)
            .collect();
        !unc.is_empty()
            && unc.iter().all(|a| matches!(a, Aspect::Dim(_)))
            && facts.iter().all(|f| self.facts[*f].tuple)
    }

    fn eval_bindings(&self, st: &mut EvalState) -> XResult<()> {
        // skip when every fact variable has fallen back
        let has_fact_var = st.bindings.iter().any(|b| b.kind == VKind::Fact);
        if has_fact_var
            && st
                .bindings
                .iter()
                .filter(|b| b.kind == VKind::Fact)
                .all(|b| b.fallback)
        {
            return Ok(());
        }
        let this: Vec<(usize, Option<Matchable>)> = st
            .bindings
            .iter()
            .map(|b| {
                let m = if b.fallback || b.kind != VKind::Fact {
                    None
                } else if b.bind_seq {
                    Some(Matchable::S(b.seq.clone()))
                } else {
                    b.fact.map(Matchable::F)
                };
                (b.slot, m)
            })
            .collect();
        if self.evaluation_unnecessary(st, &this) {
            return Ok(());
        }
        for (s, m) in &this {
            if let Some(m) = m {
                st.seen.insert((*s, m.clone()));
            }
        }
        st.evals.push(this);
        let vs = &self.model.var_sets[st.vsi];
        for pre in &vs.preconditions {
            let n = self.res_node(*pre);
            let t = n.att("test").unwrap_or("true()");
            if !self.eval_bool(Some(st), n, t, None)? {
                return Ok(());
            }
        }
        let node = self.res_node(vs.res);
        match vs.kind {
            SetKind::Existence => st.exist_count += 1,
            SetKind::Value => {
                let t = node.att("test").unwrap_or("true()");
                let r = self.eval_bool(Some(st), node, t, None)?;
                self.assertion_message(st, vs.res, r);
                if r {
                    st.sat += 1;
                } else {
                    st.unsat += 1;
                }
            }
            SetKind::Formula => {
                let out = self.produce_output(st)?;
                if let Some(of) = out {
                    self.consistency(st, vs.res, &of);
                    self.out.borrow_mut().push(of);
                } else {
                    self.consistency_nil(vs.res);
                }
            }
        }
        Ok(())
    }

    fn evaluation_unnecessary(&self, st: &EvalState, this: &[(usize, Option<Matchable>)]) -> bool {
        if st.evals.is_empty() {
            return false;
        }
        if this.iter().all(|(_, m)| m.is_none()) {
            return true;
        }
        let non_none: Vec<&(usize, Option<Matchable>)> =
            this.iter().filter(|(_, m)| m.is_some()).collect();
        // variables whose dependencies have fallen back here but not in a matching evaluation
        let mut dependent: HashSet<usize> = HashSet::new();
        for (slot, _) in &non_none {
            let Some(b) = st.bindings.iter().find(|b| b.slot == *slot) else {
                continue;
            };
            let refs = self.var_refs_cached(b.res);
            for r in refs.iter() {
                if let Some(rb) = st.bindings.iter().find(|x| &x.name == r) {
                    if rb.fallback && st.seen.iter().any(|(s, _)| *s == rb.slot) {
                        dependent.insert(*slot);
                    }
                }
            }
        }
        let cmp: Vec<&(usize, Option<Matchable>)> = non_none
            .into_iter()
            .filter(|(s, _)| !dependent.contains(s))
            .collect();
        // a value never bound before cannot repeat an evaluation
        if cmp
            .iter()
            .any(|(s, v)| !st.seen.contains(&(*s, v.clone().unwrap())))
        {
            return false;
        }
        st.evals.iter().any(|m| {
            cmp.iter()
                .all(|(s, v)| m.iter().any(|(s2, v2)| s2 == s && v2 == v))
        })
    }

    pub fn assertion_message(&self, st: &mut EvalState, res: ResourceId, satisfied: bool) {
        let arcrole = if satisfied {
            AR_SATISFIED_MSG
        } else {
            AR_UNSATISFIED_MSG
        };
        for m in self.model.targets(self.dts, res, arcrole) {
            let n = self.res_node(m);
            match crate::messages::evaluate(self, st, n) {
                Ok(s) => st.messages.push(s),
                Err(e) => self.xerror(&e, "message"),
            }
        }
    }
}

/// Atomic type of an item concept (nearest built-in ancestor of its type).
pub fn concept_atomic_type(dts: &Dts, concept: &QName) -> Option<AT> {
    let c = dts.concept(concept)?;
    let t = c.type_name.as_ref()?;
    type_atomic(dts, t)
}

/// For a type derived from a union (e.g. `xbrli:dateUnion`), the atomic type of the first
/// member type that accepts `lexical`.
pub fn union_member_atomic(dts: &Dts, ty: &QName, lexical: &str, depth: u32) -> Option<AT> {
    if depth > 8 {
        return None;
    }
    let mut cur = Some(ty.clone());
    let mut guard = 0;
    while let Some(t) = cur {
        guard += 1;
        if guard > 64 {
            return None;
        }
        if let Some(td) = dts.schemas.types.get(&t) {
            if td.derivation == crossfoot_core::xsd::Derivation::Union && td.doc != usize::MAX {
                let doc = dts.schemas.doc(td.doc);
                let n = doc.node(td.node);
                let u = n.elements().find(|c| {
                    &*c.name().ns == "http://www.w3.org/2001/XMLSchema" && c.local() == "union"
                })?;
                let mut members: Vec<QName> = Vec::new();
                if let Some(m) = u.att("memberTypes") {
                    for lex in m.split_whitespace() {
                        if let Some(q) = xp::resolve_qname(u, lex) {
                            members.push(q);
                        }
                    }
                }
                for st in u.elements() {
                    if let Some(r) = st.elements().find(|c| c.local() == "restriction") {
                        if let Some(q) = r.att("base").and_then(|b| xp::resolve_qname(r, b)) {
                            members.push(q);
                        }
                    }
                }
                for m in members {
                    if dts.schemas.validate_simple(&m, lexical, None).is_ok() {
                        return type_atomic(dts, &m)
                            .or_else(|| union_member_atomic(dts, &m, lexical, depth + 1));
                    }
                }
                return None;
            }
        }
        cur = dts.schemas.base_of(&t);
    }
    None
}

pub fn element_atomic_type(dts: &Dts, el: &QName) -> Option<AT> {
    let e = dts.schemas.element(el)?;
    let t = e.type_name.as_ref()?;
    type_atomic(dts, t)
}

pub fn type_atomic(dts: &Dts, t: &QName) -> Option<AT> {
    let b = dts.schemas.builtin_ancestor(t)?;
    let at = AT::from_local(&b.local)?;
    if at.is_atomic()
        && !matches!(
            at,
            AT::AnyAtomic | AT::AnySimpleType | AT::AnyType | AT::Untyped_ | AT::Untyped
        )
    {
        Some(at)
    } else {
        None
    }
}
