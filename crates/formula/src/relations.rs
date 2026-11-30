//! Relationship navigation for `xfi:concept-relationships` and the concept-relation filter.

use std::collections::HashSet;
use std::rc::Rc;

use crossfoot_core::xml::Node;
use crossfoot_core::{Endpoint, QName, RelId, Relationship};
use crossfoot_xpath::xdm::atomic::Atomic;
use crossfoot_xpath::xdm::item::{Item, Seq};
use crossfoot_xpath::xml::tree::{self as xt, NodeRef};
use crossfoot_xpath::xpath::eval::atomize;
use crossfoot_xpath::{XError, XResult};

use crate::eval::{err, EvalState, Proc, VKind};
use crate::filters::NS_CRF;
use crate::xp;

pub const XFI_ROOT: (&str, &str) = (xp::XFI, "root");
const DEFAULT_LINK_ROLE: &str = "http://www.xbrl.org/2003/role/link";

struct RelSet<'a> {
    rels: Vec<(RelId, &'a Relationship)>,
}

impl<'a> RelSet<'a> {
    fn from(&self, q: &QName) -> Vec<RelId> {
        let mut v: Vec<&(RelId, &Relationship)> = self
            .rels
            .iter()
            .filter(|(_, r)| matches!(&r.from, Endpoint::Concept(c) if c == q))
            .collect();
        v.sort_by(|a, b| {
            a.1.order
                .partial_cmp(&b.1.order)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        v.into_iter().map(|x| x.0).collect()
    }
    fn to(&self, q: &QName) -> Vec<RelId> {
        self.rels
            .iter()
            .filter(|(_, r)| matches!(&r.to, Endpoint::Concept(c) if c == q))
            .map(|x| x.0)
            .collect()
    }
    fn get(&self, id: RelId) -> &'a Relationship {
        self.rels.iter().find(|x| x.0 == id).map(|x| x.1).unwrap()
    }
    fn roots(&self) -> Vec<QName> {
        let mut out: Vec<QName> = Vec::new();
        for (_, r) in &self.rels {
            if let Endpoint::Concept(c) = &r.from {
                if !out.contains(c) && self.to(c).is_empty() {
                    out.push(c.clone());
                }
            }
        }
        out
    }
}

fn concept_of(e: &Endpoint) -> Option<&QName> {
    match e {
        Endpoint::Concept(c) => Some(c),
        _ => None,
    }
}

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

    fn rel_set(
        &self,
        linkrole: Option<&str>,
        arcrole: &str,
        link: Option<&QName>,
        arc: Option<&QName>,
    ) -> RelSet<'a> {
        let dts: &'a crossfoot_core::Dts = self.dts;
        let mut rels: Vec<(RelId, &'a Relationship)> = Vec::new();
        for (k, ids) in dts.networks.iter() {
            if &*k.arcrole != arcrole || linkrole.map(|l| &*k.link_role != l).unwrap_or(false) {
                continue;
            }
            for &id in ids {
                let r = dts.rel(id);
                if link.map(|l| &r.link_name == l).unwrap_or(true)
                    && arc.map(|a| &r.arc_name == a).unwrap_or(true)
                {
                    rels.push((id, r));
                }
            }
        }
        RelSet { rels }
    }

    /// `xfi:concept-relationships` core: relationship ids from a source concept along an axis.
    #[allow(clippy::too_many_arguments)]
    pub fn concept_rels(
        &self,
        source: &QName,
        linkrole: &str,
        arcrole: &str,
        axis: &str,
        generations: Option<i64>,
        link: Option<&QName>,
        arc: Option<&QName>,
    ) -> XResult<Vec<RelId>> {
        let allowed = [
            "descendant",
            "child",
            "ancestor",
            "parent",
            "sibling",
            "sibling-or-descendant",
        ];
        if !allowed.contains(&axis) {
            return Err(err(
                "xfie:InvalidConceptRelationParameters",
                format!("invalid axis {}", axis),
            ));
        }
        let is_root = source.is(XFI_ROOT.0, XFI_ROOT.1);
        if !is_root && self.dts.concept(source).is_none() {
            return Ok(vec![]);
        }
        let mut generations = match generations {
            Some(g) => {
                if g < 0 {
                    return Err(err(
                        "xfie:InvalidConceptRelationParameters",
                        "generations must be non-negative",
                    ));
                }
                if matches!(axis, "child" | "parent" | "sibling") && g != 1 {
                    return Err(err(
                        "xfie:InvalidConceptRelationParameters",
                        "generations must be 1 for this axis",
                    ));
                }
                g
            }
            None => {
                if matches!(axis, "child" | "parent" | "sibling") {
                    1
                } else {
                    0
                }
            }
        };
        let mut axis = axis;
        if axis == "child" {
            axis = "descendant";
        } else if axis == "parent" {
            axis = "ancestor";
        }
        let lr = if linkrole.is_empty() {
            Some(DEFAULT_LINK_ROLE)
        } else if linkrole == "XBRL-all-linkroles" {
            None
        } else {
            Some(linkrole)
        };
        let rs = self.rel_set(lr, arcrole, link, arc);
        if rs.rels.is_empty() {
            return Ok(vec![]);
        }
        let mut result: Vec<RelId> = Vec::new();
        let mut visited: HashSet<QName> = HashSet::new();
        visited.insert(source.clone());
        let rels: Vec<RelId>;
        if is_root {
            if matches!(axis, "sibling" | "ancestor") {
                return Ok(vec![]);
            }
            let roots = rs.roots();
            visited = roots.iter().cloned().collect();
            rels = roots.iter().flat_map(|c| rs.from(c)).collect();
            if generations == 1 {
                return Ok(rels);
            }
            if generations > 1 {
                generations -= 1;
            }
        } else if axis == "descendant" {
            rels = rs.from(source);
        } else if axis == "ancestor" {
            rels = rs.to(source);
        } else {
            let to = rs.to(source);
            let Some(&self_rel) = to.first() else {
                return Ok(vec![]);
            };
            let parent = concept_of(&rs.get(self_rel).from).cloned();
            let Some(parent) = parent else {
                return Ok(vec![]);
            };
            let sibs = rs.from(&parent);
            if axis == "sibling" {
                return Ok(sibs
                    .into_iter()
                    .filter(|r| concept_of(&rs.get(*r).to) != Some(source))
                    .collect());
            }
            // sibling-or-descendant
            let g = if generations == 0 { 0 } else { generations + 1 };
            let mut desc = Vec::new();
            let mut vis = HashSet::new();
            self.rel_step(&rs, &[self_rel], "descendant", g, &mut desc, &mut vis);
            let idx = sibs.iter().position(|r| *r == self_rel).unwrap_or(0);
            let mut out: Vec<RelId> = sibs[..idx].to_vec();
            out.extend(desc.into_iter().skip(1));
            out.extend(sibs[idx + 1..].iter().copied());
            return Ok(out);
        }
        if !rels.is_empty() {
            self.rel_step(&rs, &rels, axis, generations, &mut result, &mut visited);
        }
        Ok(result)
    }

    fn rel_step(
        &self,
        rs: &RelSet<'_>,
        rels: &[RelId],
        axis: &str,
        generations: i64,
        result: &mut Vec<RelId>,
        visited: &mut HashSet<QName>,
    ) {
        for &r in rels {
            let rel = rs.get(r);
            let concept = if axis == "descendant" {
                concept_of(&rel.to)
            } else {
                concept_of(&rel.from)
            };
            result.push(r);
            let Some(concept) = concept.cloned() else {
                continue;
            };
            if generations > 1 || (generations == 0 && !visited.contains(&concept)) {
                let next = if generations > 1 { generations - 1 } else { 0 };
                if generations == 0 {
                    visited.insert(concept.clone());
                }
                let step = if axis == "descendant" {
                    rs.from(&concept)
                } else {
                    rs.to(&concept)
                };
                self.rel_step(rs, &step, axis, next, result, visited);
            }
        }
    }

    pub fn concept_relationships(&self, a: &[Seq]) -> XResult<Seq> {
        let at = |i: usize| -> XResult<Vec<Atomic>> {
            atomize(a.get(i).map(|s| s.as_slice()).unwrap_or(&[]))
        };
        let source = match at(0)?.first() {
            Some(Atomic::QName(q)) => xp::cq(q),
            Some(_) => return Err(XError::new("XPTY0004", "source must be an xs:QName")),
            None => return Ok(vec![]),
        };
        let linkrole = at(1)?
            .first()
            .map(|x| x.to_string_owned())
            .unwrap_or_default();
        let arcrole = at(2)?
            .first()
            .map(|x| x.to_string_owned())
            .unwrap_or_default();
        let axis = at(3)?
            .first()
            .map(|x| x.to_string_owned())
            .unwrap_or_default();
        let generations = if a.len() > 4 {
            at(4)?.first().map(|x| x.to_f64() as i64)
        } else {
            None
        };
        let link = if a.len() > 5 {
            match at(5)?.first() {
                Some(Atomic::QName(q)) => Some(xp::cq(q)),
                _ => None,
            }
        } else {
            None
        };
        let arc = if a.len() > 6 {
            match at(6)?.first() {
                Some(Atomic::QName(q)) => Some(xp::cq(q)),
                _ => None,
            }
        } else {
            None
        };
        let rels = self.concept_rels(
            &source,
            &linkrole,
            &arcrole,
            &axis,
            generations,
            link.as_ref(),
            arc.as_ref(),
        )?;
        Ok(rels.into_iter().map(|r| self.rel_item(r)).collect())
    }

    fn crf_value(
        &self,
        st: &EvalState,
        n: Node<'_>,
        plain: &str,
        expr: &str,
    ) -> XResult<Option<String>> {
        if let Some(c) = n.elements().find(|c| c.is(NS_CRF, plain)) {
            return Ok(Some(c.string_value().trim().to_string()));
        }
        if let Some(c) = n.elements().find(|c| c.is(NS_CRF, expr)) {
            return self.eval_string(Some(st), c, &c.string_value(), None);
        }
        Ok(None)
    }

    fn crf_qname(
        &self,
        st: &EvalState,
        n: Node<'_>,
        plain: &str,
        expr: &str,
    ) -> XResult<Option<QName>> {
        if let Some(c) = n.elements().find(|c| c.is(NS_CRF, plain)) {
            return Ok(xp::resolve_qname(c, &c.string_value()));
        }
        if let Some(c) = n.elements().find(|c| c.is(NS_CRF, expr)) {
            return self.eval_qname(Some(st), c, &c.string_value(), None);
        }
        Ok(None)
    }

    pub fn concept_relation_pred(&self, st: &EvalState, n: Node<'_>, f: usize) -> XResult<bool> {
        let source: Option<QName> = if let Some(v) = n.elements().find(|c| c.is(NS_CRF, "variable"))
        {
            let var = xp::resolve_qname_nodefault(v, &v.string_value());
            var.and_then(|var| {
                st.bindings
                    .iter()
                    .rev()
                    .find(|b| b.name == var && b.kind == VKind::Fact && !b.fallback)
                    .and_then(|b| b.fact)
            })
            .map(|of| self.facts[of].concept.clone())
        } else {
            self.crf_qname(st, n, "qname", "qnameExpression")
                .ok()
                .flatten()
        };
        let Some(source) = source else {
            return Ok(false);
        };
        let linkrole = self
            .crf_value(st, n, "linkrole", "linkroleExpression")
            .ok()
            .flatten()
            .unwrap_or_default();
        let link = self
            .crf_qname(st, n, "linkname", "linknameExpression")
            .ok()
            .flatten();
        let arcrole = self
            .crf_value(st, n, "arcrole", "arcroleExpression")
            .ok()
            .flatten()
            .unwrap_or_default();
        let arc = self
            .crf_qname(st, n, "arcname", "arcnameExpression")
            .ok()
            .flatten();
        let axis = n
            .elements()
            .find(|c| c.is(NS_CRF, "axis"))
            .map(|c| c.string_value().trim().to_string())
            .unwrap_or_else(|| "child".into());
        let generations: i64 = match n
            .elements()
            .find(|c| c.is(NS_CRF, "generations"))
            .and_then(|c| c.string_value().trim().parse().ok())
        {
            Some(g) => g,
            None => {
                if matches!(axis.as_str(), "sibling" | "child" | "parent") {
                    1
                } else {
                    0
                }
            }
        };
        let is_from = axis.starts_with("parent") || axis.starts_with("ancestor");
        let base_axis = axis.replace("-or-self", "");
        let rels = self
            .concept_rels(
                &source,
                &linkrole,
                &arcrole,
                &base_axis,
                Some(generations),
                link.as_ref(),
                arc.as_ref(),
            )
            .unwrap_or_default();
        let fq = &self.facts[f].concept;
        let test = n.att("test");
        for r in &rels {
            let rel = self.dts.rel(*r);
            let ep = if is_from { &rel.from } else { &rel.to };
            if concept_of(ep) == Some(fq) {
                let ok = match test {
                    None => true,
                    Some(t) => self
                        .eval_bool(Some(st), n, t, Some(self.rel_item(*r)))
                        .unwrap_or(false),
                };
                if ok {
                    return Ok(true);
                }
            }
        }
        let crel = |q: &QName, ax: &str| {
            self.concept_rels(
                q,
                &linkrole,
                &arcrole,
                ax,
                Some(1),
                link.as_ref(),
                arc.as_ref(),
            )
            .unwrap_or_default()
        };
        if axis.starts_with("sibling")
            && fq != &source
            && crel(&source, "parent").is_empty()
            && crel(fq, "parent").is_empty()
            && !crel(fq, "child").is_empty()
        {
            return Ok(true);
        }
        if axis.ends_with("-or-self") {
            if source.is(XFI_ROOT.0, XFI_ROOT.1) {
                if crel(fq, "parent").is_empty() && !crel(fq, "child").is_empty() {
                    return Ok(true);
                }
            } else if fq == &source {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
