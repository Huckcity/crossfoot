//! Glue between the Crossfoot DOM and the vendored XPath engine: tree conversion, QName
//! conversion and static contexts built from the in-scope namespaces of formula resources.

use std::collections::HashMap;
use std::rc::Rc;

use crossfoot_core::xml::{self as cx, NodeKind};
use crossfoot_core::QName;
use crossfoot_xpath::xml::tree::{self as xt, TreeBuilder};
use crossfoot_xpath::xpath::parser::StaticContext;
use crossfoot_xpath::xpath::XPath;
use crossfoot_xpath::XError;

pub type XQ = xt::QName;

pub fn xq(q: &QName) -> XQ {
    XQ::new(
        if q.prefix.is_empty() {
            None
        } else {
            Some(&q.prefix)
        },
        if q.ns.is_empty() { None } else { Some(&q.ns) },
        &q.local,
    )
}

pub fn cq(q: &XQ) -> QName {
    QName::with_prefix(q.ns_str(), &q.local, q.prefix_str())
}

pub const NONE: u32 = u32::MAX;

/// Returns the tree and a map from Crossfoot
/// node ids (elements and attributes are keyed by element id) to tree indexes.
/// Copy a Crossfoot document into an XPath tree (see `build_tree`); `default_text` supplies schema default content for empty elements (the
/// PSVI augments the data model with defaults).
pub fn build_tree_with(
    doc: &cx::Document,
    default_text: &dyn Fn(cx::Node<'_>) -> Option<String>,
) -> (Rc<xt::Document>, Vec<u32>) {
    let mut b = TreeBuilder::new();
    let mut map = vec![NONE; doc.len()];
    b.start_document();
    map[0] = 0;
    for c in doc.root().children() {
        copy_node(&mut b, c, &mut map, default_text);
    }
    b.end_document();
    let d = b.finish();
    *d.uri.borrow_mut() = Some(Rc::from(&*doc.uri));
    *d.base_uri.borrow_mut() = Some(Rc::from(&*doc.uri));
    (d, map)
}

pub fn copy_node(
    b: &mut TreeBuilder,
    n: cx::Node<'_>,
    map: &mut Vec<u32>,
    default_text: &dyn Fn(cx::Node<'_>) -> Option<String>,
) {
    match n.kind() {
        NodeKind::Element => {
            let decls: Vec<(Rc<str>, Rc<str>)> = n
                .ns_decls()
                .iter()
                .map(|(p, u)| (Rc::from(&**p), Rc::from(&**u)))
                .collect();
            let idx = b.start_element(xq(n.name()), decls);
            map[n.id.0 as usize] = idx;
            for a in n.attributes() {
                let _ = b.attribute(xq(&a.name), Rc::from(&*a.value));
            }
            let mut any = false;
            for c in n.children() {
                any = true;
                copy_node(b, c, map, default_text);
            }
            if !any {
                if let Some(t) = default_text(n) {
                    b.text(&t);
                }
            }
            b.end_element();
        }
        NodeKind::Text => {
            if let Some(t) = n.text() {
                b.text(t);
            }
        }
        NodeKind::Comment => {
            if let Some(t) = n.text() {
                b.comment(t);
            }
        }
        NodeKind::ProcessingInstruction => {
            b.pi(n.local(), n.text().unwrap_or(""));
        }
        NodeKind::Document => {}
    }
}

pub const XFI: &str = "http://www.xbrl.org/2008/function/instance";
pub const XFF: &str = "http://www.xbrl.org/2010/function/formula";

/// Static context for an expression on a formula resource element.
pub fn static_ctx(
    node: cx::Node<'_>,
    globals: &Rc<HashMap<XQ, usize>>,
    fns: &Rc<HashMap<(XQ, usize), usize>>,
) -> StaticContext {
    let mut sc = StaticContext::default();
    for (p, u) in node.in_scope_namespaces() {
        if p.is_empty() {
            continue;
        }
        sc.namespaces.insert(p.to_string(), u.to_string());
    }
    sc.namespaces
        .entry("xfi".into())
        .or_insert_with(|| XFI.into());
    sc.namespaces
        .entry("xff".into())
        .or_insert_with(|| XFF.into());
    sc.namespaces
        .entry("xbrli".into())
        .or_insert_with(|| crossfoot_core::ns::XBRLI.into());
    sc.globals = globals.clone();
    sc.user_fns = fns.clone();
    sc.base_uri = Some(node.base_uri());
    sc
}

pub fn compile(src: &str, sc: &StaticContext) -> Result<Rc<XPath>, XError> {
    XPath::compile(src, sc).map(Rc::new)
}

/// Lexical QName in element content or an attribute, resolved against a node.
pub fn resolve_qname(node: cx::Node<'_>, lexical: &str) -> Option<QName> {
    let s = lexical.trim();
    let (p, l) = match s.split_once(':') {
        Some((p, l)) => (p, l),
        None => ("", s),
    };
    let ns = if p.is_empty() {
        node.lookup_namespace("").unwrap_or("")
    } else {
        node.lookup_namespace(p)?
    };
    Some(QName::with_prefix(ns, l, p))
}

/// Like `resolve_qname` but an unprefixed name is in no namespace (variable names, sources).
pub fn resolve_qname_nodefault(node: cx::Node<'_>, lexical: &str) -> Option<QName> {
    let s = lexical.trim();
    match s.split_once(':') {
        Some((p, l)) => Some(QName::with_prefix(node.lookup_namespace(p)?, l, p)),
        None => Some(QName::new("", s)),
    }
}

pub fn err_code(e: &XError) -> String {
    let p = e.code.prefix_str();
    let ns = e.code.ns_str();
    let prefix = if ns == crossfoot_xpath::error::ERR_NS || p == "err" {
        "err"
    } else if !p.is_empty() {
        p
    } else {
        "err"
    };
    format!("{}:{}", prefix, e.code.local)
}
