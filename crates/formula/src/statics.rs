//! Static analysis of formula linkbases (Variables 1.0, Formula 1.0, assertion, filter,
//! custom-function, message and severity specifications).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crossfoot_core::xml::Node;
use crossfoot_core::{Diagnostic, Dts, Endpoint, QName, ResourceId};

use crate::aspects::Aspect;
use crate::deps;
use crate::filters::*;
use crate::model::*;
use crate::output::{compile_rules, rule_source, RK, RV};
use crate::xp::{self, XQ};

struct S<'a> {
    dts: &'a Dts,
    m: Model,
    out: Vec<Diagnostic>,
}

const STD_FN_NS: &[&str] = &[
    "http://www.w3.org/2005/xpath-functions",
    "http://www.w3.org/2001/XMLSchema",
    "http://www.w3.org/2005/xpath-functions/math",
    "http://www.w3.org/2005/xpath-functions/map",
    "http://www.w3.org/2005/xpath-functions/array",
    xp::XFI,
    xp::XFF,
];

impl<'a> S<'a> {
    fn err(&mut self, code: &str, msg: impl Into<String>) {
        self.out.push(Diagnostic::error(code, msg));
    }
    fn node(&self, r: ResourceId) -> Node<'a> {
        self.dts.resource_node(r)
    }
    fn label(&self, r: ResourceId) -> String {
        let res = self.dts.resource(r);
        res.id
            .as_deref()
            .map(|s| s.to_string())
            .unwrap_or_else(|| res.xlabel.to_string())
    }
}

pub fn validate(dts: &Dts) -> Vec<Diagnostic> {
    let m = Model::load(dts);
    let mut s = S {
        dts,
        m,
        out: Vec::new(),
    };
    check_params(&mut s);
    check_custom_functions(&mut s);
    check_var_sets(&mut s);
    check_consistency(&mut s);
    check_severity(&mut s);
    check_messages(&mut s);
    check_equality_defs(&mut s);
    check_dimension_filters(&mut s);
    s.out
}

/// A static explicit-dimension filter must name an explicit dimension (Arelle raises this
/// when compiling the filter).
fn check_dimension_filters(s: &mut S<'_>) {
    const NS_DF: &str = "http://xbrl.org/2008/filter/dimension";
    for (i, r) in s.dts.resources.iter().enumerate() {
        if !r.element.is(NS_DF, "explicitDimension") {
            continue;
        }
        let n = s.node(ResourceId(i as u32));
        let Some(q) = n
            .elements()
            .find(|c| c.is(NS_DF, "dimension"))
            .and_then(|d| d.elements().find(|c| c.is(NS_DF, "qname")))
        else {
            continue;
        };
        let is_static = n
            .elements()
            .filter(|c| c.is(NS_DF, "member"))
            .all(|m| m.elements().any(|c| c.is(NS_DF, "qname")));
        if !is_static {
            continue;
        }
        let Some(dim) = crate::xp::resolve_qname(q, &q.string_value()) else {
            continue;
        };
        let explicit = s
            .dts
            .concept(&dim)
            .map(|c| c.kind == crossfoot_core::ConceptKind::Dimension && c.typed_domain.is_none())
            .unwrap_or(false);
        if !explicit {
            s.err(
                "xfie:invalidExplicitDimensionQName",
                format!("{} is not an explicit dimension concept QName", dim.clark()),
            );
        }
    }
}

fn check_params(s: &mut S<'_>) {
    let mut seen: HashSet<QName> = HashSet::new();
    let params = s.m.params.clone();
    for p in &params {
        if !seen.insert(p.name.clone()) {
            s.err(
                "xbrlve:parameterNameClash",
                format!(
                    "parameter name {} used on multiple parameters",
                    p.name.clark()
                ),
            );
        }
    }
    // cyclic dependencies among parameters
    let names: HashSet<QName> = params.iter().map(|p| p.name.clone()).collect();
    let deps: HashMap<QName, BTreeSet<QName>> = params
        .iter()
        .map(|p| {
            (
                p.name.clone(),
                deps::var_refs(s.node(p.res))
                    .into_iter()
                    .filter(|r| names.contains(r))
                    .collect(),
            )
        })
        .collect();
    let mut done: HashSet<QName> = HashSet::new();
    let mut progress = true;
    while progress {
        progress = false;
        for (n, d) in &deps {
            if !done.contains(n) && d.iter().all(|x| done.contains(x)) {
                done.insert(n.clone());
                progress = true;
            }
        }
    }
    for n in names {
        if !done.contains(&n) {
            s.err(
                "xbrlve:parameterCyclicDependencies",
                format!("parameter {} has cyclic dependencies", n.clark()),
            );
        }
    }
}

fn check_custom_functions(s: &mut S<'_>) {
    let fns = s.m.custom_fns.clone();
    let mut impl_targets: HashMap<ResourceId, usize> = HashMap::new();
    for cf in &fns {
        if &*cf.name.ns == xp::XFI {
            s.err(
                "xbrlve:noProhibitedNamespaceForCustomFunction",
                format!(
                    "custom function {} uses the function registry namespace",
                    cf.name.clark()
                ),
            );
        }
        let impls = s.m.targets(s.dts, cf.res, AR_FUNCTION_IMPL);
        if impls.len() > 1 {
            s.err(
                "xbrlcfie:tooManyCFIRelationships",
                format!(
                    "custom function {} has more than one implementation",
                    cf.name.clark()
                ),
            );
        }
        for i in impls {
            *impl_targets.entry(i).or_default() += 1;
            let n = s.node(i);
            let inputs = n.elements().filter(|c| c.is(NS_CFI, "input")).count();
            if inputs != cf.inputs.len() {
                s.err(
                    "xbrlcfie:inputMismatch",
                    format!(
                        "custom function {} signature has {} inputs, implementation {}",
                        cf.name.clark(),
                        cf.inputs.len(),
                        inputs
                    ),
                );
            }
        }
    }
    for (i, r) in s.dts.resources.iter().enumerate() {
        if r.element.is(NS_CFI, "implementation") {
            let rid = ResourceId(i as u32);
            match impl_targets.get(&rid) {
                None => s.err(
                    "xbrlcfie:missingCFIRelationship",
                    format!(
                        "custom function implementation {} has no signature",
                        r.xlabel
                    ),
                ),
                Some(n) if *n > 1 => s.err(
                    "xbrlcfie:tooManyCFIRelationships",
                    format!(
                        "custom function implementation {} is the target of several signatures",
                        r.xlabel
                    ),
                ),
                _ => {}
            }
        }
    }
}

fn fn_registry(m: &Model, dts: &Dts) -> Rc<HashMap<(XQ, usize), usize>> {
    Rc::new(crate::functions::registry(m, dts).0)
}

/// Compile an expression statically; report syntax, unknown function and undeclared
/// variable errors.
fn compile_check(
    s: &mut S<'_>,
    node: Node<'_>,
    expr: &str,
    globals: &Rc<HashMap<XQ, usize>>,
    fns: &Rc<HashMap<(XQ, usize), usize>>,
) {
    let sc = xp::static_ctx(node, globals, fns);
    if let Err(e) = xp::compile(expr, &sc) {
        let code = xp::err_code(&e);
        if code == "err:XPST0017" {
            // a prefixed function in a non-standard namespace with no signature
            if has_custom_call(node, expr) {
                s.err(
                    "xbrlve:noCustomFunctionSignature",
                    format!("no custom function signature: {}", e.msg),
                );
                return;
            }
        }
        if code == "err:XPST0008" {
            return; // reported as unresolvedDependency
        }
        s.err(&code, format!("{}: {}", expr.trim(), e.msg));
    }
}

fn has_custom_call(node: Node<'_>, expr: &str) -> bool {
    let b: Vec<char> = expr.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == ':' && i > 0 && (b[i - 1].is_alphanumeric() || b[i - 1] == '_') {
            let mut st = i;
            while st > 0
                && (b[st - 1].is_alphanumeric()
                    || b[st - 1] == '_'
                    || b[st - 1] == '-'
                    || b[st - 1] == '.')
            {
                st -= 1;
            }
            let prefix: String = b[st..i].iter().collect();
            let mut j = i + 1;
            while j < b.len()
                && (b[j].is_alphanumeric() || b[j] == '_' || b[j] == '-' || b[j] == '.')
            {
                j += 1;
            }
            let mut k = j;
            while k < b.len() && b[k].is_whitespace() {
                k += 1;
            }
            if k < b.len() && b[k] == '(' && (st == 0 || b[st - 1] != '$') {
                if let Some(ns) = node.lookup_namespace(&prefix) {
                    if !STD_FN_NS.contains(&ns) {
                        return true;
                    }
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    false
}

/// Every expression on a resource subtree: (element, expression text).
fn expressions<'a>(n: Node<'a>) -> Vec<(Node<'a>, String)> {
    let mut out = Vec::new();
    let el = n.name();
    let ns = &*el.ns;
    for a in n.attributes() {
        if !a.name.ns.is_empty() {
            continue;
        }
        let l = &*a.name.local;
        let is_expr = matches!(
            l,
            "test"
                | "select"
                | "value"
                | "fallbackValue"
                | "scheme"
                | "start"
                | "end"
                | "measure"
                | "date"
                | "time"
                | "location"
                | "minimum"
                | "absoluteAcceptanceRadius"
                | "proportionalAcceptanceRadius"
        );
        let is_expr = is_expr
            && !(ns == NS_EF && l == "scheme" && el.local.as_ref() == "regexpScheme")
            && !(ns == NS_FORMULA && matches!(l, "value") && el.local.as_ref() == "aspects");
        // formula:entityIdentifier @scheme/@value, formula:instant @value, duration @start/@end, multiplyBy @measure are expressions
        if is_expr {
            out.push((n, a.value.to_string()));
        }
    }
    for c in n.elements() {
        let cl = &*c.name().local;
        if matches!(
            cl,
            "qnameExpression"
                | "xpath"
                | "precision"
                | "decimals"
                | "linkroleExpression"
                | "linknameExpression"
                | "arcroleExpression"
                | "arcnameExpression"
                | "step"
                | "output"
        ) {
            out.push((c, c.string_value()));
        } else if cl == "occXpath" {
            if let Some(v) = c.att("select") {
                out.push((c, v.to_string()));
            }
        } else {
            out.extend(expressions(c));
        }
    }
    out
}

fn check_var_sets(s: &mut S<'_>) {
    let fns = fn_registry(&s.m, s.dts);
    let param_names: HashSet<QName> = s.m.params.iter().map(|p| p.name.clone()).collect();
    let var_sets = s.m.var_sets.clone();
    for vs in &var_sets {
        let vsn = s.node(vs.res);
        let label = s.label(vs.res);
        if vs.aspect_model != "dimensional" && vs.aspect_model != "non-dimensional" {
            s.err(
                "xbrlve:unknownAspectModel",
                format!(
                    "variable set {} has unknown aspect model {}",
                    label, vs.aspect_model
                ),
            );
        }
        // names
        let mut names: HashMap<QName, ResourceId> = HashMap::new();
        for va in &vs.vars {
            let arc = s.dts.arc_node(va.rel);
            if arc
                .att("name")
                .map(|n| xp::resolve_qname_nodefault(arc, n).is_none())
                .unwrap_or(true)
            {
                s.err(
                    "xbrlve:variableNameResolutionFailure",
                    format!("variable name on arc in {} cannot be resolved", label),
                );
                continue;
            }
            match names.get(&va.name) {
                Some(t) if *t != va.target => s.err(
                    "xbrlve:duplicateVariableNames",
                    format!(
                        "variable set {} has duplicate variable name {}",
                        label,
                        va.name.clark()
                    ),
                ),
                _ => {
                    names.insert(va.name.clone(), va.target);
                }
            }
        }
        let is_variable = |r: &ResourceId| {
            let e = &s.dts.resource(*r).element;
            e.is(NS_VARIABLE, "factVariable") || e.is(NS_VARIABLE, "generalVariable")
        };
        let defined: HashSet<QName> = names
            .keys()
            .cloned()
            .chain(param_names.iter().cloned())
            .collect();
        // dependencies
        let mut dep_map: Vec<(QName, BTreeSet<QName>)> = Vec::new();
        for va in &vs.vars {
            let refs = deps::var_res_refs(&s.m, s.dts, va.target);
            dep_map.push((va.name.clone(), refs));
            let tn = s.node(va.target);
            if tn.is(NS_VARIABLE, "factVariable") {
                if let Some(fb) = tn.att("fallbackValue") {
                    let mut fr = BTreeSet::new();
                    crate::deps::var_refs_text(tn, fb, &mut fr);
                    for r in fr {
                        if names.get(&r).map(&is_variable).unwrap_or(false) {
                            s.err(
                                "xbrlve:fallbackValueVariableReferenceNotAllowed",
                                format!(
                                    "fallback value of {} refers to variable {}",
                                    va.name.clark(),
                                    r.clark()
                                ),
                            );
                        }
                    }
                }
            }
        }
        let mut ordered: HashSet<QName> = HashSet::new();
        let mut progress = true;
        while progress {
            progress = false;
            for (n, d) in &dep_map {
                if !ordered.contains(n)
                    && d.iter()
                        .all(|x| param_names.contains(x) || ordered.contains(x))
                {
                    ordered.insert(n.clone());
                    progress = true;
                }
            }
        }
        for (n, d) in &dep_map {
            if ordered.contains(n) {
                continue;
            }
            let pending: Vec<&QName> = d
                .iter()
                .filter(|x| !param_names.contains(x) && !ordered.contains(x))
                .collect();
            if pending.iter().any(|x| !defined.contains(*x)) {
                s.err(
                    "xbrlve:unresolvedDependency",
                    format!(
                        "variable {} in {} depends on undefined variables",
                        n.clark(),
                        label
                    ),
                );
            }
            if pending.iter().any(|x| defined.contains(*x)) {
                s.err(
                    "xbrlve:cyclicDependencies",
                    format!(
                        "variable {} in {} has cyclic dependencies",
                        n.clark(),
                        label
                    ),
                );
            }
        }
        // variable-set level references
        let mut vs_refs: BTreeSet<QName> = BTreeSet::new();
        for a in vsn.attributes() {
            if a.name.ns.is_empty() && matches!(&*a.name.local, "test" | "value") {
                crate::deps::var_refs_text(vsn, &a.value, &mut vs_refs);
            }
        }
        for c in vsn.elements() {
            vs_refs.extend(deps::var_refs(c));
        }
        let builtin_vars = [
            QName::new("http://xbrl.org/2008/assertion/value", "test-expression"),
            QName::new(
                "http://xbrl.org/2008/assertion/existence",
                "test-expression",
            ),
        ];
        for r in &vs_refs {
            if !defined.contains(r) && !builtin_vars.contains(r) {
                s.err(
                    "xbrlve:unresolvedDependency",
                    format!("{} refers to undefined variable {}", label, r.clark()),
                );
            }
        }
        for pre in &vs.preconditions {
            for r in deps::var_refs(s.node(*pre)) {
                if !defined.contains(&r) {
                    s.err(
                        "xbrlve:unresolvedDependency",
                        format!(
                            "precondition of {} refers to undefined variable {}",
                            label,
                            r.clark()
                        ),
                    );
                }
            }
        }
        if vs.kind == SetKind::Existence {
            if let Some(t) = vsn.att("test") {
                let mut r = BTreeSet::new();
                crate::deps::var_refs_text(vsn, t, &mut r);
                for x in r {
                    if names.get(&x).map(&is_variable).unwrap_or(false) {
                        s.err(
                            "xbrleae:variableReferenceNotAllowed",
                            format!(
                                "existence assertion {} test refers to variable {}",
                                label,
                                x.clark()
                            ),
                        );
                    }
                }
            }
        }
        // group filters may not reference variables
        for gf in &vs.group_filters {
            let mut refs = deps::var_refs(s.node(gf.filter));
            for f in sub_filters(&s.m, s.dts, gf.filter) {
                refs.extend(deps::var_refs(s.node(f)));
            }
            for r in refs {
                if names.get(&r).map(&is_variable).unwrap_or(false) {
                    s.err(
                        "xbrlve:factVariableReferenceNotAllowed",
                        format!(
                            "variable set filter of {} refers to variable {}",
                            label,
                            r.clark()
                        ),
                    );
                }
            }
        }
        // filter aspect model
        for va in &vs.vars {
            if s.dts
                .resource(va.target)
                .element
                .is(NS_VARIABLE, "factVariable")
            {
                let arcs = s.m.var_filters(s.dts, va.target);
                check_filter_aspect_model(s, vs, &arcs);
            }
        }
        // compile expressions in scope
        let mut g: HashMap<XQ, usize> = HashMap::new();
        for (i, q) in defined.iter().enumerate() {
            g.insert(xp::xq(q), i);
        }
        for (i, q) in builtin_vars.iter().enumerate() {
            g.insert(xp::xq(q), 10000 + i);
        }
        let g = Rc::new(g);
        let mut nodes: Vec<Node<'_>> = vec![vsn];
        for va in &vs.vars {
            if !s
                .dts
                .resource(va.target)
                .element
                .is(NS_VARIABLE, "parameter")
            {
                nodes.push(s.node(va.target));
                for f in deps::filters_of(&s.m, s.dts, va.target) {
                    nodes.push(s.node(f));
                }
            }
        }
        for gf in &vs.group_filters {
            nodes.push(s.node(gf.filter));
        }
        for p in &vs.preconditions {
            nodes.push(s.node(*p));
        }
        for n in nodes {
            for (en, e) in expressions(n) {
                compile_check(s, en, &e, &g, &fns);
            }
        }
        if vs.kind == SetKind::Formula {
            check_formula_rules(s, vs, &names);
        }
    }
}

fn sub_filters(m: &Model, dts: &Dts, f: ResourceId) -> Vec<ResourceId> {
    let mut out = Vec::new();
    let mut stack = vec![f];
    let mut seen = HashSet::new();
    while let Some(x) = stack.pop() {
        if !seen.insert(x) {
            continue;
        }
        for a in m.arcs_from(dts, x, AR_BOOLEAN_FILTER) {
            out.push(a.filter);
            stack.push(a.filter);
        }
    }
    out
}

fn static_covers(s: &S<'_>, f: ResourceId) -> (Vec<Aspect>, bool) {
    let n = s.node(f);
    let ns = &*n.name().ns;
    let local = n.local();
    let v = match ns {
        NS_CF | NS_CRF => vec![Aspect::Concept],
        NS_EF => vec![Aspect::Entity],
        NS_PF => vec![Aspect::Period],
        NS_TF => vec![Aspect::Location],
        NS_UF => vec![Aspect::Unit],
        NS_SSF => vec![if local == "segment" {
            Aspect::CSeg
        } else {
            Aspect::CScen
        }],
        NS_DF => vec![Aspect::Dim(QName::new("", "?"))],
        NS_MF => match local {
            "matchConcept" => vec![Aspect::Concept],
            "matchLocation" => vec![Aspect::Location],
            "matchUnit" => vec![Aspect::Unit],
            "matchEntityIdentifier" => vec![Aspect::Entity],
            "matchPeriod" => vec![Aspect::Period],
            "matchSegment" => vec![Aspect::CSeg],
            "matchScenario" => vec![Aspect::CScen],
            "matchNonXDTSegment" => vec![Aspect::NSeg],
            "matchNonXDTScenario" => vec![Aspect::NScen],
            "matchDimension" => vec![Aspect::Dim(QName::new("", "?"))],
            _ => vec![],
        },
        NS_ACF => {
            let mut out = vec![];
            let mut all = false;
            for a in n.elements().filter(|c| c.is(NS_ACF, "aspect")) {
                match a.string_value().trim() {
                    "all" => all = true,
                    "dimensions" => {}
                    t => {
                        if let Some(x) = Aspect::from_token(t) {
                            out.push(x);
                        }
                    }
                }
            }
            for d in n
                .descendants()
                .filter(|c| c.is_element() && c.is(NS_ACF, "qname"))
            {
                if d.parent_element()
                    .map(|p| p.local() != "excludeDimension")
                    .unwrap_or(true)
                {
                    if let Some(q) = xp::resolve_qname(d, &d.string_value()) {
                        out.push(Aspect::Dim(q));
                    }
                }
            }
            return (out, all);
        }
        _ => vec![],
    };
    (v, false)
}

fn check_filter_aspect_model(s: &mut S<'_>, vs: &VarSet, arcs: &[FilterArc]) {
    if vs.aspect_model != "dimensional" && vs.aspect_model != "non-dimensional" {
        return;
    }
    let uncoverable: Vec<Aspect> = if vs.dimensional {
        vec![Aspect::CSeg, Aspect::CScen]
    } else {
        vec![Aspect::NSeg, Aspect::NScen, Aspect::Dims]
    };
    let mut acf: HashMap<Aspect, bool> = HashMap::new();
    for arc in arcs {
        let n = s.node(arc.filter);
        let (covers, all) = static_covers(s, arc.filter);
        if n.is(NS_ACF, "aspectCover") {
            for a in &covers {
                match acf.get(a) {
                    Some(c) if *c != arc.cover => s.err(
                        "xbrlacfe:inconsistentAspectCoverFilters",
                        "aspect cover filters with inconsistent cover",
                    ),
                    Some(_) => {}
                    None => {
                        acf.insert(a.clone(), arc.cover);
                    }
                }
            }
        }
        if !all
            && ((covers.iter().any(|a| matches!(a, Aspect::Dim(_)))
                && uncoverable.contains(&Aspect::Dims))
                || covers.iter().any(|a| uncoverable.contains(a)))
        {
            s.err(
                "xbrlve:filterAspectModelMismatch",
                format!(
                    "filter {} covers an aspect not in aspect model {}",
                    n.local(),
                    vs.aspect_model
                ),
            );
        }
        if n.name().ns.as_ref() == NS_BF {
            let sub = s.m.arcs_from(s.dts, arc.filter, AR_BOOLEAN_FILTER);
            for sa in &sub {
                if s.node(sa.filter).is(NS_ACF, "aspectCover") {
                    s.err(
                        "xbrlacfe:aspectCoverSubfilterNotAllowed",
                        "aspect cover filter used as a boolean subfilter",
                    );
                }
            }
            check_filter_aspect_model(s, vs, &sub);
        }
    }
}

fn check_formula_rules(s: &mut S<'_>, vs: &VarSet, names: &HashMap<QName, ResourceId>) {
    let f = s.node(vs.res);
    let label = s.label(vs.res);
    let rules = compile_rules(f);
    let has = |k: &RK| rules.vals.contains_key(k) || rules.progs.contains_key(k);
    let has_desc = |local: &str| {
        f.descendants()
            .any(|d| d.is_element() && d.is(NS_FORMULA, local))
    };
    if !rules.conflicts.is_empty() {
        s.err(
            "xbrlfe:conflictingAspectRules",
            format!(
                "formula {} has conflicting aspect rules: {:?}",
                label, rules.conflicts
            ),
        );
    }
    if !(has(&RK::Concept) || rule_source(f, &RK::Concept).is_some()) {
        if has_desc("concept") {
            s.err(
                "xbrlfe:incompleteConceptRule",
                format!("formula {} concept rule incomplete", label),
            );
        } else {
            s.err(
                "xbrlfe:missingConceptRule",
                format!("formula {} has no concept rule", label),
            );
        }
    }
    if !(has(&RK::Scheme) || rule_source(f, &RK::Scheme).is_some())
        || !(has(&RK::Value) || rule_source(f, &RK::Value).is_some())
    {
        if has_desc("entityIdentifier") {
            s.err(
                "xbrlfe:incompleteEntityIdentifierRule",
                format!("formula {} entity identifier rule incomplete", label),
            );
        } else {
            s.err(
                "xbrlfe:missingEntityIdentifierRule",
                format!("formula {} has no entity identifier rule", label),
            );
        }
    }
    if !(has(&RK::PeriodType) || rule_source(f, &RK::PeriodType).is_some()) {
        if has_desc("period") {
            s.err(
                "xbrlfe:incompletePeriodRule",
                format!("formula {} period rule incomplete", label),
            );
        } else {
            s.err(
                "xbrlfe:missingPeriodRule",
                format!("formula {} has no period rule", label),
            );
        }
    }
    // static concept
    let mut concept = match rules.vals.get(&RK::Concept).and_then(|v| v.first()) {
        Some(RV::Q(q)) => s.dts.concept(q),
        _ => None,
    };
    if concept.is_none() {
        if let Some(src) = rule_source(f, &RK::Concept) {
            if let Some(var) = names.get(&src) {
                if s.dts.resource(*var).element.is(NS_VARIABLE, "factVariable") {
                    let mut arcs = vs.group_filters.clone();
                    arcs.extend(s.m.var_filters(s.dts, *var));
                    'outer: for a in arcs {
                        let n = s.node(a.filter);
                        if n.is(NS_CF, "conceptName") {
                            for q in n
                                .descendants()
                                .filter(|d| d.is_element() && d.is(NS_CF, "qname"))
                            {
                                if let Some(qq) = xp::resolve_qname(q, &q.string_value()) {
                                    concept = s.dts.concept(&qq);
                                    if concept.map(|c| c.is_numeric).unwrap_or(false) {
                                        break 'outer;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let unit_source = |acc_formula: bool| -> bool {
        let units: Vec<Node<'_>> = f
            .descendants()
            .filter(|d| d.is_element() && d.is(NS_FORMULA, "unit"))
            .collect();
        let start = units.first().copied().unwrap_or(f);
        let mut cur = Some(start);
        while let Some(n) = cur {
            if n == f && !acc_formula {
                return false;
            }
            if n.att("source").is_some() {
                return true;
            }
            if n == f {
                break;
            }
            cur = n.parent_element();
        }
        false
    };
    if let Some(c) = concept {
        let has_md = has(&RK::MultiplyBy)
            || has(&RK::DivideBy)
            || rule_source(f, &RK::MultiplyBy).is_some()
            || rule_source(f, &RK::DivideBy).is_some();
        if c.is_numeric {
            if !(has_md || unit_source(true)) {
                if has_desc("unit") {
                    s.err(
                        "xbrlfe:missingSAVForUnitRule",
                        format!("formula {} unit rule has no source", label),
                    );
                } else {
                    s.err(
                        "xbrlfe:missingUnitRule",
                        format!("formula {} has no unit rule", label),
                    );
                }
            }
        } else if has_md || unit_source(false) {
            s.err(
                "xbrlfe:conflictingAspectRules",
                format!(
                    "formula {} has a unit rule for a non-numeric concept",
                    label
                ),
            );
        }
        let pt = match rules.vals.get(&RK::PeriodType).and_then(|v| v.first()) {
            Some(RV::S(s)) => Some(s.clone()),
            _ => None,
        };
        match (c.period_type, pt.as_deref()) {
            (Some(crossfoot_core::PeriodType::Duration), Some("instant"))
            | (Some(crossfoot_core::PeriodType::Instant), Some("duration" | "forever")) => {
                s.err(
                    "xbrlfe:conflictingAspectRules",
                    format!(
                        "formula {} period rule conflicts with the concept period type",
                        label
                    ),
                );
            }
            _ => {}
        }
    }
    // dimension rules
    for d in f.descendants().filter(|d| {
        d.is_element()
            && &*d.name().ns == NS_FORMULA
            && matches!(d.local(), "explicitDimension" | "typedDimension")
    }) {
        let explicit = d.local() == "explicitDimension";
        let Some(dq) = d.att("dimension").and_then(|x| xp::resolve_qname(d, x)) else {
            continue;
        };
        let dc = s.dts.concept(&dq);
        let ok = match dc {
            Some(c) => {
                c.kind == crossfoot_core::ConceptKind::Dimension
                    && (c.typed_domain.is_some() != explicit)
            }
            None => false,
        };
        if !ok {
            s.err(
                if explicit {
                    "xbrlfe:badUsageOfExplicitDimensionRule"
                } else {
                    "xbrlfe:badUsageOfTypedDimensionRule"
                },
                format!(
                    "formula {} dimension rule {} does not identify a matching dimension",
                    label,
                    dq.clark()
                ),
            );
            continue;
        }
        if d.elements().next().is_none() {
            let mut cur = Some(d);
            let mut found = false;
            while let Some(n) = cur {
                if n.att("source").is_some() {
                    found = true;
                    break;
                }
                if n == f {
                    break;
                }
                cur = n.parent_element();
            }
            if !found {
                s.err(
                    if explicit {
                        "xbrlfe:missingSAVForExplicitDimensionRule"
                    } else {
                        "xbrlfe:missingSAVForTypedDimensionRule"
                    },
                    format!("formula {} dimension rule {} has no SAV", label, dq.clark()),
                );
            }
        }
    }
    if !vs.dimensional
        && f.descendants().any(|d| {
            d.is_element() && d.is(NS_FORMULA, "explicitDimension")
                || d.is_element() && d.is(NS_FORMULA, "typedDimension")
        })
    {
        s.err(
            "xbrlfe:unrecognisedAspectRule",
            format!(
                "formula {} has dimension rules in the non-dimensional aspect model",
                label
            ),
        );
    }
    // sources
    let mut srcs: Vec<Node<'_>> = vec![f];
    srcs.extend(
        f.descendants()
            .filter(|d| d.is_element() && &*d.name().ns == NS_FORMULA && d.att("source").is_some()),
    );
    for se in srcs {
        let Some(sv) = se.att("source") else { continue };
        let Some(q) = xp::resolve_qname_nodefault(se, sv) else {
            s.err(
                "xbrlfe:nonexistentSourceVariable",
                format!("formula {} source {} cannot be resolved", label, sv),
            );
            continue;
        };
        if q.is(NS_FORMULA, "uncovered") {
            if !vs.implicit {
                s.err(
                    "xbrlfe:illegalUseOfUncoveredQName",
                    format!(
                        "formula {} uses formula:uncovered without implicit filtering",
                        label
                    ),
                );
            }
            continue;
        }
        match names.get(&q) {
            None => s.err(
                "xbrlfe:nonexistentSourceVariable",
                format!(
                    "formula {} source {} is not a variable of the set",
                    label,
                    q.clark()
                ),
            ),
            Some(v) => {
                let vn = s.node(*v);
                if !vn.is(NS_VARIABLE, "factVariable") {
                    s.err(
                        "xbrlfe:nonexistentSourceVariable",
                        format!(
                            "formula {} source {} is not a fact variable",
                            label,
                            q.clark()
                        ),
                    );
                } else if vn.att("fallbackValue").is_some() {
                    s.err(
                        "xbrlfe:bindEmptySourceVariable",
                        format!(
                            "formula {} source {} has a fallback value",
                            label,
                            q.clark()
                        ),
                    );
                } else if se == f
                    && vn
                        .att("bindAsSequence")
                        .map(|b| b.trim() == "true")
                        .unwrap_or(false)
                {
                    s.err(
                        "xbrlfe:defaultAspectValueConflicts",
                        format!("formula {} source {} binds as a sequence", label, q.clark()),
                    );
                }
            }
        }
    }
}

fn check_consistency(s: &mut S<'_>) {
    for (i, r) in s.dts.resources.iter().enumerate() {
        if !r.element.is(
            "http://xbrl.org/2008/assertion/consistency",
            "consistencyAssertion",
        ) {
            continue;
        }
        let rid = ResourceId(i as u32);
        let n = s.dts.resource_node(rid);
        if n.att("absoluteAcceptanceRadius").is_some()
            && n.att("proportionalAcceptanceRadius").is_some()
        {
            s.out.push(Diagnostic::error(
                "xbrlcae:acceptanceRadiusConflict",
                format!("consistency assertion {} has both radii", r.xlabel),
            ));
        }
        for t in s.m.targets(s.dts, rid, AR_CONSIS_PARAM) {
            let e = &s.dts.resource(t).element;
            if e.is(NS_VARIABLE, "factVariable") || e.is(NS_VARIABLE, "generalVariable") {
                s.out.push(Diagnostic::error(
                    "xbrlcae:variablesNotAllowed",
                    format!("consistency assertion {} has a variable", r.xlabel),
                ));
            }
        }
    }
}

fn is_assertion(el: &QName) -> bool {
    el.is(NS_VA, "valueAssertion")
        || el.is(NS_EA, "existenceAssertion")
        || el.is(
            "http://xbrl.org/2008/assertion/consistency",
            "consistencyAssertion",
        )
}

fn check_severity(s: &mut S<'_>) {
    for ar in [AR_UNSAT_SEVERITY, AR_UNSAT_SEVERITY_2022] {
        let mut from_count: HashMap<String, usize> = HashMap::new();
        let rels: Vec<_> = s
            .dts
            .relationships(ar, None)
            .map(|(_, r)| r.clone())
            .collect();
        for r in rels {
            let fkey = format!("{:?}", r.from);
            *from_count.entry(fkey).or_default() += 1;
            let from_ok = match s.m.endpoint_res(&r.from) {
                Some(f) => is_assertion(&s.dts.resource(f).element),
                None => false,
            };
            if !from_ok {
                s.out.push(Diagnostic::error(
                    "seve:assertionSeveritySourceError",
                    "source of assertion-unsatisfied-severity relationship must be an assertion",
                ));
            }
            let to_ok = match s.m.endpoint_res(&r.to) {
                Some(t) => {
                    let res = s.dts.resource(t);
                    let e = &res.element;
                    if e.local.as_ref() == "expression" {
                        true
                    } else {
                        let uri = &*s.dts.doc(res.doc).uri;
                        let sev_ns = e.ns.contains("assertion-severity");
                        sev_ns
                            && matches!(&*e.local, "ok" | "warning" | "error")
                            && uri.ends_with("severities.xml")
                    }
                }
                None => false,
            };
            if !to_ok {
                s.out.push(Diagnostic::error("seve:assertionSeverityTargetError", "target of assertion-unsatisfied-severity relationship must be a severity in the published severities linkbase"));
            }
        }
        for (_, c) in from_count {
            if c > 1 {
                s.out.push(Diagnostic::error(
                    "seve:multipleSeveritiesForAssertionError",
                    "assertion has more than one severity",
                ));
            }
        }
    }
}

fn check_messages(s: &mut S<'_>) {
    for (i, r) in s.dts.resources.iter().enumerate() {
        if !r.element.is(NS_MSG, "message") {
            continue;
        }
        let n = s.dts.resource_node(ResourceId(i as u32));
        if let Err(code) = crate::messages::parse(&n.string_value()) {
            s.out.push(Diagnostic::error(
                code,
                format!("message {} has unbalanced braces", r.xlabel),
            ));
        }
        if n.lang().map(|l| l.is_empty()).unwrap_or(true) {
            s.out.push(Diagnostic::error(
                "xbrlmsge:missingMessageLanguage",
                format!("message {} has no xml:lang", r.xlabel),
            ));
        }
    }
}

fn check_equality_defs(s: &mut S<'_>) {
    let mut seen: HashSet<String> = HashSet::new();
    let rels: Vec<Endpoint> = s
        .dts
        .relationships(AR_EQUALITY_DEF, None)
        .map(|(_, r)| r.from.clone())
        .collect();
    for f in rels {
        if !seen.insert(format!("{:?}", f)) {
            s.out.push(Diagnostic::error(
                "xbrlve:multipleTypedDimensionEqualityDefinitions",
                "multiple typed dimension equality definitions",
            ));
        }
    }
}
