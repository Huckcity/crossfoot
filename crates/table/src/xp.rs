//! XPath evaluation for table linkbase expressions (parameters, relationship node
//! expressions, aspect rule values, filter tests), on the vendored XPath 2.0 engine.
//!
//! A small local layer: the formula crate keeps its XBRL function registry private, so the
//! few `xfi:` functions table filters use are implemented here (see Proposals).

use std::collections::HashMap;
use std::rc::Rc;

use crossfoot_core::xml::{self as cx, NodeKind};
use crossfoot_core::{Instance, QName};
use crossfoot_xpath::xdm::atomic::{cast_from_string, Atomic, AT};
use crossfoot_xpath::xdm::item::{Item, Seq};
use crossfoot_xpath::xml::tree::{self as xt, TreeBuilder};
use crossfoot_xpath::xpath::eval::{Ctx, DynEnv, Extension, GlobalSlot};
use crossfoot_xpath::xpath::parser::StaticContext;
use crossfoot_xpath::xpath::XPath;
use crossfoot_xpath::{XError, XResult};

pub type XQ = xt::QName;

pub const XFI: &str = "http://www.xbrl.org/2008/function/instance";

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
    QName::with_prefix(q.ns_str(), &q.local, q.prefix.as_deref().unwrap_or(""))
}

const NONE: u32 = u32::MAX;

/// Copy a Crossfoot document into an XPath tree; returns the tree and a node-id map.
pub fn build_tree(doc: &cx::Document) -> (Rc<xt::Document>, Vec<u32>) {
    let mut b = TreeBuilder::new();
    let mut map = vec![NONE; doc.len()];
    b.start_document();
    map[0] = 0;
    for c in doc.root().children() {
        copy(&mut b, c, &mut map);
    }
    b.end_document();
    let d = b.finish();
    *d.uri.borrow_mut() = Some(Rc::from(&*doc.uri));
    *d.base_uri.borrow_mut() = Some(Rc::from(&*doc.uri));
    (d, map)
}

fn copy(b: &mut TreeBuilder, n: cx::Node<'_>, map: &mut Vec<u32>) {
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
            for c in n.children() {
                copy(b, c, map);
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
        NodeKind::ProcessingInstruction => b.pi(n.local(), n.text().unwrap_or("")),
        NodeKind::Document => {}
    }
}

/// The instance document as an XPath tree (first document of the instance).
pub struct InstTree {
    pub doc: Rc<xt::Document>,
    pub map: Vec<u32>,
}

impl InstTree {
    pub fn new(inst: &Instance) -> Option<InstTree> {
        let d = inst.docs.first()?;
        let (doc, map) = build_tree(d);
        {
            // QName-valued XBRL elements atomize as xs:QName
            let mut types = doc.types.borrow_mut();
            for e in d.elements() {
                let qn = (e.ns() == crossfoot_core::ns::XBRLI && e.local() == "measure")
                    || (e.ns() == crossfoot_core::ns::XBRLDI && e.local() == "explicitMember");
                if qn {
                    if let Some(&i) = map.get(e.id.0 as usize) {
                        types.insert(i, AT::QName);
                    }
                }
            }
        }
        Some(InstTree { doc, map })
    }
    pub fn item(&self, node: crossfoot_core::NodeId) -> Option<Item> {
        let i = *self.map.get(node.0 as usize)?;
        if i == NONE {
            return None;
        }
        Some(Item::Node(self.doc.node(i)))
    }
    pub fn root_item(&self) -> Item {
        Item::Node(self.doc.root())
    }
}

struct Xfi {
    link_roles: Rc<HashMap<String, Vec<String>>>,
}

const F_PERIOD_START: usize = 0;
const F_PERIOD_END: usize = 1;
const F_IDENTIFIER_VALUE: usize = 2;
const F_IDENTIFIER_SCHEME: usize = 3;
const F_PERIOD_INSTANT: usize = 4;
const F_LINK_ROLES: usize = 5;

fn node_children(n: &xt::NodeRef) -> Vec<xt::NodeRef> {
    n.children()
        .filter(|c| c.kind() == xt::NodeKind::Element)
        .collect()
}

fn period_node(n: &xt::NodeRef) -> Option<xt::NodeRef> {
    if n.name().map(|q| &*q.local == "period").unwrap_or(false) {
        return Some(n.clone());
    }
    node_children(n)
        .into_iter()
        .find(|c| c.name().map(|q| &*q.local == "period").unwrap_or(false))
}

fn date_item(text: &str, end: bool) -> XResult<Seq> {
    let t = text.trim();
    let dt = if t.contains('T') {
        cast_from_string(t, AT::DateTime, None)?
    } else {
        let d = crossfoot_core::datetime::XDateTime::parse(t, end)
            .ok_or_else(|| XError::new("XPTY0004", "bad period date"))?;
        let c = d.canonical();
        cast_from_string(&c, AT::DateTime, None)?
    };
    Ok(vec![Item::Atomic(dt)])
}

impl Extension for Xfi {
    fn call(&self, _ctx: &mut Ctx, idx: usize, args: Vec<Seq>) -> XResult<Seq> {
        if idx == F_LINK_ROLES {
            let ar = args
                .first()
                .and_then(single_atomic)
                .map(|a| a.to_string_owned())
                .unwrap_or_default();
            let v = self.link_roles.get(&ar).cloned().unwrap_or_default();
            return Ok(v
                .into_iter()
                .map(|r| Item::Atomic(Atomic::AnyURI(Rc::from(r.as_str()))))
                .collect());
        }
        let n = match args.first().and_then(|a| a.first()) {
            Some(Item::Node(n)) => n.clone(),
            _ => return Err(XError::new("XPTY0004", "xfi function needs a node")),
        };
        match idx {
            F_PERIOD_START | F_PERIOD_END | F_PERIOD_INSTANT => {
                let p = period_node(&n).ok_or_else(|| XError::new("XPTY0004", "no period"))?;
                let kids = node_children(&p);
                let find = |l: &str| {
                    kids.iter()
                        .find(|c| c.name().map(|q| &*q.local == l).unwrap_or(false))
                        .cloned()
                };
                if idx == F_PERIOD_START {
                    if let Some(s) = find("startDate") {
                        return date_item(&s.string_value(), false);
                    }
                    if let Some(s) = find("instant") {
                        return date_item(&s.string_value(), true);
                    }
                } else if let Some(s) = find("endDate").or_else(|| find("instant")) {
                    return date_item(&s.string_value(), true);
                }
                Err(XError::new("xfie:PeriodIsForever", "forever period"))
            }
            F_IDENTIFIER_VALUE | F_IDENTIFIER_SCHEME => {
                let id = if n.name().map(|q| &*q.local == "identifier").unwrap_or(false) {
                    Some(n.clone())
                } else {
                    n.descendants()
                        .find(|c| c.name().map(|q| &*q.local == "identifier").unwrap_or(false))
                };
                let id = id.ok_or_else(|| XError::new("XPTY0004", "no identifier"))?;
                if idx == F_IDENTIFIER_VALUE {
                    Ok(vec![Item::Atomic(Atomic::Untyped(Rc::from(
                        id.string_value().trim(),
                    )))])
                } else {
                    let s = id
                        .attribute("", "scheme")
                        .map(|a| a.string_value())
                        .unwrap_or_default();
                    Ok(vec![Item::Atomic(Atomic::AnyURI(Rc::from(s.trim())))])
                }
            }
            _ => Err(XError::new("XPST0017", "unknown function")),
        }
    }
}

/// Evaluation environment: table parameters and the instance tree.
pub struct Env {
    pub dyn_env: Rc<DynEnv>,
    pub inst: Option<InstTree>,
    /// Parameter values by Clark name.
    pub params: HashMap<String, Rc<Seq>>,
    /// arcrole → link roles with relationships of that arcrole (`xfi:linkbase-link-roles`).
    pub link_roles: Rc<HashMap<String, Vec<String>>>,
}

impl Env {
    pub fn new(dts: &crossfoot_core::Dts, inst: Option<&Instance>) -> Env {
        let mut lr: HashMap<String, Vec<String>> = HashMap::new();
        for k in dts.networks.keys() {
            let v = lr.entry(k.arcrole.to_string()).or_default();
            if !v.contains(&k.link_role.to_string()) {
                v.push(k.link_role.to_string());
            }
        }
        // link roles stay in document order
        Env {
            dyn_env: Rc::new(DynEnv::new()),
            inst: inst.and_then(InstTree::new),
            params: HashMap::new(),
            link_roles: Rc::new(lr),
        }
    }

    /// Evaluate `expr` with namespaces from `node`, extra variables and a context item.
    pub fn eval(
        &self,
        node: cx::Node<'_>,
        expr: &str,
        vars: &[(QName, Rc<Seq>)],
        context: Option<Item>,
    ) -> XResult<Seq> {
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
            .entry("xbrli".into())
            .or_insert_with(|| crossfoot_core::ns::XBRLI.into());
        sc.base_uri = Some(node.base_uri());
        let mut globals: HashMap<XQ, usize> = HashMap::new();
        let mut slots: Vec<GlobalSlot> = Vec::new();
        for (k, v) in &self.params {
            let q = QName::from_clark(k);
            globals.insert(xq(&q), slots.len());
            slots.push(GlobalSlot::Done(v.clone()));
        }
        for (q, v) in vars {
            let k = xq(q);
            if let Some(&i) = globals.get(&k) {
                slots[i] = GlobalSlot::Done(v.clone());
            } else {
                globals.insert(k, slots.len());
                slots.push(GlobalSlot::Done(v.clone()));
            }
        }
        sc.globals = Rc::new(globals);
        let mut fns: HashMap<(XQ, usize), usize> = HashMap::new();
        let f = |l: &str| XQ::new(Some("xfi"), Some(XFI), l);
        fns.insert((f("period-start"), 1), F_PERIOD_START);
        fns.insert((f("period-end"), 1), F_PERIOD_END);
        fns.insert((f("period-instant"), 1), F_PERIOD_INSTANT);
        fns.insert((f("identifier-value"), 1), F_IDENTIFIER_VALUE);
        fns.insert((f("identifier-scheme"), 1), F_IDENTIFIER_SCHEME);
        fns.insert((f("linkbase-link-roles"), 1), F_LINK_ROLES);
        sc.user_fns = Rc::new(fns);
        let xp = XPath::compile(expr.trim(), &sc)?;
        let mut ctx = Ctx::new(self.dyn_env.clone());
        ctx.ext = Some(Rc::new(Xfi {
            link_roles: self.link_roles.clone(),
        }));
        ctx.globals = slots;
        xp.evaluate(&mut ctx, context)
    }
}

/// Error code of an XPath error as `prefix:local`.
pub fn err_code(e: &XError) -> String {
    let p = e.code.prefix.as_deref().unwrap_or("");
    let ns = e.code.ns_str();
    let prefix = if ns == crossfoot_xpath::error::ERR_NS || p == "err" || p.is_empty() {
        "err"
    } else {
        p
    };
    format!("{}:{}", prefix, e.code.local)
}

/// Atomize to a single atomic value.
pub fn single_atomic(s: &Seq) -> Option<Atomic> {
    if s.len() != 1 {
        return None;
    }
    match &s[0] {
        Item::Atomic(a) => Some(a.clone()),
        Item::Node(n) => Some(Atomic::Untyped(Rc::from(n.string_value()))),
        _ => None,
    }
}

pub fn atomics(s: &Seq) -> Vec<Atomic> {
    s.iter()
        .filter_map(|i| match i {
            Item::Atomic(a) => Some(a.clone()),
            Item::Node(n) => Some(Atomic::Untyped(Rc::from(n.string_value()))),
            _ => None,
        })
        .collect()
}

/// Effective boolean value (simplified).
pub fn ebv(s: &Seq) -> bool {
    match s.first() {
        None => false,
        Some(Item::Node(_)) => true,
        Some(Item::Atomic(a)) if s.len() == 1 => match a {
            Atomic::Boolean(b) => *b,
            Atomic::Untyped(v) | Atomic::String(v, _) | Atomic::AnyURI(v) => !v.is_empty(),
            a if a.is_numeric() => {
                let f = a.to_f64();
                f != 0.0 && !f.is_nan()
            }
            _ => true,
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_with_parameters() {
        let doc = crossfoot_core::xml::parse_str("p.xml", "<p xmlns:r='urn:r'/>").unwrap();
        let n = doc.document_element().unwrap();
        let mut env = Env {
            dyn_env: Rc::new(DynEnv::new()),
            inst: None,
            params: HashMap::new(),
            link_roles: Rc::new(HashMap::new()),
        };
        env.params
            .insert("{}p".into(), Rc::new(vec![Item::int(20)]));
        let v = env.eval(n, "$p + 1", &[], None).unwrap();
        assert_eq!(single_atomic(&v).unwrap().to_string_owned(), "21");
        let q = env.eval(n, "QName('urn:r', 'm1')", &[], None).unwrap();
        assert!(matches!(single_atomic(&q), Some(Atomic::QName(_))));
        // no context item: path expressions fail
        assert!(env.eval(n, "//x", &[], None).is_err());
    }
}
