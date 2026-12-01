//! crossfoot-xpath: XPath 2.0/3.1 engine for XBRL Formula.
//!
//! Derived from xmloom (MIT), github.com/Huckcity/xmloom — the XML tree, XDM and XPath
//! parser/evaluator, without the XSLT/Schematron layers. Crossfoot additions: an extension
//! hook (`xpath::eval::Extension`) through which the formula crate registers the XBRL
//! function registry and custom functions, and type annotations on tree nodes
//! (`xml::tree::Document::types`) so facts atomize to their schema types.
#![allow(
    clippy::all,
    dead_code,
    unused_imports,
    unused_variables,
    unused_mut,
    unused_assignments,
    unreachable_code,
    unreachable_patterns
)]

pub mod error;
pub mod uri;
pub mod xdm;
pub mod xml;
pub mod xpath;

pub use error::{XError, XResult};

#[cfg(test)]
mod tests {
    use super::xdm::item::{Item, Seq};
    use super::xml::tree::QName;
    use super::xpath::eval::{Ctx, DynEnv, Extension};
    use super::xpath::parser::StaticContext;
    use super::xpath::XPath;
    use super::XResult;
    use std::collections::HashMap;
    use std::rc::Rc;

    #[test]
    fn evaluates_arithmetic() {
        let v = super::xpath::evaluate("1 + 2 * 3", None).unwrap();
        assert_eq!(v.len(), 1);
        match &v[0] {
            Item::Atomic(a) => assert_eq!(a.to_string_owned(), "7"),
            _ => panic!("not atomic"),
        }
    }

    struct Ext;
    impl Extension for Ext {
        fn call(&self, _ctx: &mut Ctx, idx: usize, args: Vec<Seq>) -> XResult<Seq> {
            assert_eq!(idx, 0);
            Ok(vec![Item::int(args[0].len() as i128 * 10)])
        }
    }

    #[test]
    fn extension_functions_and_globals() {
        let mut sc = StaticContext::default();
        sc.namespaces.insert("x".into(), "urn:x".into());
        let mut fns = HashMap::new();
        fns.insert((QName::new(Some("x"), Some("urn:x"), "count10"), 1), 0usize);
        sc.user_fns = Rc::new(fns);
        let mut g = HashMap::new();
        g.insert(QName::new(None, None, "v"), 0usize);
        sc.globals = Rc::new(g);
        let xp = XPath::compile("x:count10($v) + 1", &sc).unwrap();
        let mut ctx = Ctx::new(Rc::new(DynEnv::new()));
        ctx.ext = Some(Rc::new(Ext));
        ctx.globals = vec![super::xpath::eval::GlobalSlot::Done(Rc::new(vec![
            Item::int(1),
            Item::int(2),
        ]))];
        let v = xp.evaluate(&mut ctx, None).unwrap();
        match &v[0] {
            Item::Atomic(a) => assert_eq!(a.to_string_owned(), "21"),
            _ => panic!("not atomic"),
        }
    }

    #[test]
    fn collects_free_variables() {
        let fv = Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut sc = StaticContext::default();
        sc.free_vars = Some(fv.clone());
        sc.lenient_fns = true;
        XPath::compile("for $i in $a return $i + $b + unknown:f($c)", &sc).ok();
        let names: Vec<String> = fv.borrow().iter().map(|q| q.local.to_string()).collect();
        assert!(names.contains(&"a".to_string()) && names.contains(&"b".to_string()));
        assert!(!names.contains(&"i".to_string()));
    }

    fn doc_item(xml: &str) -> (Rc<super::xml::tree::Document>, Item) {
        let opts = super::xml::parser::ParseOptions {
            namespaces: true,
            ..Default::default()
        };
        let d = super::xml::parser::parse_document(xml, &opts).unwrap();
        let el = d
            .root()
            .children()
            .find(|c| c.kind() == super::xml::tree::NodeKind::Element)
            .unwrap();
        (d, Item::Node(el))
    }

    #[test]
    fn annotations_drive_element_tests_nilled_and_atomization() {
        use super::xdm::atomic::AT;
        let (d, root) = doc_item(
            r#"<r xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><a>5</a><b xsi:nil="true"/><t><a>1</a></t></r>"#,
        );
        let idx = |name: &str| {
            d.nodes
                .iter()
                .position(|n| n.name.as_ref().map(|q| &*q.local == name).unwrap_or(false))
                .unwrap() as u32
        };
        d.types.borrow_mut().insert(idx("a"), AT::Integer);
        d.types.borrow_mut().insert(idx("b"), AT::Decimal);
        d.types.borrow_mut().insert(idx("t"), AT::AnyType);
        let ev = |e: &str| super::xpath::evaluate(e, Some(root.clone()));
        let s = |e: &str| match &ev(e).unwrap()[0] {
            Item::Atomic(a) => a.to_string_owned(),
            _ => panic!("not atomic"),
        };
        assert_eq!(s("a[1] instance of element(a, xs:integer)"), "true");
        assert_eq!(s("a[1] instance of element(a, xs:decimal)"), "true");
        assert_eq!(s("a[1] instance of element(a, xs:string)"), "false");
        assert_eq!(s("nilled(b)"), "true");
        assert_eq!(s("count(data(b))"), "0");
        assert_eq!(s("a[1] + 1"), "6");
        assert_eq!(ev("data(t)").unwrap_err().code.local.as_ref(), "FOTY0012");
    }
}
