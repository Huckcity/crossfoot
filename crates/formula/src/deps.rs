//! Variable references and evaluation order within variable sets.

use std::collections::{BTreeSet, HashSet};

use crossfoot_core::xml::{Node, NodeKind};
use crossfoot_core::{Dts, QName, ResourceId};

use crate::model::*;
use crate::xp;

fn scan(text: &str, ctx: Node<'_>, out: &mut BTreeSet<QName>) {
    // parse with the XPath parser, collecting free variables (range variables excluded)
    let fv = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut sc = xp::static_ctx(
        ctx,
        &std::rc::Rc::new(std::collections::HashMap::new()),
        &std::rc::Rc::new(std::collections::HashMap::new()),
    );
    sc.free_vars = Some(fv.clone());
    sc.lenient_fns = true;
    if crossfoot_xpath::xpath::XPath::compile(text, &sc).is_ok() {
        for q in fv.borrow().iter() {
            out.insert(xp::cq(q));
        }
        return;
    }
    let b = text.as_bytes();
    let mut i = 0;
    let mut in_str: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = in_str {
            if c == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        if c == b'"' || c == b'\'' {
            in_str = Some(c);
            i += 1;
            continue;
        }
        if c == b'$' {
            let mut j = i + 1;
            while j < b.len() && (b[j] as char).is_whitespace() {
                j += 1;
            }
            let start = j;
            while j < b.len() {
                let ch = b[j] as char;
                if ch.is_alphanumeric()
                    || ch == '_'
                    || ch == '-'
                    || ch == '.'
                    || ch == ':'
                    || b[j] >= 0x80
                {
                    j += 1;
                } else {
                    break;
                }
            }
            let name = text[start..j].trim_end_matches(['.', ':']);
            if !name.is_empty() {
                if let Some(q) = xp::resolve_qname_nodefault(ctx, name) {
                    out.insert(q);
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
}

/// `$name` references in the expressions of an element subtree (attributes and text), plus
/// `variable` attributes and `variable` child elements naming variables.
pub fn var_refs(node: Node<'_>) -> BTreeSet<QName> {
    let mut out = BTreeSet::new();
    refs_into(node, &mut out);
    out
}

fn refs_into(n: Node<'_>, out: &mut BTreeSet<QName>) {
    match n.kind() {
        NodeKind::Element => {
            for a in n.attributes() {
                if a.name.ns.is_empty() && &*a.name.local == "variable" {
                    if let Some(q) = xp::resolve_qname_nodefault(n, &a.value) {
                        out.insert(q);
                    }
                } else if a.name.ns.is_empty()
                    && matches!(
                        &*a.name.local,
                        "name" | "dimension" | "source" | "output" | "type" | "as"
                    )
                {
                    // QNames, not expressions
                } else {
                    scan(&a.value, n, out);
                }
            }
            if &*n.name().local == "variable" && is_formula_ns(&n.name().ns) {
                if let Some(q) = xp::resolve_qname_nodefault(n, &n.string_value()) {
                    out.insert(q);
                }
                return;
            }
            for c in n.children() {
                refs_into(c, out);
            }
        }
        NodeKind::Text => {
            if let (Some(t), Some(p)) = (n.text(), n.parent_element()) {
                if matches!(
                    &*p.name().local,
                    "qname"
                        | "linkrole"
                        | "arcrole"
                        | "linkname"
                        | "arcname"
                        | "aspect"
                        | "axis"
                        | "generations"
                ) {
                    return;
                }
                scan(t, p, out);
            }
        }
        _ => {}
    }
}

/// All filter resources reachable from a variable (variable-filter, then boolean-filter arcs).
pub fn filters_of(m: &Model, dts: &Dts, var: ResourceId) -> Vec<ResourceId> {
    let mut out = Vec::new();
    let mut stack: Vec<ResourceId> = m
        .var_filters(dts, var)
        .into_iter()
        .map(|a| a.filter)
        .collect();
    let mut seen = HashSet::new();
    while let Some(f) = stack.pop() {
        if !seen.insert(f) {
            continue;
        }
        out.push(f);
        for a in m.arcs_from(dts, f, AR_BOOLEAN_FILTER) {
            stack.push(a.filter);
        }
    }
    out
}

/// Variable references of a variable resource including its filters.
pub fn var_res_refs(m: &Model, dts: &Dts, var: ResourceId) -> BTreeSet<QName> {
    let mut out = var_refs(dts.resource_node(var));
    for f in filters_of(m, dts, var) {
        out.extend(var_refs(dts.resource_node(f)));
    }
    out
}

pub fn var_has_no_deps(m: &Model, dts: &Dts, var: ResourceId) -> bool {
    let params: HashSet<&QName> = m.params.iter().map(|x| &x.name).collect();
    var_res_refs(m, dts, var).iter().all(|r| params.contains(r))
}

/// Evaluation order of a variable set's variables (indexes into `vs.vars`), Arelle's
/// algorithm: repeatedly take, in arc order, every variable whose dependencies are ordered.
pub fn order_vars(m: &Model, dts: &Dts, vs: &VarSet) -> Option<Vec<usize>> {
    let params: HashSet<QName> = m.params.iter().map(|x| x.name.clone()).collect();
    let deps: Vec<BTreeSet<QName>> = vs
        .vars
        .iter()
        .map(|v| var_res_refs(m, dts, v.target))
        .collect();
    let mut ordered: Vec<usize> = Vec::new();
    let mut names: HashSet<QName> = HashSet::new();
    let mut progress = true;
    while progress {
        progress = false;
        for (i, v) in vs.vars.iter().enumerate() {
            if names.contains(&v.name) {
                continue;
            }
            if deps[i]
                .iter()
                .all(|d| params.contains(d) || names.contains(d))
            {
                ordered.push(i);
                names.insert(v.name.clone());
                progress = true;
            }
        }
    }
    if ordered.len()
        < vs.vars
            .iter()
            .map(|v| &v.name)
            .collect::<HashSet<_>>()
            .len()
    {
        return None;
    }
    Some(ordered)
}

/// `$name` references in one expression text, resolved against `ctx`.
pub fn var_refs_text(ctx: Node<'_>, text: &str, out: &mut BTreeSet<QName>) {
    scan(text, ctx, out)
}
