//! The XPath view of an Inline XBRL instance: formulas see the target XBRL document (an
//! `xbrli:xbrl` root with the contexts, units and facts, fact values after transformation),
//! not the XHTML with its `ix:` elements.

use std::collections::HashMap;
use std::rc::Rc;

use crossfoot_core::{ns, Decimals, FactId, FactKind, Instance};
use crossfoot_xpath::xml::tree::{self as xt, TreeBuilder};

use crate::xp::{self, NONE};

/// Build the target document of the first XHTML document of an inline instance. Returns the
/// tree, the map from XHTML node ids (contexts, units and their content) to tree indexes, and
/// each fact's element index.
pub fn build(
    inst: &Instance,
    default_text: &dyn Fn(crossfoot_core::Node<'_>) -> Option<String>,
) -> (Rc<xt::Document>, Vec<u32>, HashMap<usize, u32>) {
    let doc = &inst.docs[0];
    let mut map = vec![NONE; doc.len()];
    let mut fact_x: HashMap<usize, u32> = HashMap::new();
    let mut b = TreeBuilder::new();
    b.start_document();
    map[0] = 0;
    // namespaces: everything declared on the XHTML root, then the XBRL ones and fact prefixes
    let mut decls: Vec<(Rc<str>, Rc<str>)> = Vec::new();
    let push = |p: &str, u: &str, decls: &mut Vec<(Rc<str>, Rc<str>)>| {
        if !decls.iter().any(|(q, _)| &**q == p) {
            decls.push((Rc::from(p), Rc::from(u)));
        }
    };
    if let Some(root) = doc.document_element() {
        for (p, u) in root.in_scope_namespaces() {
            if !p.is_empty() {
                push(&p, &u, &mut decls);
            }
        }
    }
    for (p, u) in [
        ("xbrli", ns::XBRLI),
        ("link", ns::LINK),
        ("xlink", ns::XLINK),
        ("xbrldi", ns::XBRLDI),
        ("xsi", ns::XSI),
    ] {
        push(p, u, &mut decls);
    }
    for f in &inst.facts {
        if !f.concept.prefix.is_empty() {
            push(&f.concept.prefix, &f.concept.ns, &mut decls);
        }
    }
    b.start_element(
        xt::QName::new(Some("xbrli"), Some(ns::XBRLI), "xbrl"),
        decls.clone(),
    );
    let prefix_of = |uri: &str| -> Option<Rc<str>> {
        decls
            .iter()
            .find(|(_, u)| &**u == uri)
            .map(|(p, _)| p.clone())
    };
    for c in inst.contexts.values() {
        if let Some(fr) = c.node.filter(|f| f.doc == 0) {
            xp::copy_node(&mut b, inst.node(fr), &mut map, default_text);
        }
    }
    for u in inst.units.values() {
        if let Some(fr) = u.node.filter(|f| f.doc == 0) {
            xp::copy_node(&mut b, inst.node(fr), &mut map, default_text);
        }
    }
    let top: Vec<FactId> = if inst.top_level.is_empty() {
        (0..inst.facts.len())
            .filter(|&i| inst.facts[i].parent.is_none())
            .map(|i| FactId(i as u32))
            .collect()
    } else {
        inst.top_level.clone()
    };
    for fid in top {
        write_fact(&mut b, inst, fid.0 as usize, &prefix_of, &mut fact_x);
    }
    b.end_element();
    b.end_document();
    let d = b.finish();
    *d.uri.borrow_mut() = Some(Rc::from(&*doc.uri));
    *d.base_uri.borrow_mut() = Some(Rc::from(&*doc.uri));
    (d, map, fact_x)
}

fn write_fact(
    b: &mut TreeBuilder,
    inst: &Instance,
    i: usize,
    prefix_of: &dyn Fn(&str) -> Option<Rc<str>>,
    fact_x: &mut HashMap<usize, u32>,
) {
    let f = &inst.facts[i];
    let prefix = if f.concept.prefix.is_empty() {
        prefix_of(&f.concept.ns)
    } else {
        Some(Rc::from(&*f.concept.prefix))
    };
    let name = xt::QName::new(
        prefix.as_deref(),
        if f.concept.ns.is_empty() {
            None
        } else {
            Some(&f.concept.ns)
        },
        &f.concept.local,
    );
    let x = b.start_element(name, vec![]);
    fact_x.insert(i, x);
    let att = |b: &mut TreeBuilder, local: &str, v: &str| {
        let _ = b.attribute(xt::QName::local(local), Rc::from(v));
    };
    if let Some(id) = &f.id {
        att(b, "id", id);
    }
    if f.kind == FactKind::Tuple {
        for c in &f.children {
            write_fact(b, inst, c.0 as usize, prefix_of, fact_x);
        }
        b.end_element();
        return;
    }
    if let Some(c) = &f.context {
        att(b, "contextRef", c);
    }
    if let Some(u) = &f.unit {
        att(b, "unitRef", u);
    }
    let acc = |d: &Decimals| match d {
        Decimals::Inf => "INF".to_string(),
        Decimals::N(n) => n.to_string(),
    };
    if let Some(d) = &f.decimals {
        att(b, "decimals", &acc(d));
    }
    if let Some(p) = &f.precision {
        att(b, "precision", &acc(p));
    }
    if let Some(l) = &f.lang {
        let _ = b.attribute(
            xt::QName::new(
                Some("xml"),
                Some("http://www.w3.org/XML/1998/namespace"),
                "lang",
            ),
            Rc::from(&**l),
        );
    }
    if f.is_nil {
        let _ = b.attribute(
            xt::QName::new(Some("xsi"), Some(ns::XSI), "nil"),
            Rc::from("true"),
        );
    } else if let Some((num, den)) = &f.fraction {
        for (local, v) in [("numerator", num), ("denominator", den)] {
            b.start_element(
                xt::QName::new(Some("xbrli"), Some(ns::XBRLI), local),
                vec![],
            );
            b.text(v);
            b.end_element();
        }
    } else if let Some(v) = &f.value {
        b.text(v);
    }
    b.end_element();
}
