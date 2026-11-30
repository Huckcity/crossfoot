//! Relationship navigation for `xfi:concept-relationships` and the concept-relation filter.

use std::rc::Rc;

use crossfoot_core::xml::Node;
use crossfoot_core::RelId;
use crossfoot_xpath::xdm::item::{Item, Seq};
use crossfoot_xpath::xml::tree::{self as xt, NodeRef};
use crossfoot_xpath::XResult;

use crate::eval::{EvalState, Proc};

impl<'a> Proc<'a> {
    /// Relationships are exposed to XPath as elements of a synthetic tree, one per arc.
    pub fn rel_doc(&self) -> Rc<xt::Document> {
        if let Some(d) = self.rel_tree.borrow().as_ref() {
            return d.clone();
        }
        let mut b = xt::TreeBuilder::new();
        b.start_document();
        b.start_element(xt::QName::new(None, None, "relationships"), vec![]);
        for _ in 0..self.dts.arcs.len() {
            b.start_element(xt::QName::new(None, None, "relationship"), vec![]);
            b.end_element();
        }
        b.end_element();
        b.end_document();
        let d = b.finish();
        *self.rel_tree.borrow_mut() = Some(d.clone());
        d
    }

    pub fn rel_item(&self, r: RelId) -> Item {
        Item::Node(self.rel_doc().node(r.0 + 2))
    }

    pub fn rel_of_node(&self, n: &NodeRef) -> Option<RelId> {
        let d = self.rel_tree.borrow().clone()?;
        if !Rc::ptr_eq(&d, &n.doc) || n.idx < 2 {
            return None;
        }
        Some(RelId(n.idx - 2))
    }

    pub fn concept_relationships(&self, _a: &[Seq]) -> XResult<Seq> {
        Ok(vec![])
    }

    pub fn concept_relation_pred(&self, _st: &EvalState, _n: Node<'_>, _f: usize) -> XResult<bool> {
        Ok(false)
    }
}
