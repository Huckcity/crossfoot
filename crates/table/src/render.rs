//! Resolution (definition model → structural model) and layout (structural model → layout
//! model with header spans and body cells).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use crossfoot_core::datetime::XDateTime;
use crossfoot_core::{Diagnostic, Dts, Endpoint, Instance, Node, Period, QName, RelId, ResourceId};
use crossfoot_xpath::xdm::atomic::Atomic;
use crossfoot_xpath::xdm::item::{Item, Seq};

use crate::aspects::{dimension_defaults, index_facts, matches, AVal, Aspect, FactInfo};
use crate::defn::{self, DefKind, Model, Table, FORMULA_NS, TABLE_NS};
use crate::filters;
use crate::layout::*;
use crate::xp::{self, Env};

pub const XFI_ROOT: &str = "{http://www.xbrl.org/2008/function/instance}root";

/// A constraint set: optional tag and aspect values.
pub type RuleSet = (Option<String>, Vec<(Aspect, AVal)>);

/// A structural node.
#[derive(Clone, Debug, Default)]
pub struct SNode {
    pub defn: Option<ResourceId>,
    pub rollup: bool,
    pub is_abstract: bool,
    /// Constraint sets: (tag, aspect values); the untagged set has tag `None`.
    pub sets: Vec<RuleSet>,
    pub tag_selectors: Vec<String>,
    pub labels: Vec<String>,
    pub children: Vec<SNode>,
    /// Sort key for open aspect node values.
    pub sort_key: String,
}

impl SNode {
    fn untagged(&self) -> Option<&Vec<(Aspect, AVal)>> {
        self.sets.iter().find(|(t, _)| t.is_none()).map(|(_, v)| v)
    }
    fn untagged_mut(&mut self) -> &mut Vec<(Aspect, AVal)> {
        if !self.sets.iter().any(|(t, _)| t.is_none()) {
            self.sets.insert(0, (None, Vec::new()));
        }
        &mut self.sets.iter_mut().find(|(t, _)| t.is_none()).unwrap().1
    }
    /// Aspect values for a cell with the given tag selectors.
    fn values_for(&self, tags: &BTreeSet<String>) -> Option<&Vec<(Aspect, AVal)>> {
        for (t, v) in &self.sets {
            if let Some(t) = t {
                if tags.contains(t) {
                    return Some(v);
                }
            }
        }
        self.untagged()
    }
    fn covers(&self) -> BTreeSet<Aspect> {
        self.sets
            .iter()
            .flat_map(|(_, v)| v.iter().map(|(a, _)| a.clone()))
            .collect()
    }
    fn depth(&self) -> usize {
        1 + self.children.iter().map(|c| c.depth()).max().unwrap_or(0)
    }
}

pub struct Renderer<'a> {
    pub dts: &'a Dts,
    pub model: Model,
    pub env: Env,
    pub inst: Option<&'a Instance>,
    pub all_facts: Vec<FactInfo>,
    pub defaults: BTreeMap<QName, QName>,
    pub diags: Vec<Diagnostic>,
    /// Diagnostics raised where only `&self` is available (filters, cells).
    pub late: std::cell::RefCell<Vec<Diagnostic>>,
}

fn qn_child(n: Node<'_>, ns: &str, local: &str) -> Option<QName> {
    let c = n.first_element_named(ns, local)?;
    c.resolve_qname(c.string_value().trim(), true)
}

fn child_text(n: Node<'_>, local: &str) -> Option<String> {
    n.first_element_named(TABLE_NS, local)
        .map(|c| c.string_value().trim().to_string())
}

fn atomic_qname(a: &Atomic) -> Option<QName> {
    match a {
        Atomic::QName(q) => Some(xp::cq(q)),
        _ => None,
    }
}

fn to_date(a: &Atomic, end: bool) -> Option<XDateTime> {
    let s = a.to_string_owned();
    XDateTime::parse(&s, end)
}

impl<'a> Renderer<'a> {
    pub fn new(dts: &'a Dts, inst: Option<&'a Instance>) -> Renderer<'a> {
        let model = defn::build(dts);
        Renderer {
            dts,
            model,
            env: Env::new(dts, inst),
            inst,
            all_facts: inst.map(|i| index_facts(dts, i)).unwrap_or_default(),
            defaults: dimension_defaults(dts),
            diags: Vec::new(),
            late: std::cell::RefCell::new(Vec::new()),
        }
    }

    pub fn error(&mut self, code: &str, msg: impl Into<String>) {
        self.diags.push(Diagnostic::error(code, msg));
    }

    fn eval(&self, n: Node<'_>, expr: &str) -> Result<Seq, crossfoot_xpath::XError> {
        self.env.eval(n, expr, &[], None)
    }

    // ---------------------------------------------------------------- tables

    pub fn render_all(&mut self, which: Option<&str>) -> Vec<TableLayout> {
        let mut tables = self.model.tables.clone();
        tables.sort_by(|a, b| a.link_role.cmp(&b.link_role));
        let mut out = Vec::new();
        for t in tables {
            if let Some(w) = which {
                let id = self.dts.resource(t.res).id.as_deref().unwrap_or("");
                if id != w && !t.link_role.ends_with(w) {
                    continue;
                }
            }
            if let Some(l) = self.render_table(&t) {
                out.push(l);
            }
        }
        out
    }

    fn render_table(&mut self, t: &Table) -> Option<TableLayout> {
        let label = defn::std_label(self.dts, t.res).or_else(|| {
            self.dts
                .role_types
                .get(t.link_role.as_str())
                .and_then(|v| v.first())
                .and_then(|r| r.definition.clone())
        });
        let mut layout = TableLayout {
            table_id: self.dts.resource(t.res).id.as_ref().map(|s| s.to_string()),
            link_role: t.link_role.clone(),
            label,
            tables: Vec::new(),
        };
        // global formula parameters, then table parameters (one table per combination of values)
        let globals = self.global_params()?;
        let mut params: Vec<(QName, Vec<Item>)> = Vec::new();
        for (name, pres) in &t.params {
            let pname = self.param_name(*pres);
            let seq = match pname.and_then(|q| globals.get(&q.clark()).cloned()) {
                Some(v) => (*v).clone(),
                None => Vec::new(),
            };
            params.push((name.clone(), seq));
        }
        // lexicographic order of names, last name iterates first
        params.sort_by_key(|p| std::cmp::Reverse(p.0.clark()));
        let counts: Vec<usize> = params.iter().map(|(_, s)| s.len()).collect();
        let total: usize = counts.iter().product();
        let mut idx = vec![0usize; params.len()];
        for _ in 0..total {
            self.env.params = globals.clone();
            let mut shown = Vec::new();
            for (i, (name, seq)) in params.iter().enumerate() {
                let v: Seq = vec![seq[idx[i]].clone()];
                shown.push((
                    name.lexical(),
                    v.iter().map(item_string).collect::<Vec<_>>().join(" "),
                ));
                self.env.params.insert(name.clark(), Rc::new(v));
            }
            shown.reverse();
            let mut lt = self.render_one(t)?;
            lt.parameters = shown;
            layout.tables.push(lt);
            for i in 0..params.len() {
                idx[i] += 1;
                if idx[i] < counts[i] {
                    break;
                }
                idx[i] = 0;
            }
        }
        Some(layout)
    }

    fn param_name(&self, r: ResourceId) -> Option<QName> {
        let n = self.dts.resource_node(r);
        n.att("name").and_then(|nm| crate::xp_qname(n, nm))
    }

    /// Evaluate every `variable:parameter` of the DTS (parameters may refer to each other;
    /// the context item is the instance document).
    fn global_params(&mut self) -> Option<HashMap<String, Rc<Seq>>> {
        let mut pending: Vec<(QName, ResourceId)> = Vec::new();
        for (i, r) in self.dts.resources.iter().enumerate() {
            if &*r.element.ns == defn::VARIABLE_NS && &*r.element.local == "parameter" {
                let rid = ResourceId(i as u32);
                if let Some(q) = self.param_name(rid) {
                    pending.push((q, rid));
                }
            }
        }
        let mut done: HashMap<String, Rc<Seq>> = HashMap::new();
        let ctx = self.env.inst.as_ref().map(|t| t.root_item());
        for _round in 0..=pending.len() {
            let mut progress = false;
            let mut last_err: Option<(String, String)> = None;
            for (q, rid) in &pending {
                if done.contains_key(&q.clark()) {
                    continue;
                }
                let n = self.dts.resource_node(*rid);
                let Some(sel) = n.att("select") else {
                    done.insert(q.clark(), Rc::new(Vec::new()));
                    progress = true;
                    continue;
                };
                self.env.params = done.clone();
                match self.env.eval(n, sel, &[], ctx.clone()) {
                    Ok(v) => {
                        done.insert(q.clark(), Rc::new(v));
                        progress = true;
                    }
                    Err(e) => {
                        let c = xp::err_code(&e);
                        last_err = Some((c, format!("parameter {}: {}", q, e.msg)));
                    }
                }
            }
            if done.len() == pending.len() {
                break;
            }
            if !progress {
                if let Some((c, m)) = last_err {
                    self.error(&c, m);
                }
                return None;
            }
        }
        self.env.params = done.clone();
        Some(done)
    }

    fn table_facts(&mut self, t: &Table) -> Vec<FactInfo> {
        if t.filters.is_empty() {
            return self.all_facts.clone();
        }
        let facts = self.all_facts.clone();
        let mut out = Vec::new();
        for f in facts {
            let mut ok = true;
            for (fr, compl) in &t.filters {
                let m = filters::matches(self, *fr, &f);
                if m == *compl {
                    ok = false;
                    break;
                }
            }
            if ok {
                out.push(f);
            }
        }
        out
    }

    fn render_one(&mut self, t: &Table) -> Option<LayoutTable> {
        let facts = self.table_facts(t);
        let mut axes: BTreeMap<Axis, Vec<(ResourceId, Vec<SNode>)>> = BTreeMap::new();
        for (axis, b) in &t.breakdowns {
            let tree = self.resolve_breakdown(t, *b, &facts)?;
            let covered = crate::statics::breakdown_aspects(self.dts, &self.model, *b);
            let mut missing = false;
            check_missing(
                &tree,
                &mut Vec::new(),
                &covered,
                &self.defaults,
                &mut missing,
            );
            if missing {
                self.error(
                    "xbrlte:missingAspectValue",
                    "a breakdown leaf has no value for a covered aspect",
                );
                return None;
            }
            axes.entry(*axis).or_default().push((*b, tree));
        }
        let mut lt = LayoutTable::default();
        let mut axis_leaves: HashMap<Axis, Vec<Vec<&SNode>>> = HashMap::new();
        let mut empty_breakdown = false;
        for axis in [Axis::Z, Axis::Y, Axis::X] {
            let Some(bds) = axes.get(&axis) else {
                axis_leaves.insert(axis, vec![Vec::new()]);
                continue;
            };
            if bds.iter().any(|(_, tr)| tr.is_empty()) && axis != Axis::Z {
                empty_breakdown = true;
            }
            let depths: Vec<usize> = bds
                .iter()
                .map(|(_, tr)| tr.iter().map(|n| n.depth()).max().unwrap_or(0))
                .collect();
            let mut groups: Vec<HeaderGroup> = bds
                .iter()
                .zip(&depths)
                .map(|((b, _), d)| HeaderGroup {
                    label: defn::std_label(self.dts, *b),
                    rows: (0..*d).map(|_| HeaderRow::default()).collect(),
                })
                .collect();
            let mut leaves = Vec::new();
            let trees: Vec<&Vec<SNode>> = bds.iter().map(|(_, t)| t).collect();
            if trees.iter().any(|t| t.is_empty()) {
                // the Cartesian product with an empty breakdown is empty
                for g in groups.iter_mut() {
                    g.rows.clear();
                }
            } else {
                lay_breakdowns(
                    &self.defaults,
                    &trees,
                    &depths,
                    0,
                    &mut groups,
                    &mut Vec::new(),
                    &mut leaves,
                );
            }
            // groups stay even when empty and unlabeled (a breakdown without nodes)
            lt.headers.push(AxisHeaders { axis, groups });
            axis_leaves.insert(axis, leaves);
        }
        // body
        let zl = axis_leaves.remove(&Axis::Z).unwrap_or_default();
        let yl = axis_leaves.remove(&Axis::Y).unwrap_or_default();
        let xl = axis_leaves.remove(&Axis::X).unwrap_or_default();
        if empty_breakdown {
            return Some(lt);
        }
        for z in &zl {
            let mut rows = Vec::new();
            for y in &yl {
                if y.last().map(|n| n.is_abstract).unwrap_or(false) {
                    continue;
                }
                let mut row = Vec::new();
                let mut any_aspects = false;
                for x in &xl {
                    if x.last().map(|n| n.is_abstract).unwrap_or(false) {
                        continue;
                    }
                    let (cell, n_aspects, skip) = self.body_cell(z, y, x, &facts);
                    if n_aspects > 0 {
                        any_aspects = true;
                    }
                    if !skip {
                        row.push(cell);
                    }
                }
                if any_aspects {
                    rows.push(row);
                }
            }
            if !rows.is_empty() {
                lt.body.push(rows);
            }
        }
        Some(lt)
    }

    fn body_cell(
        &self,
        z: &[&SNode],
        y: &[&SNode],
        x: &[&SNode],
        facts: &[FactInfo],
    ) -> (BodyCell, usize, bool) {
        let mut tags: BTreeSet<String> = BTreeSet::new();
        for path in [z, y, x] {
            let mut pt: BTreeSet<String> = BTreeSet::new();
            for n in path {
                let is_crn = n
                    .defn
                    .and_then(|d| self.model.nodes.get(&d))
                    .map(|d| d.kind == DefKind::ConceptRel)
                    .unwrap_or(false);
                if is_crn && !n.rollup {
                    // period selectors from preferred labels do not inherit down a concept tree
                    pt.retain(|t| t != "table.periodStart" && t != "table.periodEnd");
                }
                pt.extend(n.tag_selectors.iter().cloned());
            }
            tags.extend(pt);
        }
        let period_tags: BTreeSet<String> = tags
            .iter()
            .filter(|t| *t == "table.periodStart" || *t == "table.periodEnd")
            .cloned()
            .collect();
        if !period_tags.is_empty() {
            tags = period_tags;
        }
        for n in z.iter().chain(y).chain(x) {
            let tagged: Vec<&String> = n.sets.iter().filter_map(|(t, _)| t.as_ref()).collect();
            if tagged.is_empty() {
                continue;
            }
            let hits = tagged.iter().filter(|t| tags.contains(**t)).count();
            if hits > 1 {
                self.late.borrow_mut().push(Diagnostic::error(
                    "xbrlte:tagSelectorClash",
                    "cell matches several rule sets of a node",
                ));
            }
            let has_untagged = n.untagged().map(|v| !v.is_empty()).unwrap_or(false);
            if !has_untagged && tags.iter().any(|t| !tagged.contains(&t)) {
                self.late.borrow_mut().push(Diagnostic::error(
                    "xbrlte:noMatchingConstraintSet",
                    "no rule set matches a cell tag selector",
                ));
            }
        }
        let mut vals: BTreeMap<Aspect, AVal> = BTreeMap::new();
        for path in [z, y, x] {
            let mut pv: BTreeMap<Aspect, AVal> = BTreeMap::new();
            for n in path {
                if let Some(v) = n.values_for(&tags) {
                    for (a, val) in v {
                        pv.insert(a.clone(), val.clone());
                    }
                }
            }
            for (a, v) in pv {
                vals.insert(a, v);
            }
        }
        let n_aspects = vals.len();
        let mut cell = BodyCell::default();
        for f in facts {
            if self.fact_matches(f, &vals) {
                cell.facts.push(f.href.clone());
            }
        }
        (cell, n_aspects, false)
    }

    pub fn fact_matches(&self, f: &FactInfo, vals: &BTreeMap<Aspect, AVal>) -> bool {
        for (a, want) in vals {
            let got = f.value(a, &self.defaults);
            if !matches(a, want, &got, &self.defaults) {
                return false;
            }
        }
        // dimensions reported by the fact must be constrained by the cell
        for (d, v) in &f.dims {
            if !vals.contains_key(&Aspect::Dim(d.clone())) {
                if let AVal::QName(m) = v {
                    if self.defaults.get(d) == Some(m) {
                        continue;
                    }
                }
                return false;
            }
        }
        true
    }

    // ---------------------------------------------------------------- resolution

    fn pco_of(
        &self,
        t: &Table,
        b: ResourceId,
        ancestors: &[ResourceId],
        node: ResourceId,
    ) -> String {
        if let Some(p) = self
            .model
            .nodes
            .get(&node)
            .and_then(|n| n.parent_child_order.clone())
        {
            return p;
        }
        for a in ancestors.iter().rev() {
            if let Some(p) = self
                .model
                .nodes
                .get(a)
                .and_then(|n| n.parent_child_order.clone())
            {
                return p;
            }
        }
        if let Some(p) = self
            .model
            .breakdowns
            .get(&b)
            .and_then(|bd| bd.parent_child_order.clone())
        {
            return p;
        }
        t.parent_child_order
            .clone()
            .unwrap_or_else(|| "parent-first".into())
    }

    fn resolve_breakdown(
        &mut self,
        t: &Table,
        b: ResourceId,
        facts: &[FactInfo],
    ) -> Option<Vec<SNode>> {
        let children = self
            .model
            .breakdowns
            .get(&b)
            .map(|bd| bd.children.clone())
            .unwrap_or_default();
        let mut out = Vec::new();
        for c in children {
            let nodes = self.resolve_node(t, b, &[], c, facts, &[])?;
            out.extend(nodes);
        }
        deem_defaults(&mut out, &BTreeSet::new(), &self.defaults);
        // pad to uniform depth with roll-up chains
        let depth = out.iter().map(|n| n.depth()).max().unwrap_or(0);
        for n in out.iter_mut() {
            pad(n, depth, 1);
        }
        Some(out)
    }

    /// Structural nodes contributed by a definition node.
    fn resolve_node(
        &mut self,
        t: &Table,
        b: ResourceId,
        ancestors: &[ResourceId],
        r: ResourceId,
        facts: &[FactInfo],
        inherited: &[(Aspect, AVal)],
    ) -> Option<Vec<SNode>> {
        let Some(dn) = self.model.nodes.get(&r).cloned() else {
            return Some(Vec::new());
        };
        let mut anc = ancestors.to_vec();
        anc.push(r);
        let pco = self.pco_of(t, b, ancestors, r);
        match dn.kind {
            DefKind::Rule => {
                let n = self.dts.resource_node(r);
                let sets = self.rule_sets(n)?;
                let mut s = SNode {
                    defn: Some(r),
                    is_abstract: dn.is_abstract,
                    sets,
                    labels: defn::header_labels(self.dts, r),
                    tag_selectors: dn.tag_selector.iter().cloned().collect(),
                    ..Default::default()
                };
                let mut inh = inherited.to_vec();
                if let Some(u) = s.untagged() {
                    inh.extend(u.iter().cloned());
                }
                let mut kids = Vec::new();
                for c in &dn.children {
                    kids.extend(self.resolve_node(t, b, &anc, *c, facts, &inh)?);
                }
                if dn.merge {
                    // merged: contribute no node; merge aspects into children
                    for k in kids.iter_mut() {
                        for (tag, vals) in &s.sets {
                            let target = match tag {
                                None => k.untagged_mut(),
                                Some(tg) => {
                                    if !k
                                        .sets
                                        .iter()
                                        .any(|(x, _)| x.as_deref() == Some(tg.as_str()))
                                    {
                                        k.sets.push((Some(tg.clone()), Vec::new()));
                                    }
                                    &mut k
                                        .sets
                                        .iter_mut()
                                        .find(|(x, _)| x.as_deref() == Some(tg.as_str()))
                                        .unwrap()
                                        .1
                                }
                            };
                            for (a, v) in vals {
                                if !target.iter().any(|(x, _)| x == a) {
                                    target.push((a.clone(), v.clone()));
                                }
                            }
                        }
                        for ts in &s.tag_selectors {
                            if !k.tag_selectors.contains(ts) {
                                k.tag_selectors.push(ts.clone());
                            }
                        }
                    }
                    return Some(kids);
                }
                if !kids.is_empty() && !s.is_abstract {
                    let roll = SNode {
                        rollup: true,
                        ..Default::default()
                    };
                    if pco == "children-first" {
                        kids.push(roll);
                    } else {
                        kids.insert(0, roll);
                    }
                }
                s.children = kids;
                Some(vec![s])
            }
            DefKind::ConceptRel => self.concept_rel_nodes(r, &dn, &pco),
            DefKind::DimRel => self.dim_rel_nodes(r, &pco),
            DefKind::Aspect => self.aspect_nodes(t, b, &anc, r, &dn, facts, inherited),
        }
    }

    // ---------------------------------------------------------------- rule nodes

    fn rule_sets(&mut self, n: Node<'_>) -> Option<Vec<RuleSet>> {
        let mut sets = Vec::new();
        let untagged = self.eval_rules(n)?;
        sets.push((None, untagged));
        for rs in n.elements_named(TABLE_NS, "ruleSet") {
            let tag = rs.att("tag").map(|s| s.trim().to_string());
            let v = self.eval_rules(rs)?;
            sets.push((tag, v));
        }
        Some(sets)
    }

    fn xerr(&mut self, e: &crossfoot_xpath::XError, what: &str) {
        let code = xp::err_code(e);
        let code = if code.ends_with("XPTY0004")
            || code.ends_with("FORG0001")
            || code.ends_with("FORG0006")
        {
            "xbrlte:expressionNotCastableToRequiredType".to_string()
        } else {
            code
        };
        self.error(&code, format!("{}: {}", what, e.msg));
    }

    fn eval_qname_expr(&mut self, n: Node<'_>, expr: &str) -> Option<QName> {
        match self.eval(n, expr) {
            Ok(s) => match xp::single_atomic(&s).as_ref().and_then(atomic_qname) {
                Some(q) => Some(q),
                None => {
                    self.error(
                        "xbrlte:expressionNotCastableToRequiredType",
                        format!("{} is not a QName", expr),
                    );
                    None
                }
            },
            Err(e) => {
                self.xerr(&e, expr);
                None
            }
        }
    }

    fn eval_atomic(&mut self, n: Node<'_>, expr: &str) -> Option<Atomic> {
        match self.eval(n, expr) {
            Ok(s) => match xp::single_atomic(&s) {
                Some(a) => Some(a),
                None => {
                    self.error(
                        "xbrlte:expressionNotCastableToRequiredType",
                        format!("{} is not a single value", expr),
                    );
                    None
                }
            },
            Err(e) => {
                self.xerr(&e, expr);
                None
            }
        }
    }

    /// Evaluate the formula aspect rules among the children of a rule node / rule set.
    fn eval_rules(&mut self, n: Node<'_>) -> Option<Vec<(Aspect, AVal)>> {
        let mut out: Vec<(Aspect, AVal)> = Vec::new();
        for r in n.elements().filter(|e| e.ns() == FORMULA_NS) {
            match r.local() {
                "concept" => {
                    let q = if let Some(q) = qn_child(r, FORMULA_NS, "qname") {
                        q
                    } else if let Some(e) = r.first_element_named(FORMULA_NS, "qnameExpression") {
                        self.eval_qname_expr(e, &e.string_value())?
                    } else {
                        continue;
                    };
                    out.push((Aspect::Concept, AVal::QName(q)));
                }
                "entityIdentifier" => {
                    let scheme = match r.att("scheme") {
                        Some(s) => self.eval_atomic(r, s)?.to_string_owned(),
                        None => String::new(),
                    };
                    let value = match r.att("value") {
                        Some(s) => self.eval_atomic(r, s)?.to_string_owned(),
                        None => String::new(),
                    };
                    out.push((Aspect::Entity, AVal::Entity(scheme, value)));
                }
                "period" => {
                    let p = if r.first_element_named(FORMULA_NS, "forever").is_some() {
                        Period::Forever
                    } else if let Some(i) = r.first_element_named(FORMULA_NS, "instant") {
                        let a = self.eval_atomic(i, i.att("value").unwrap_or(""))?;
                        match to_date(&a, true) {
                            Some(d) => Period::Instant(d),
                            None => {
                                self.error(
                                    "xbrlte:expressionNotCastableToRequiredType",
                                    "instant is not a date",
                                );
                                return None;
                            }
                        }
                    } else if let Some(d) = r.first_element_named(FORMULA_NS, "duration") {
                        let s = self.eval_atomic(d, d.att("start").unwrap_or(""))?;
                        let e = self.eval_atomic(d, d.att("end").unwrap_or(""))?;
                        match (to_date(&s, false), to_date(&e, true)) {
                            (Some(s), Some(e)) => Period::Duration { start: s, end: e },
                            _ => {
                                self.error(
                                    "xbrlte:expressionNotCastableToRequiredType",
                                    "duration is not dates",
                                );
                                return None;
                            }
                        }
                    } else {
                        continue;
                    };
                    out.push((Aspect::Period, AVal::Period(p)));
                }
                "unit" => {
                    let mut num = Vec::new();
                    let mut den = Vec::new();
                    for m in r.elements() {
                        let Some(expr) = m.att("measure") else {
                            continue;
                        };
                        let q = self.eval_qname_expr(m, expr)?;
                        match m.local() {
                            "multiplyBy" => num.push(q),
                            "divideBy" => den.push(q),
                            _ => {}
                        }
                    }
                    num.sort();
                    den.sort();
                    out.push((Aspect::Unit, AVal::Unit(num, den)));
                }
                "explicitDimension" => {
                    let Some(dim) = r
                        .att("dimension")
                        .and_then(|d| r.resolve_qname(d.trim(), true))
                    else {
                        continue;
                    };
                    let v = if r.first_element_named(FORMULA_NS, "omit").is_some() {
                        AVal::Absent
                    } else if let Some(m) = r.first_element_named(FORMULA_NS, "member") {
                        if let Some(q) = qn_child(m, FORMULA_NS, "qname") {
                            AVal::QName(q)
                        } else if let Some(e) = m.first_element_named(FORMULA_NS, "qnameExpression")
                        {
                            AVal::QName(self.eval_qname_expr(e, &e.string_value())?)
                        } else {
                            continue;
                        }
                    } else {
                        continue;
                    };
                    out.push((Aspect::Dim(dim), v));
                }
                "typedDimension" => {
                    let Some(dim) = r
                        .att("dimension")
                        .and_then(|d| r.resolve_qname(d.trim(), true))
                    else {
                        continue;
                    };
                    let v = if r.first_element_named(FORMULA_NS, "omit").is_some() {
                        AVal::Absent
                    } else if let Some(val) = r.first_element_named(FORMULA_NS, "value") {
                        match val.elements().next() {
                            Some(c) => AVal::Typed(crate::aspects::elem_key(c), c.to_xml()),
                            None => continue,
                        }
                    } else if let Some(x) = r.first_element_named(FORMULA_NS, "xpath") {
                        match self.eval(x, &x.string_value()) {
                            Ok(s) => match s.first() {
                                Some(Item::Node(nd)) if s.len() == 1 => typed_from_xnode(nd),
                                _ => {
                                    self.error(
                                        "xbrlte:expressionNotCastableToRequiredType",
                                        "typed dimension xpath",
                                    );
                                    return None;
                                }
                            },
                            Err(e) => {
                                self.xerr(&e, "typed dimension xpath");
                                return None;
                            }
                        }
                    } else {
                        continue;
                    };
                    out.push((Aspect::Dim(dim), v));
                }
                "occEmpty" | "occFragments" | "occXpath" => {
                    let a = if r.att("occ").map(|s| s.trim()) == Some("segment") {
                        Aspect::Segment
                    } else {
                        Aspect::Scenario
                    };
                    let (key, xml) = match r.local() {
                        "occFragments" => {
                            let mut keys: Vec<String> =
                                r.elements().map(crate::aspects::elem_key).collect();
                            keys.sort();
                            (
                                keys.join(","),
                                r.elements().map(|e| e.to_xml()).collect::<String>(),
                            )
                        }
                        "occXpath" => match self.eval(r, r.att("select").unwrap_or("()")) {
                            Ok(s) => {
                                let mut keys: Vec<String> = Vec::new();
                                let mut xml = String::new();
                                for it in &s {
                                    if let Item::Node(nd) = it {
                                        if let AVal::Typed(k, x) = typed_from_xnode(nd) {
                                            keys.push(k);
                                            xml.push_str(&x);
                                        }
                                    }
                                }
                                keys.sort();
                                (keys.join(","), xml)
                            }
                            Err(e) => {
                                self.xerr(&e, "occXpath");
                                return None;
                            }
                        },
                        _ => (String::new(), String::new()),
                    };
                    out.push((a, AVal::Occ(key, xml)));
                }
                _ => {}
            }
        }
        Some(out)
    }

    // ---------------------------------------------------------------- relationship nodes

    fn rel_strings(
        &mut self,
        n: Node<'_>,
        local: &str,
        expr_local: &str,
    ) -> Option<Option<Vec<String>>> {
        let lits: Vec<String> = n
            .elements_named(TABLE_NS, local)
            .map(|c| c.string_value().trim().to_string())
            .collect();
        if !lits.is_empty() {
            return Some(Some(lits));
        }
        let mut out = Vec::new();
        let mut any = false;
        for e in n.elements_named(TABLE_NS, expr_local) {
            any = true;
            match self.eval(e, &e.string_value()) {
                Ok(s) => {
                    if s.len() != 1 {
                        self.error(
                            "xbrlte:expressionNotCastableToRequiredType",
                            format!("{} must be a single value", expr_local),
                        );
                        return None;
                    }
                    for a in xp::atomics(&s) {
                        out.push(a.to_string_owned());
                    }
                }
                Err(e) => {
                    self.xerr(&e, expr_local);
                    return None;
                }
            }
        }
        Some(if any { Some(out) } else { None })
    }

    fn rel_qnames(
        &mut self,
        n: Node<'_>,
        local: &str,
        expr_local: &str,
    ) -> Option<Option<Vec<QName>>> {
        let mut out = Vec::new();
        let mut any = false;
        for c in n
            .elements()
            .filter(|c| c.ns() == TABLE_NS && (c.local() == local || c.local() == expr_local))
        {
            any = true;
            if c.local() == local {
                match c.resolve_qname(c.string_value().trim(), true) {
                    Some(q) => out.push(q),
                    None => {
                        self.error("xbrlte:expressionNotCastableToRequiredType", "bad QName");
                        return None;
                    }
                }
            } else {
                match self.eval(c, &c.string_value()) {
                    Ok(s) => {
                        if s.len() != 1 {
                            self.error(
                                "xbrlte:expressionNotCastableToRequiredType",
                                format!("{} must be a single QName", expr_local),
                            );
                            return None;
                        }
                        for a in xp::atomics(&s) {
                            match atomic_qname(&a) {
                                Some(q) => out.push(q),
                                None => {
                                    self.error(
                                        "xbrlte:expressionNotCastableToRequiredType",
                                        "not a QName",
                                    );
                                    return None;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        self.xerr(&e, expr_local);
                        return None;
                    }
                }
            }
        }
        Some(if any { Some(out) } else { None })
    }

    fn formula_axis(&mut self, n: Node<'_>) -> Option<String> {
        if let Some(a) = child_text(n, "formulaAxis") {
            return Some(a);
        }
        if let Some(e) = n.first_element_named(TABLE_NS, "formulaAxisExpression") {
            match self.eval(e, &e.string_value()) {
                Ok(s) if s.len() == 1 => return Some(item_string(&s[0])),
                Ok(_) => {
                    self.error(
                        "xbrlte:expressionNotCastableToRequiredType",
                        "formulaAxis must be a single token",
                    );
                    return None;
                }
                Err(e) => {
                    self.xerr(&e, "formulaAxisExpression");
                    return None;
                }
            }
        }
        Some("descendant-or-self".into())
    }

    fn generations(&mut self, n: Node<'_>) -> Option<u64> {
        let text = if let Some(g) = child_text(n, "generations") {
            g
        } else if let Some(e) = n.first_element_named(TABLE_NS, "generationsExpression") {
            match self.eval(e, &e.string_value()) {
                Ok(s) if s.len() == 1 => item_string(&s[0]),
                Ok(_) => {
                    self.error(
                        "xbrlte:expressionNotCastableToRequiredType",
                        "generations must be a single integer",
                    );
                    return None;
                }
                Err(e) => {
                    self.xerr(&e, "generationsExpression");
                    return None;
                }
            }
        } else {
            return Some(0);
        };
        match text.trim().parse::<i64>() {
            Ok(v) if v >= 0 => Some(v as u64),
            _ => {
                self.error(
                    "xbrlte:expressionNotCastableToRequiredType",
                    "generations is not a non-negative integer",
                );
                None
            }
        }
    }

    fn concept_rel_nodes(
        &mut self,
        r: ResourceId,
        dn: &defn::DefNode,
        pco: &str,
    ) -> Option<Vec<SNode>> {
        let n = self.dts.resource_node(r);
        let sources = self
            .rel_qnames(n, "relationshipSource", "relationshipSourceExpression")?
            .unwrap_or_default();
        let sources = if sources.is_empty() {
            vec![QName::from_clark(XFI_ROOT)]
        } else {
            sources
        };
        let linkroles = match self.rel_strings(n, "linkrole", "linkroleExpression")? {
            Some(v) => v,
            None => vec![crossfoot_core::role::LINK.to_string()],
        };
        let arcroles = self
            .rel_strings(n, "arcrole", "arcroleExpression")?
            .unwrap_or_default();
        let linknames = self.rel_qnames(n, "linkname", "linknameExpression")?;
        let arcnames = self.rel_qnames(n, "arcname", "arcnameExpression")?;
        let axis = self.formula_axis(n)?;
        let valid = [
            "descendant",
            "descendant-or-self",
            "child",
            "child-or-self",
            "sibling",
            "sibling-or-self",
            "sibling-or-descendant",
            "sibling-or-descendant-or-self",
        ];
        if !valid.contains(&axis.as_str()) {
            self.error(
                "xbrlte:expressionNotCastableToRequiredType",
                format!("invalid formula axis {}", axis),
            );
            return None;
        }
        for lr in &linkroles {
            if lr.is_empty() || lr.contains("##") || lr.contains(' ') {
                self.error(
                    "xbrlte:expressionNotCastableToRequiredType",
                    format!("invalid linkrole {}", lr),
                );
                return None;
            }
        }
        for ar in &arcroles {
            if ar.is_empty() || ar.contains("##") || ar.contains(' ') {
                self.error(
                    "xbrlte:expressionNotCastableToRequiredType",
                    format!("invalid arcrole {}", ar),
                );
                return None;
            }
        }
        let mut gens = self.generations(n)?;
        if gens == 0
            && matches!(
                axis.as_str(),
                "child" | "child-or-self" | "sibling" | "sibling-or-self"
            )
        {
            gens = 1;
        }
        // the network: effective relationships matching the selectors
        let rels: Vec<RelId> = self
            .dts
            .networks
            .iter()
            .filter(|(k, _)| {
                arcroles.iter().any(|a| *a == *k.arcrole)
                    && linkroles.iter().any(|l| *l == *k.link_role)
                    && linknames
                        .as_ref()
                        .map(|v| v.contains(&k.link_name))
                        .unwrap_or(true)
                    && arcnames
                        .as_ref()
                        .map(|v| v.contains(&k.arc_name))
                        .unwrap_or(true)
            })
            .flat_map(|(_, v)| v.iter().copied())
            .collect();
        for &id in &rels {
            let an = self.dts.arc_node(id);
            if an.att("preferredLabel").is_some()
                && an
                    .attr("http://xbrl.org/2013/preferred-label", "preferredLabel")
                    .is_some()
            {
                self.error(
                    "xbrlte:ambiguousPreferredLabel",
                    "arc has both preferredLabel and gpl:preferredLabel",
                );
            }
        }
        let net = Network::new(self.dts, &rels);
        if net.networks > 1 {
            self.error(
                "xbrlte:ambiguousConceptNetwork",
                "concept relationship node spans several networks",
            );
            return None;
        }
        for s in &sources {
            if s.clark() == XFI_ROOT {
                continue;
            }
            match self.dts.concept(s) {
                Some(c)
                    if !matches!(
                        c.kind,
                        crossfoot_core::ConceptKind::Hypercube
                            | crossfoot_core::ConceptKind::Dimension
                    ) => {}
                _ => {
                    self.error(
                        "xbrlte:invalidConceptRelationshipSource",
                        format!("{} is not a concept", s),
                    );
                    return None;
                }
            }
        }
        let tag_sel = dn.tag_selector.clone();
        let mk = |me: &Renderer, q: &QName, rel: Option<RelId>| -> SNode {
            let mut tags: Vec<String> = tag_sel.iter().cloned().collect();
            if let Some(rid) = rel {
                let an = me.dts.arc_node(rid);
                let pl = me
                    .dts
                    .rel(rid)
                    .preferred_label
                    .as_deref()
                    .map(|s| s.to_string())
                    .or_else(|| {
                        an.attr("http://xbrl.org/2013/preferred-label", "preferredLabel")
                            .map(|s| s.trim().to_string())
                    });
                match pl.as_deref() {
                    Some("http://www.xbrl.org/2003/role/periodStartLabel") => {
                        tags.push("table.periodStart".into())
                    }
                    Some("http://www.xbrl.org/2003/role/periodEndLabel") => {
                        tags.push("table.periodEnd".into())
                    }
                    _ => {}
                }
            }
            SNode {
                defn: Some(r),
                is_abstract: me.dts.concept(q).map(|c| c.is_abstract).unwrap_or(false),
                sets: vec![(None, vec![(Aspect::Concept, AVal::QName(q.clone()))])],
                tag_selectors: tags,
                ..Default::default()
            }
        };
        let mut out: Vec<SNode> = Vec::new();
        for s in &sources {
            let is_root = s.clark() == XFI_ROOT;
            let descend = |me: &Renderer, q: &QName, depth: u64| -> Vec<SNode> {
                me.descend(&net, q, depth, gens, &mk)
            };
            match axis.as_str() {
                "descendant" | "child" => {
                    if is_root {
                        for (q, rel) in net.roots() {
                            let mut nd = mk(self, &q, rel);
                            if gens != 1 {
                                nd.children = descend(self, &q, 2);
                            }
                            out.push(nd);
                        }
                    } else {
                        out.extend(descend(self, s, 1));
                    }
                }
                "descendant-or-self" | "child-or-self" => {
                    if is_root {
                        for (q, rel) in net.roots() {
                            let mut nd = mk(self, &q, rel);
                            if gens != 1 {
                                nd.children = descend(self, &q, 2);
                            }
                            out.push(nd);
                        }
                    } else {
                        let mut nd = mk(self, s, None);
                        nd.children = descend(self, s, 1);
                        out.push(nd);
                    }
                }
                _ => {
                    // sibling axes
                    let with_self = axis.ends_with("-or-self");
                    let with_desc = axis.contains("descendant");
                    if is_root {
                        continue;
                    }
                    let parents = net.parents(s);
                    let sibs: Vec<(QName, Option<RelId>)> = if parents.is_empty() {
                        if net.is_root(s) {
                            net.roots()
                        } else {
                            vec![(s.clone(), None)]
                        }
                    } else {
                        parents
                            .iter()
                            .flat_map(|p| net.children(p).into_iter().map(|(q, r)| (q, Some(r))))
                            .collect()
                    };
                    for (q, rel) in sibs {
                        if q == *s {
                            if with_self {
                                let mut nd = mk(self, &q, rel);
                                if with_desc {
                                    nd.children = descend(self, &q, 1);
                                }
                                out.push(nd);
                            } else if with_desc {
                                out.extend(descend(self, &q, 1));
                            }
                        } else {
                            out.push(mk(self, &q, rel));
                        }
                    }
                }
            }
        }
        // trim childless abstract nodes, add roll-ups
        trim_abstract(&mut out);
        if out.is_empty() {
            self.error(
                "xbrlte:closedDefinitionNodeZeroCardinality",
                "concept relationship node contributes no nodes",
            );
            return None;
        }
        for nd in out.iter_mut() {
            add_rollups(nd, pco);
        }
        Some(out)
    }

    fn descend(
        &self,
        net: &Network,
        q: &QName,
        depth: u64,
        gens: u64,
        mk: &dyn Fn(&Renderer, &QName, Option<RelId>) -> SNode,
    ) -> Vec<SNode> {
        if gens != 0 && depth > gens {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (c, rel) in net.children(q) {
            let mut nd = mk(self, &c, Some(rel));
            if depth < 64 {
                nd.children = self.descend(net, &c, depth + 1, gens, mk);
            }
            out.push(nd);
        }
        out
    }

    fn dim_rel_nodes(&mut self, r: ResourceId, pco: &str) -> Option<Vec<SNode>> {
        let n = self.dts.resource_node(r);
        let dim = n
            .first_element_named(TABLE_NS, "dimension")
            .and_then(|c| c.resolve_qname(c.string_value().trim(), true));
        let sources = self
            .rel_qnames(n, "relationshipSource", "relationshipSourceExpression")?
            .unwrap_or_default();
        let linkrole = match self.rel_strings(n, "linkrole", "linkroleExpression")? {
            Some(v) if v.len() == 1 => Some(v[0].clone()),
            Some(_) => {
                self.error(
                    "xbrlte:expressionNotCastableToRequiredType",
                    "linkrole must be a single URI",
                );
                return None;
            }
            None => None,
        };
        if let Some(lr) = &linkrole {
            if lr.is_empty() || lr.contains("##") || lr.contains(' ') {
                self.error(
                    "xbrlte:expressionNotCastableToRequiredType",
                    format!("invalid linkrole {}", lr),
                );
                return None;
            }
        }
        let axis = self.formula_axis(n)?;
        if !matches!(
            axis.as_str(),
            "descendant" | "descendant-or-self" | "child" | "child-or-self"
        ) {
            self.error(
                "xbrlte:expressionNotCastableToRequiredType",
                format!("invalid formula axis {}", axis),
            );
            return None;
        }
        let mut gens = self.generations(n)?;
        if gens == 0 && axis.starts_with("child") {
            gens = 1;
        }
        let Some(dim) = dim else {
            self.error(
                "xbrlte:invalidExplicitDimensionQName",
                "dimension relationship node without a dimension",
            );
            return None;
        };
        let is_dim = self
            .dts
            .concept(&dim)
            .map(|c| c.kind == crossfoot_core::ConceptKind::Dimension && c.typed_domain.is_none())
            .unwrap_or(false);
        if !is_dim {
            self.error(
                "xbrlte:invalidExplicitDimensionQName",
                format!("{} is not an explicit dimension", dim),
            );
            return None;
        }
        for s in &sources {
            let ok = self
                .dts
                .concept(s)
                .map(|c| c.kind == crossfoot_core::ConceptKind::Item)
                .unwrap_or(false);
            if !ok {
                self.error(
                    "xbrlte:invalidDimensionRelationshipSource",
                    format!("{} is not a domain member", s),
                );
                return None;
            }
        }
        let tree = DimTree::new(self.dts, &dim, linkrole.as_deref());
        let with_self = axis.ends_with("-or-self");
        let dim_tag = self
            .model
            .nodes
            .get(&r)
            .and_then(|d| d.tag_selector.clone());
        let mk = |_me: &Renderer, q: &QName, usable: bool| -> SNode {
            SNode {
                defn: Some(r),
                is_abstract: !usable,
                sets: vec![(
                    None,
                    vec![(Aspect::Dim(dim.clone()), AVal::QName(q.clone()))],
                )],
                tag_selectors: dim_tag.iter().cloned().collect(),
                ..Default::default()
            }
        };
        fn build(
            me: &Renderer,
            tree: &DimTree,
            idx: usize,
            depth: u64,
            gens: u64,
            mk: &dyn Fn(&Renderer, &QName, bool) -> SNode,
        ) -> Vec<SNode> {
            if gens != 0 && depth > gens {
                return Vec::new();
            }
            let mut out = Vec::new();
            for &c in &tree.nodes[idx].children {
                let mut nd = mk(me, &tree.nodes[c].qname, tree.nodes[c].usable);
                nd.children = build(me, tree, c, depth + 1, gens, mk);
                out.push(nd);
            }
            out
        }
        let mut out = Vec::new();
        let starts: Vec<usize> = if sources.is_empty() {
            tree.nodes[0].children.clone()
        } else {
            let mut v = Vec::new();
            for s in &sources {
                if let Some(i) = tree.find(s) {
                    v.push(i);
                }
            }
            v
        };
        for i in starts {
            if with_self {
                let mut nd = mk(self, &tree.nodes[i].qname, tree.nodes[i].usable);
                nd.children = build(self, &tree, i, 1, gens, &mk);
                out.push(nd);
            } else {
                out.extend(build(self, &tree, i, 1, gens, &mk));
            }
        }
        trim_abstract(&mut out);
        for nd in out.iter_mut() {
            add_rollups(nd, pco);
        }
        if out.is_empty() {
            self.error(
                "xbrlte:closedDefinitionNodeZeroCardinality",
                "dimension relationship node contributes no nodes",
            );
            return None;
        }
        Some(out)
    }

    // ---------------------------------------------------------------- aspect nodes

    #[allow(clippy::too_many_arguments)]
    fn aspect_nodes(
        &mut self,
        t: &Table,
        b: ResourceId,
        anc: &[ResourceId],
        r: ResourceId,
        dn: &defn::DefNode,
        facts: &[FactInfo],
        inherited: &[(Aspect, AVal)],
    ) -> Option<Vec<SNode>> {
        let n = self.dts.resource_node(r);
        let Some(ae) = n.elements().find(|e| e.ns() == TABLE_NS) else {
            return Some(Vec::new());
        };
        let mut include_unreported = false;
        let aspect = match ae.local() {
            "conceptAspect" => Aspect::Concept,
            "unitAspect" => Aspect::Unit,
            "entityIdentifierAspect" => Aspect::Entity,
            "periodAspect" => Aspect::Period,
            "dimensionAspect" => {
                include_unreported = matches!(
                    ae.att("includeUnreportedValue").map(|s| s.trim()),
                    Some("true") | Some("1")
                );
                match ae.resolve_qname(ae.string_value().trim(), true) {
                    Some(q) => Aspect::Dim(q),
                    None => return Some(Vec::new()),
                }
            }
            _ => return Some(Vec::new()),
        };
        let filters = self
            .model
            .aspect_filters
            .get(&r)
            .cloned()
            .unwrap_or_default();
        let mut groups: Vec<(AVal, Vec<usize>)> = Vec::new();
        for (fi, f) in facts.iter().enumerate() {
            // values come from all (table-filtered) facts, not only those matching ancestors
            let mut ok = true;
            for (fr, compl) in &filters {
                if filters::matches(self, *fr, f) == *compl {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            // an explicit dimension's default member counts as reported
            let v = f.value(&aspect, &self.defaults);
            if v == AVal::Absent && !include_unreported {
                continue;
            }
            match groups.iter_mut().find(|(g, _)| match (&aspect, g) {
                (Aspect::Period, AVal::Period(p)) => {
                    matches!(&v, AVal::Period(q) if crate::aspects::period_eq(p, q))
                }
                _ => *g == v,
            }) {
                Some(g) => g.1.push(fi),
                None => groups.push((v, vec![fi])),
            }
        }
        let mut out = Vec::new();
        for (v, fis) in groups {
            let key = self.sort_key(&aspect, &v, facts, &fis);
            let mut s = SNode {
                defn: Some(r),
                sets: vec![(None, vec![(aspect.clone(), v.clone())])],
                tag_selectors: dn.tag_selector.iter().cloned().collect(),
                sort_key: key,
                ..Default::default()
            };
            let mut inh = inherited.to_vec();
            inh.push((aspect.clone(), v));
            let mut kids = Vec::new();
            for c in &dn.children {
                kids.extend(self.resolve_node(t, b, anc, *c, facts, &inh)?);
            }
            s.children = kids;
            out.push(s);
        }
        out.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        Some(out)
    }

    fn sort_key(&self, aspect: &Aspect, v: &AVal, facts: &[FactInfo], fis: &[usize]) -> String {
        match (aspect, v) {
            (_, AVal::Absent) => "\u{10FFFF}".into(),
            (Aspect::Concept, _) => format!(
                "{:09}",
                fis.iter().map(|i| facts[*i].doc_order).min().unwrap_or(0)
            ),
            (Aspect::Period, AVal::Period(Period::Instant(i))) => format!("1 {}", i.canonical()),
            (Aspect::Period, AVal::Period(Period::Duration { start, end })) => {
                format!("2 {} {}", start.canonical(), end.canonical())
            }
            (Aspect::Period, _) => "3 forever".into(),
            (Aspect::Unit, AVal::Unit(..)) => {
                let first = fis.iter().map(|i| facts[*i].id).min();
                let ui = first
                    .and_then(|fid| {
                        self.inst.and_then(|inst| {
                            inst.fact(fid)
                                .unit
                                .as_ref()
                                .and_then(|u| inst.units.get_index_of(u))
                        })
                    })
                    .unwrap_or(0);
                format!("{:05}", ui)
            }
            (Aspect::Entity, AVal::Entity(s, i)) => format!("{}#{}", s, i),
            (Aspect::Dim(_), AVal::QName(q)) => self
                .dts
                .label(q, None, Some("en"))
                .unwrap_or_else(|| q.lexical()),
            (Aspect::Dim(_), AVal::Typed(k, _)) => k.rsplit('|').next().unwrap_or("").to_string(),
            _ => String::new(),
        }
    }
}

fn typed_from_xnode(nd: &crossfoot_xpath::xml::tree::NodeRef) -> AVal {
    let name = nd
        .name()
        .map(|q| xp::cq(&q))
        .unwrap_or_else(|| QName::new("", ""));
    let text = nd.string_value();
    let key = format!("{}|{}", name.clark(), text.trim());
    let p = if name.prefix.is_empty() {
        "t".to_string()
    } else {
        name.prefix.to_string()
    };
    let mut xml = format!("<{}:{} xmlns:{}=\"", p, name.local, p);
    crossfoot_core::xml::escape_attr(&name.ns, &mut xml);
    xml.push_str("\">");
    crossfoot_core::xml::escape_text(&text, &mut xml);
    xml.push_str(&format!("</{}:{}>", p, name.local));
    AVal::Typed(key, xml)
}

pub fn item_string(i: &Item) -> String {
    match i {
        Item::Atomic(a) => a.to_string_owned(),
        Item::Node(n) => n.string_value(),
        _ => String::new(),
    }
}

fn check_missing(
    nodes: &[SNode],
    path: &mut Vec<BTreeSet<Aspect>>,
    covered: &BTreeSet<Aspect>,
    defaults: &BTreeMap<QName, QName>,
    missing: &mut bool,
) {
    for n in nodes {
        path.push(n.covers());
        if n.children.is_empty() {
            if !n.is_abstract {
                let have: BTreeSet<&Aspect> = path.iter().flatten().collect();
                for a in covered {
                    if have.contains(a) {
                        continue;
                    }
                    let ok = matches!(a, Aspect::Dim(d) if defaults.contains_key(d));
                    if !ok {
                        *missing = true;
                    }
                }
            }
        } else {
            check_missing(&n.children, path, covered, defaults, missing);
        }
        path.pop();
    }
}

fn own_dims(n: &SNode) -> BTreeSet<QName> {
    n.sets
        .iter()
        .flat_map(|(_, v)| v.iter())
        .filter_map(|(a, _)| match a {
            Aspect::Dim(d) => Some(d.clone()),
            _ => None,
        })
        .collect()
}

/// Siblings that do not cover a defaulted dimension covered by another sibling get it as a
/// deemed-defaulted (empty) constraint.
fn deem_defaults(
    nodes: &mut [SNode],
    inherited: &BTreeSet<QName>,
    defaults: &BTreeMap<QName, QName>,
) {
    let union: BTreeSet<QName> = nodes
        .iter()
        .flat_map(own_dims)
        .filter(|d| defaults.contains_key(d))
        .collect();
    for n in nodes.iter_mut() {
        let own = own_dims(n);
        let missing: Vec<QName> = union
            .iter()
            .filter(|d| !own.contains(*d) && !inherited.contains(*d))
            .cloned()
            .collect();
        for d in missing {
            n.untagged_mut().push((Aspect::Dim(d), AVal::Absent));
        }
        let mut inh = inherited.clone();
        inh.extend(own_dims(n));
        deem_defaults(&mut n.children, &inh, defaults);
    }
}

/// Remove childless abstract nodes (recursively).
fn trim_abstract(v: &mut Vec<SNode>) {
    for n in v.iter_mut() {
        trim_abstract(&mut n.children);
    }
    v.retain(|n| !(n.is_abstract && n.children.is_empty()));
}

/// Non-abstract nodes with children get a roll-up child (first for parent-first).
fn add_rollups(n: &mut SNode, pco: &str) {
    for c in n.children.iter_mut() {
        add_rollups(c, pco);
    }
    if !n.children.is_empty() && !n.is_abstract && !n.rollup {
        let roll = SNode {
            rollup: true,
            ..Default::default()
        };
        if pco == "children-first" {
            n.children.push(roll);
        } else {
            n.children.insert(0, roll);
        }
    }
}

/// Extend shallow leaves with roll-up chains so every leaf is at `depth`.
fn pad(n: &mut SNode, depth: usize, level: usize) {
    if n.children.is_empty() {
        if level < depth {
            let mut r = SNode {
                rollup: true,
                ..Default::default()
            };
            pad(&mut r, depth, level + 1);
            n.children.push(r);
        }
        return;
    }
    for c in n.children.iter_mut() {
        pad(c, depth, level + 1);
    }
}

/// Lay out the breakdowns of one axis: header rows per breakdown group and the leaf paths.
fn lay_breakdowns<'n>(
    defaults: &BTreeMap<QName, QName>,
    trees: &[&'n Vec<SNode>],
    depths: &[usize],
    i: usize,
    groups: &mut Vec<HeaderGroup>,
    path: &mut Vec<&'n SNode>,
    leaves: &mut Vec<Vec<&'n SNode>>,
) -> usize {
    if i >= trees.len() {
        leaves.push(path.clone());
        return 1;
    }
    let mut total = 0;
    for n in trees[i].iter() {
        total += lay_node(defaults, trees, depths, i, n, 0, groups, path, leaves);
    }
    if trees[i].is_empty() {
        // a breakdown without nodes contributes no leaves
        return 0;
    }
    total
}

#[allow(clippy::too_many_arguments)]
fn lay_node<'n>(
    defaults: &BTreeMap<QName, QName>,
    trees: &[&'n Vec<SNode>],
    depths: &[usize],
    i: usize,
    n: &'n SNode,
    level: usize,
    groups: &mut Vec<HeaderGroup>,
    path: &mut Vec<&'n SNode>,
    leaves: &mut Vec<Vec<&'n SNode>>,
) -> usize {
    let row = level;
    let pos = if row < groups[i].rows.len() {
        groups[i].rows[row].cells.push(HeaderCell::default());
        Some(groups[i].rows[row].cells.len() - 1)
    } else {
        None
    };
    path.push(n);
    let span = if n.children.is_empty() {
        lay_breakdowns(defaults, trees, depths, i + 1, groups, path, leaves)
    } else {
        let mut s = 0;
        for c in &n.children {
            s += lay_node(
                defaults,
                trees,
                depths,
                i,
                c,
                level + 1,
                groups,
                path,
                leaves,
            );
        }
        s
    };
    path.pop();
    if let Some(p) = pos {
        let cell = &mut groups[i].rows[row].cells[p];
        cell.span = span;
        cell.rollup = n.rollup;
        if !n.rollup {
            cell.labels = n.labels.clone();
        }
        cell.constraints = header_constraints(n, defaults);
    }
    span
}

fn tag_order(t: &Option<String>) -> u8 {
    match t {
        None => 2,
        Some(t) if t.to_ascii_lowercase().contains("start") => 1,
        Some(t) if t.to_ascii_lowercase().contains("end") => 3,
        _ => 0,
    }
}

fn header_constraints(n: &SNode, defaults: &BTreeMap<QName, QName>) -> Vec<Constraint> {
    let mut sets: Vec<&RuleSet> = n.sets.iter().collect();
    sets.sort_by_key(|(t, _)| tag_order(t));
    let mut out = Vec::new();
    for (tag, vals) in sets {
        let mut vals: Vec<&(Aspect, AVal)> = vals.iter().collect();
        vals.sort_by_key(|(a, _)| a.sort_key());
        for (a, v) in vals {
            let value = match (a, v) {
                (Aspect::Dim(d), AVal::QName(m)) if defaults.get(d) == Some(m) => {
                    ConstraintValue::Empty
                }
                _ => v.constraint_value(),
            };
            out.push(Constraint {
                tag: tag.clone(),
                aspect: a.name(),
                value,
            });
        }
    }
    out
}

/// A concept relationship network (selected relationships).
pub struct Network {
    /// from → [(to, rel)] in order.
    kids: HashMap<QName, Vec<(QName, RelId)>>,
    tos: HashMap<QName, Vec<QName>>,
    order: Vec<QName>,
    pub networks: usize,
}

impl Network {
    fn new(dts: &Dts, rels: &[RelId]) -> Network {
        let mut kids: HashMap<QName, Vec<(QName, RelId, f64)>> = HashMap::new();
        let mut tos: HashMap<QName, Vec<QName>> = HashMap::new();
        let mut order = Vec::new();
        let mut nets: BTreeSet<String> = BTreeSet::new();
        for &id in rels {
            let r = dts.rel(id);
            if let (Endpoint::Concept(f), Endpoint::Concept(t)) = (&r.from, &r.to) {
                nets.insert(format!(
                    "{}|{}|{}|{}",
                    r.arcrole,
                    r.link_role,
                    r.link_name.clark(),
                    r.arc_name.clark()
                ));
                let o: f64 = r.order.to_string().parse().unwrap_or(1.0);
                kids.entry(f.clone()).or_default().push((t.clone(), id, o));
                tos.entry(t.clone()).or_default().push(f.clone());
                if !order.contains(f) {
                    order.push(f.clone());
                }
            }
        }
        let kids = kids
            .into_iter()
            .map(|(k, mut v)| {
                v.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
                (k, v.into_iter().map(|(q, r, _)| (q, r)).collect())
            })
            .collect();
        Network {
            kids,
            tos,
            order,
            networks: nets.len(),
        }
    }
    fn children(&self, q: &QName) -> Vec<(QName, RelId)> {
        self.kids.get(q).cloned().unwrap_or_default()
    }
    fn parents(&self, q: &QName) -> Vec<QName> {
        let mut v: Vec<QName> = Vec::new();
        for p in self.tos.get(q).cloned().unwrap_or_default() {
            if !v.contains(&p) {
                v.push(p);
            }
        }
        v
    }
    fn is_root(&self, q: &QName) -> bool {
        self.kids.contains_key(q) && !self.tos.contains_key(q)
    }
    fn roots(&self) -> Vec<(QName, Option<RelId>)> {
        self.order
            .iter()
            .filter(|q| !self.tos.contains_key(*q))
            .map(|q| (q.clone(), None))
            .collect()
    }
}

/// The domain-member tree of an explicit dimension (dimension-domain then domain-member,
/// following targetRole).
pub struct DimTree {
    pub nodes: Vec<DimTreeNode>,
}

pub struct DimTreeNode {
    pub qname: QName,
    pub usable: bool,
    pub children: Vec<usize>,
}

impl DimTree {
    fn new(dts: &Dts, dim: &QName, linkrole: Option<&str>) -> DimTree {
        let mut t = DimTree {
            nodes: vec![DimTreeNode {
                qname: dim.clone(),
                usable: false,
                children: Vec::new(),
            }],
        };
        let from = Endpoint::Concept(dim.clone());
        let lr = linkrole.unwrap_or(crossfoot_core::role::LINK);
        let mut rels: Vec<RelId> = dts
            .from_rels(&from, crossfoot_core::arcrole::DIMENSION_DOMAIN, Some(lr))
            .map(|(id, _)| id)
            .collect();
        rels.sort_by(|a, b| {
            dts.rel(*a)
                .order
                .partial_cmp(&dts.rel(*b).order)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for id in rels {
            t.add(dts, 0, id, 0);
        }
        t
    }
    fn add(&mut self, dts: &Dts, parent: usize, rel: RelId, depth: usize) {
        let r = dts.rel(rel);
        let Endpoint::Concept(q) = &r.to else { return };
        let an = dts.arc_node(rel);
        let usable = !matches!(
            an.attr(crossfoot_core::ns::XBRLDT, "usable")
                .map(|s| s.trim()),
            Some("false") | Some("0")
        );
        let idx = self.nodes.len();
        self.nodes.push(DimTreeNode {
            qname: q.clone(),
            usable,
            children: Vec::new(),
        });
        self.nodes[parent].children.push(idx);
        if depth > 32 {
            return;
        }
        let target = an
            .attr(crossfoot_core::ns::XBRLDT, "targetRole")
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| r.link_role.to_string());
        let from = Endpoint::Concept(q.clone());
        let mut rels: Vec<RelId> = dts
            .from_rels(&from, crossfoot_core::arcrole::DOMAIN_MEMBER, Some(&target))
            .map(|(id, _)| id)
            .collect();
        rels.sort_by(|a, b| {
            dts.rel(*a)
                .order
                .partial_cmp(&dts.rel(*b).order)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for id in rels {
            self.add(dts, idx, id, depth + 1);
        }
    }
    fn find(&self, q: &QName) -> Option<usize> {
        (1..self.nodes.len()).find(|&i| self.nodes[i].qname == *q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(dim: &str, member: &str, children: Vec<SNode>) -> SNode {
        SNode {
            sets: vec![(
                None,
                vec![(
                    Aspect::Dim(QName::new("urn:t", dim)),
                    AVal::QName(QName::new("urn:t", member)),
                )],
            )],
            children,
            ..Default::default()
        }
    }

    fn lay(trees: &[&Vec<SNode>]) -> (Vec<HeaderGroup>, usize) {
        let depths: Vec<usize> = trees
            .iter()
            .map(|t| t.iter().map(|n| n.depth()).max().unwrap_or(0))
            .collect();
        let mut groups: Vec<HeaderGroup> = depths
            .iter()
            .map(|d| HeaderGroup {
                label: None,
                rows: (0..*d).map(|_| HeaderRow::default()).collect(),
            })
            .collect();
        let mut leaves = Vec::new();
        let defaults = BTreeMap::new();
        let n = lay_breakdowns(
            &defaults,
            trees,
            &depths,
            0,
            &mut groups,
            &mut Vec::new(),
            &mut leaves,
        );
        assert_eq!(n, leaves.len());
        (groups, n)
    }

    #[test]
    fn rollups_and_spans() {
        // d1 (non-abstract) with children d2, d3; parent-first puts the roll-up first
        let mut tree = vec![
            rule(
                "D",
                "d1",
                vec![rule("D", "d2", vec![]), rule("D", "d3", vec![])],
            ),
            rule("D", "d4", vec![]),
        ];
        for n in tree.iter_mut() {
            add_rollups(n, "parent-first");
        }
        let depth = tree.iter().map(|n| n.depth()).max().unwrap();
        for n in tree.iter_mut() {
            pad(n, depth, 1);
        }
        let (groups, leaves) = lay(&[&tree]);
        assert_eq!(leaves, 4);
        let r0: Vec<usize> = groups[0].rows[0].cells.iter().map(|c| c.span).collect();
        assert_eq!(r0, vec![3, 1]);
        let r1: Vec<(usize, bool)> = groups[0].rows[1]
            .cells
            .iter()
            .map(|c| (c.span, c.rollup))
            .collect();
        assert_eq!(r1, vec![(1, true), (1, false), (1, false), (1, true)]);
    }

    #[test]
    fn cartesian_product_repeats_second_breakdown() {
        let a = vec![rule("A", "a1", vec![]), rule("A", "a2", vec![])];
        let b = vec![
            rule("B", "b1", vec![]),
            rule("B", "b2", vec![]),
            rule("B", "b3", vec![]),
        ];
        let (groups, leaves) = lay(&[&a, &b]);
        assert_eq!(leaves, 6);
        assert_eq!(
            groups[0].rows[0]
                .cells
                .iter()
                .map(|c| c.span)
                .collect::<Vec<_>>(),
            vec![3, 3]
        );
        assert_eq!(groups[1].rows[0].cells.len(), 6);
    }

    #[test]
    fn deemed_defaults_on_siblings() {
        let mut defaults = BTreeMap::new();
        defaults.insert(QName::new("urn:t", "E"), QName::new("urn:t", "e0"));
        let mut nodes = vec![
            SNode {
                rollup: true,
                ..Default::default()
            },
            rule("E", "e1", vec![]),
        ];
        deem_defaults(&mut nodes, &BTreeSet::new(), &defaults);
        assert_eq!(
            nodes[0].untagged().unwrap(),
            &vec![(Aspect::Dim(QName::new("urn:t", "E")), AVal::Absent)]
        );
        assert_eq!(nodes[1].untagged().unwrap().len(), 1);
    }
}
