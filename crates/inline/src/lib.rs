//! crossfoot-inline: Inline XBRL 1.0/1.1 document sets → XBRL instances, the Inline XBRL
//! validation rules and the transformation registry (ixt v1–v5, ixt-sec).
//!
//! Contract (frozen): `load_document_set`, `InlineSet`, `validate`, `transform::apply`,
//! `is_inline`.

pub mod transform;

use std::collections::HashMap;
use std::sync::Arc;

use crossfoot_core::xml::{resolve_uri, Node};
use crossfoot_core::{ns, Atom, Decimal, Diagnostic, Document, Dts, Fact, FactId, FactKind, Frag, InlineInfo, Instance, InstanceSource, QName};
use crossfoot_instance::{parse_context, parse_unit};

pub struct InlineSet {
    /// One instance per ix target (the default target first, `None`).
    pub instances: Vec<Instance>,
    pub diags: Vec<Diagnostic>,
}

/// Is this document an Inline XBRL document (an XHTML root with an ix namespace in use)?
pub fn is_inline(doc: &Document) -> bool {
    let Some(r) = doc.document_element() else { return false };
    if r.local() != "html" {
        return false;
    }
    r.descendant_elements().any(|n| n.ns() == ns::IX11 || n.ns() == ns::IX10)
}

fn is_ix(n: Node<'_>) -> bool {
    n.is_element() && (n.ns() == ns::IX11 || n.ns() == ns::IX10)
}

/// Displayed text of an ix element: descendant text, skipping `ix:exclude` subtrees.
fn display_text(n: Node<'_>, out: &mut String) {
    for c in n.children() {
        if c.is_text() {
            out.push_str(c.text().unwrap_or(""));
        } else if c.is_element() {
            if is_ix(c) && c.local() == "exclude" {
                continue;
            }
            display_text(c, out);
        }
    }
}

/// Serialized content for escaped nonNumeric facts (ix elements unwrapped, excludes dropped).
fn escaped_content(n: Node<'_>, out: &mut String) {
    for c in n.children() {
        if c.is_text() {
            crossfoot_core::xml::escape_text(c.text().unwrap_or(""), out);
        } else if c.is_element() {
            if is_ix(c) {
                if c.local() != "exclude" {
                    escaped_content(c, out);
                }
                continue;
            }
            let name = c.name().local.to_string();
            out.push('<');
            out.push_str(&name);
            for a in c.attributes() {
                out.push(' ');
                out.push_str(&a.name.local);
                out.push_str("=\"");
                crossfoot_core::xml::escape_attr(&a.value, out);
                out.push('"');
            }
            if c.first_child().is_none() {
                out.push_str("/>");
            } else {
                out.push('>');
                escaped_content(c, out);
                out.push_str("</");
                out.push_str(&name);
                out.push('>');
            }
        }
    }
}

struct Ctx<'a> {
    docs: &'a [Arc<Document>],
    continuations: HashMap<String, (usize, crossfoot_core::NodeId)>,
}

impl Ctx<'_> {
    fn node(&self, d: usize, id: crossfoot_core::NodeId) -> Node<'_> {
        self.docs[d].node(id)
    }
}

/// Load an inline document set. Documents are the XHTML files of one report.
pub fn load_document_set(docs: Vec<Arc<Document>>) -> InlineSet {
    let mut diags = Vec::new();
    let uris: Vec<Atom> = docs.iter().map(|d| d.uri.clone()).collect();
    let mut by_target: indexmap::IndexMap<Option<Atom>, Instance> = indexmap::IndexMap::new();
    let mk = |t: &Option<Atom>| {
        let mut inst = Instance::new(&uris[0], InstanceSource::Inline { documents: uris.clone(), target: t.clone() });
        inst.docs = docs.clone();
        inst
    };
    by_target.insert(None, mk(&None));
    let mut ctx = Ctx { docs: &docs, continuations: HashMap::new() };
    // pass 1: header resources, references, continuations
    for (di, doc) in docs.iter().enumerate() {
        for n in doc.elements() {
            if !is_ix(n) {
                continue;
            }
            match n.local() {
                "references" => {
                    let target = n.att("target").map(Atom::from);
                    let inst = by_target.entry(target.clone()).or_insert_with(|| mk(&target));
                    for r in n.elements() {
                        if let Some(h) = r.attr(ns::XLINK, "href") {
                            let u = Atom::from(resolve_uri(&r.base_uri(), h).as_str());
                            match (r.ns(), r.local()) {
                                (ns::LINK, "schemaRef") => inst.schema_refs.push(u),
                                (ns::LINK, "linkbaseRef") => inst.linkbase_refs.push(u),
                                _ => {}
                            }
                        }
                    }
                }
                "resources" => {
                    for r in n.elements() {
                        match (r.ns(), r.local()) {
                            (ns::XBRLI, "context") => match parse_context(r, di as u32) {
                                Ok(c) => {
                                    for inst in by_target.values_mut() {
                                        inst.contexts.entry(c.id.clone()).or_insert_with(|| c.clone());
                                    }
                                    // remember for targets created later
                                    by_target.get_mut(&None).unwrap().contexts.entry(c.id.clone()).or_insert(c);
                                }
                                Err(d) => diags.push(d),
                            },
                            (ns::XBRLI, "unit") => match parse_unit(r, di as u32) {
                                Ok(u) => {
                                    for inst in by_target.values_mut() {
                                        inst.units.entry(u.id.clone()).or_insert_with(|| u.clone());
                                    }
                                }
                                Err(d) => diags.push(d),
                            },
                            _ => {}
                        }
                    }
                }
                "continuation" => {
                    if let Some(id) = n.att("id") {
                        ctx.continuations.insert(id.trim().to_string(), (di, n.id));
                    }
                }
                _ => {}
            }
        }
    }
    // share contexts/units across all targets
    let (ctxs, units) = {
        let d = &by_target[&None];
        (d.contexts.clone(), d.units.clone())
    };
    for inst in by_target.values_mut() {
        for (k, v) in &ctxs {
            inst.contexts.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &units {
            inst.units.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    // pass 2: facts
    let mut tuple_ids: HashMap<(Option<Atom>, String), FactId> = HashMap::new();
    let mut pending_children: Vec<(Option<Atom>, String, FactId, Decimal)> = Vec::new();
    for (di, doc) in docs.iter().enumerate() {
        for n in doc.elements() {
            if !is_ix(n) {
                continue;
            }
            let local = n.local();
            if !matches!(local, "nonFraction" | "nonNumeric" | "fraction" | "tuple") {
                continue;
            }
            let Some(name) = n.att("name").and_then(|v| n.resolve_qname(v, true)) else {
                diags.push(Diagnostic::error("ix11.4.1.1:nameMissing", "ix fact without a resolvable name").at(n));
                continue;
            };
            let target = n.att("target").map(|t| Atom::from(t.trim()));
            let fact = match build_fact(&ctx, di, n, name, &mut diags) {
                Some(f) => f,
                None => continue,
            };
            let inst = by_target.entry(target.clone()).or_insert_with(|| {
                let mut i = mk(&target);
                i.contexts = ctxs.clone();
                i.units = units.clone();
                i
            });
            let id = FactId(inst.facts.len() as u32);
            inst.facts.push(fact);
            if local == "tuple" {
                if let Some(tid) = n.att("tupleID") {
                    tuple_ids.insert((target.clone(), tid.trim().to_string()), id);
                }
            }
            // tuple membership: explicit tupleRef or nesting inside an ix:tuple
            let tuple_ref = n.att("tupleRef").map(|s| s.trim().to_string()).or_else(|| {
                n.ancestors().find(|a| is_ix(*a) && a.local() == "tuple").and_then(|a| a.att("tupleID").map(|s| s.trim().to_string()).or_else(|| Some(format!("#node{}:{}", di, a.id.0))))
            });
            if local == "tuple" && n.att("tupleID").is_none() {
                tuple_ids.insert((target.clone(), format!("#node{}:{}", di, n.id.0)), id);
            }
            match tuple_ref {
                Some(r) => {
                    let order = n.att("order").and_then(|o| Decimal::parse(o.trim())).unwrap_or_else(|| Decimal::from_i64(id.0 as i64));
                    pending_children.push((target.clone(), r, id, order));
                }
                None => inst.top_level.push(id),
            }
        }
    }
    // attach tuple children in `order`
    pending_children.sort_by(|a, b| a.3.cmp(&b.3));
    for (target, r, child, _) in pending_children {
        let inst = by_target.get_mut(&target).unwrap();
        match tuple_ids.get(&(target.clone(), r.clone())) {
            Some(&parent) => {
                inst.facts[child.0 as usize].parent = Some(parent);
                inst.facts[parent.0 as usize].children.push(child);
            }
            None => {
                diags.push(Diagnostic::error("ix11.10.1.2:tupleRefMissing", format!("tupleRef {} has no matching ix:tuple", r)));
                inst.top_level.push(child);
            }
        }
    }
    let mut instances: Vec<Instance> = by_target.into_values().collect();
    for inst in &mut instances {
        inst.facts.iter_mut().for_each(|f| {
            if f.kind == FactKind::Tuple {
                f.context = None;
            }
        });
    }
    InlineSet { instances, diags }
}

fn build_fact(ctx: &Ctx<'_>, di: usize, n: Node<'_>, concept: QName, diags: &mut Vec<Diagnostic>) -> Option<Fact> {
    let local = n.local();
    let nil = matches!(n.attr(ns::XSI, "nil").map(|v| v.trim()), Some("true") | Some("1"));
    let format = n.att("format").and_then(|f| n.resolve_qname(f, true));
    let scale = n.att("scale").and_then(|s| s.trim().parse::<i32>().ok());
    let sign_negative = n.att("sign").map(|s| s.trim() == "-").unwrap_or(false);
    let mut display = String::new();
    let kind = if local == "tuple" { FactKind::Tuple } else { FactKind::Item };
    let mut value: Option<String> = None;
    let mut fraction = None;
    let mut continued = false;
    if kind == FactKind::Item && !nil {
        match local {
            "nonFraction" => {
                display_text(n, &mut display);
                let raw = display.clone();
                let v = match &format {
                    Some(f) => match transform::apply(f, &raw) {
                        Ok(v) => v,
                        Err(e) => {
                            diags.push(Diagnostic::error("ix11.10.1.2:invalidTransformation", format!("{}: '{}' {}", f, raw.trim(), e)).at(n));
                            raw.trim().to_string()
                        }
                    },
                    None => raw.trim().to_string(),
                };
                let v = match Decimal::parse(&v) {
                    Some(mut d) => {
                        if let Some(s) = scale {
                            d = d.scale_pow10(s as i64);
                        }
                        if sign_negative {
                            d = d.neg();
                        }
                        d.canonical()
                    }
                    None => {
                        diags.push(Diagnostic::error("ix11.4.1.3:nonFractionValue", format!("nonFraction value '{}' is not a number", v.trim())).at(n));
                        v
                    }
                };
                value = Some(v);
            }
            "nonNumeric" => {
                let escape = matches!(n.att("escape").map(|v| v.trim()), Some("true") | Some("1"));
                let mut text = String::new();
                if escape {
                    escaped_content(n, &mut text);
                } else {
                    display_text(n, &mut text);
                }
                // continuation chain
                let mut next = n.att("continuedAt").map(|s| s.trim().to_string());
                let mut guard = 0;
                while let Some(id) = next {
                    guard += 1;
                    if guard > 10_000 {
                        break;
                    }
                    continued = true;
                    match ctx.continuations.get(&id) {
                        Some(&(d, nid)) => {
                            let c = ctx.node(d, nid);
                            if escape {
                                escaped_content(c, &mut text);
                            } else {
                                display_text(c, &mut text);
                            }
                            next = c.att("continuedAt").map(|s| s.trim().to_string());
                        }
                        None => {
                            diags.push(Diagnostic::error("ix11.4.1.1:continuationMissing", format!("continuedAt {} has no ix:continuation", id)).at(n));
                            break;
                        }
                    }
                }
                display = text.clone();
                let v = match &format {
                    Some(f) => match transform::apply(f, &text) {
                        Ok(v) => v,
                        Err(e) => {
                            diags.push(Diagnostic::error("ix11.10.1.2:invalidTransformation", format!("{}: '{}' {}", f, text.trim(), e)).at(n));
                            text
                        }
                    },
                    None => text,
                };
                value = Some(v);
            }
            "fraction" => {
                let num = n.elements().find(|c| is_ix(*c) && c.local() == "numerator").map(|c| c.string_value().trim().to_string()).unwrap_or_default();
                let den = n.elements().find(|c| is_ix(*c) && c.local() == "denominator").map(|c| c.string_value().trim().to_string()).unwrap_or_default();
                value = Some(format!("{}/{}", num, den));
                fraction = Some((num, den));
            }
            _ => {}
        }
    }
    let decimals = match n.att("decimals").map(|s| s.trim()) {
        Some("INF") => Some(crossfoot_core::Decimals::Inf),
        Some(v) => v.parse().ok().map(crossfoot_core::Decimals::N),
        None => None,
    };
    let precision = match n.att("precision").map(|s| s.trim()) {
        Some("INF") => Some(crossfoot_core::Decimals::Inf),
        Some(v) => v.parse().ok().map(crossfoot_core::Decimals::N),
        None => None,
    };
    Some(Fact {
        id: n.attr_atom("", "id").cloned(),
        concept,
        kind,
        context: n.att("contextRef").map(|s| Atom::from(s.trim())),
        unit: n.att("unitRef").map(|s| Atom::from(s.trim())),
        value,
        is_nil: nil,
        decimals,
        precision,
        lang: if local == "nonNumeric" { n.lang().map(Atom::from) } else { None },
        parent: None,
        children: Vec::new(),
        node: Some(Frag { doc: di as u32, node: n.id }),
        inline: Some(InlineInfo {
            format,
            scale,
            sign_negative,
            display,
            target: n.att("target").map(Atom::from),
            element: Some(Frag { doc: di as u32, node: n.id }),
            continued,
        }),
        fraction,
    })
}

/// Inline XBRL validation rules that need the DTS (e.g. nonFraction on numeric concepts).
pub fn validate(dts: &Dts, set: &InlineSet) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for inst in &set.instances {
        for f in &inst.facts {
            let Some(c) = dts.concept(&f.concept) else { continue };
            if let Some(info) = &f.inline {
                if let Some(el) = info.element {
                    let n = inst.node(el);
                    if n.local() == "nonFraction" && !c.is_numeric {
                        out.push(Diagnostic::error("ix11.10.1.2:nonFractionNonNumeric", format!("ix:nonFraction used for non-numeric concept {}", f.concept)).at(n));
                    }
                }
            }
        }
    }
    out
}
