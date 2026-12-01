//! Fact aspects (XBRL Variables 1.0 §2): values, aspect matching and XML s-equality.

use std::collections::BTreeSet;

use crossfoot_core::xml::{Node, NodeKind};
use crossfoot_core::{Context, DimContainer, DimValue, Frag, QName, Unit};

use crate::eval::Proc;

#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Aspect {
    Location,
    Concept,
    Entity,
    Period,
    Unit,
    CSeg,
    CScen,
    NSeg,
    NScen,
    /// All dimensions (pseudo aspect, never matched itself).
    Dims,
    Dim(QName),
}

impl Aspect {
    pub fn from_token(t: &str) -> Option<Aspect> {
        Some(match t {
            "location" => Aspect::Location,
            "concept" => Aspect::Concept,
            "entityIdentifier" | "entity-identifier" => Aspect::Entity,
            "period" => Aspect::Period,
            "unit" => Aspect::Unit,
            "nonXDTSegment" | "non-XDT-segment" => Aspect::NSeg,
            "nonXDTScenario" | "non-XDT-scenario" => Aspect::NScen,
            "dimension" | "dimensions" => Aspect::Dims,
            "segment" | "complete-segment" => Aspect::CSeg,
            "scenario" | "complete-scenario" => Aspect::CScen,
            _ => return None,
        })
    }
}

pub fn model_aspects(dimensional: bool) -> Vec<Aspect> {
    if dimensional {
        vec![
            Aspect::Concept,
            Aspect::Period,
            Aspect::Unit,
            Aspect::Location,
            Aspect::Entity,
            Aspect::Dims,
            Aspect::NSeg,
            Aspect::NScen,
        ]
    } else {
        vec![
            Aspect::Concept,
            Aspect::Period,
            Aspect::Unit,
            Aspect::Location,
            Aspect::Entity,
            Aspect::CSeg,
            Aspect::CScen,
        ]
    }
}

#[derive(Clone, Debug)]
pub enum DV {
    Explicit(QName, DimContainer),
    Default(QName),
    Typed(String, Frag, DimContainer),
}

impl DV {
    pub fn member(&self) -> Option<&QName> {
        match self {
            DV::Explicit(q, _) | DV::Default(q) => Some(q),
            DV::Typed(..) => None,
        }
    }
}

/// Is a node ignorable for s-equality (comments, PIs, whitespace text)?
fn ignorable(n: &Node<'_>) -> bool {
    match n.kind() {
        NodeKind::Comment | NodeKind::ProcessingInstruction => true,
        NodeKind::Text => n.text().map(|t| t.trim().is_empty()).unwrap_or(true),
        _ => false,
    }
}

/// Structural equality of two XML subtrees (names, attributes, text), the way XBRL s-equal
/// compares segment/scenario content.
pub fn xml_eq(a: Node<'_>, b: Node<'_>) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    match a.kind() {
        NodeKind::Text => {
            let (x, y) = (a.text().unwrap_or("").trim(), b.text().unwrap_or("").trim());
            if x == y {
                return true;
            }
            if let (Ok(p), Ok(q)) = (x.parse::<f64>(), y.parse::<f64>()) {
                return p == q;
            }
            if x.contains(':') && y.contains(':') {
                if let (Some(pa), Some(pb)) = (a.parent_element(), b.parent_element()) {
                    if let (Some(qa), Some(qb)) = (
                        crate::xp::resolve_qname(pa, x),
                        crate::xp::resolve_qname(pb, y),
                    ) {
                        return qa == qb;
                    }
                }
            }
            false
        }
        NodeKind::Element => {
            if a.name() != b.name() {
                return false;
            }
            let aa: Vec<_> = a
                .attributes()
                .iter()
                .filter(|x| {
                    &*x.name.ns != crossfoot_core::ns::XSI || &*x.name.local != "schemaLocation"
                })
                .collect();
            let ba: Vec<_> = b
                .attributes()
                .iter()
                .filter(|x| {
                    &*x.name.ns != crossfoot_core::ns::XSI || &*x.name.local != "schemaLocation"
                })
                .collect();
            if aa.len() != ba.len() {
                return false;
            }
            for x in &aa {
                match ba.iter().find(|y| y.name == x.name) {
                    Some(y)
                        if y.value.trim() == x.value.trim()
                            || num_eq(&x.value, &y.value)
                            || qname_attr_eq(a, &x.value, b, &y.value) => {}
                    _ => return false,
                }
            }
            let ac: Vec<_> = a.children().filter(|c| !ignorable(c)).collect();
            let bc: Vec<_> = b.children().filter(|c| !ignorable(c)).collect();
            if ac.len() != bc.len() {
                // text split across nodes: compare string values of simple content
                if ac.iter().all(|c| c.kind() == NodeKind::Text)
                    && bc.iter().all(|c| c.kind() == NodeKind::Text)
                {
                    return a.string_value().trim() == b.string_value().trim();
                }
                return false;
            }
            ac.iter().zip(bc.iter()).all(|(x, y)| xml_eq(*x, *y))
        }
        _ => true,
    }
}

fn num_eq(a: &str, b: &str) -> bool {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => x == y && !x.is_nan(),
        _ => false,
    }
}

fn qname_attr_eq(a: Node<'_>, av: &str, b: Node<'_>, bv: &str) -> bool {
    match (
        crate::xp::resolve_qname(a, av),
        crate::xp::resolve_qname(b, bv),
    ) {
        (Some(x), Some(y)) => av.contains(':') && bv.contains(':') && x == y,
        _ => false,
    }
}

impl<'a> Proc<'a> {
    pub fn ctx_of(&self, f: usize) -> Option<&'a Context> {
        let fi = &self.facts[f];
        fi.ctx.map(|i| &self.inst.contexts[i])
    }
    pub fn unit_of(&self, f: usize) -> Option<&'a Unit> {
        let fi = &self.facts[f];
        fi.unit.map(|i| &self.inst.units[i])
    }

    pub fn dim_value(&self, f: usize, dim: &QName) -> Option<DV> {
        let ctx = self.ctx_of(f)?;
        for d in &ctx.dims {
            match d {
                DimValue::Explicit {
                    dimension,
                    member,
                    container,
                } if dimension == dim => return Some(DV::Explicit(member.clone(), *container)),
                DimValue::Typed {
                    dimension,
                    value,
                    canonical,
                    container,
                } if dimension == dim => {
                    return Some(DV::Typed(canonical.clone(), *value, *container))
                }
                _ => {}
            }
        }
        self.dim_defaults.get(dim).map(|m| DV::Default(m.clone()))
    }

    /// Dimension aspects of an item fact: dimensions in its context plus defaulted ones.
    pub fn dim_aspects(&self, f: usize) -> BTreeSet<QName> {
        let mut s: BTreeSet<QName> = self.dim_defaults.keys().cloned().collect();
        if let Some(ctx) = self.ctx_of(f) {
            for d in &ctx.dims {
                s.insert(d.dimension().clone());
            }
        }
        s
    }

    /// Non-dimensional children of the segment (`seg`) or scenario.
    pub fn non_dim_nodes(&self, f: usize, seg: bool) -> Vec<Node<'a>> {
        let Some(ctx) = self.ctx_of(f) else {
            return vec![];
        };
        let frag = if seg { ctx.segment } else { ctx.scenario };
        let Some(fr) = frag else { return vec![] };
        self.inst
            .node(fr)
            .elements()
            .filter(|e| &*e.name().ns != crossfoot_core::ns::XBRLDI)
            .collect()
    }

    pub fn container_node(&self, f: usize, seg: bool) -> Option<Node<'a>> {
        let ctx = self.ctx_of(f)?;
        let frag = if seg { ctx.segment } else { ctx.scenario };
        frag.map(|fr| self.inst.node(fr))
    }

    pub fn aspect_match(&self, f1: Option<usize>, f2: usize, a: &Aspect) -> bool {
        let Some(f1) = f1 else { return false };
        if f1 == f2 {
            return true;
        }
        if let Aspect::Dim(d) = a {
            if let Some(eq) = self.eq_defs.get(d) {
                if let (Some(DV::Typed(..)), Some(DV::Typed(..))) =
                    (self.dim_value(f1, d), self.dim_value(f2, d))
                {
                    return self.custom_equal(*eq, f1, f2);
                }
            }
        }
        self.aspect_id(f1, a) == self.aspect_id(f2, a)
    }

    /// Can facts be grouped on these aspects by their aspect ids? (Not when a typed
    /// dimension has a custom equality definition.)
    pub fn hashable(&self, aspects: &[Aspect]) -> bool {
        self.eq_defs.is_empty()
            || !aspects
                .iter()
                .any(|a| matches!(a, Aspect::Dim(d) if self.eq_defs.contains_key(d)))
    }

    /// Evaluate a custom equality definition with `$aspectTest:a` / `$aspectTest:b` bound to
    /// the two facts.
    fn custom_equal(&self, eq: crossfoot_core::ResourceId, f1: usize, f2: usize) -> bool {
        use std::collections::HashMap;
        use std::rc::Rc;
        const NS_AT: &str = "http://xbrl.org/2008/variable/aspectTest";
        let a = QName::with_prefix(NS_AT, "a", "aspectTest");
        let b = QName::with_prefix(NS_AT, "b", "aspectTest");
        let mut g = HashMap::new();
        let mut names = vec![a.clone(), b.clone()];
        g.insert(crate::xp::xq(&a), 0);
        g.insert(crate::xp::xq(&b), 1);
        let mut vals = vec![
            Some(Rc::new(vec![self.fact_item(f1)])),
            Some(Rc::new(vec![self.fact_item(f2)])),
        ];
        let params = self.params.borrow();
        for p in &self.model.params {
            if !g.contains_key(&crate::xp::xq(&p.name)) {
                g.insert(crate::xp::xq(&p.name), names.len());
                names.push(p.name.clone());
                vals.push(params.get(&p.name).cloned());
            }
        }
        drop(params);
        let st = crate::eval::EvalState {
            vsi: 6_000_000,
            scope: Rc::new(crate::eval::Scope {
                globals: Rc::new(g),
                names,
            }),
            vals,
            bindings: Vec::new(),
            uaf: HashMap::new(),
            evals: Vec::new(),
            seen: Default::default(),
            exist_count: 0,
            sat: 0,
            unsat: 0,
            messages: Vec::new(),
        };
        let n = self.res_node(eq);
        match self.eval_bool(Some(&st), n, n.att("test").unwrap_or("true()"), None) {
            Ok(v) => v,
            Err(e) => {
                self.xerror(&e, "equality definition");
                false
            }
        }
    }

    pub fn aspects_match(&self, f1: Option<usize>, f2: usize, aspects: &[Aspect]) -> bool {
        if f1 == Some(f2) {
            return true;
        }
        aspects.iter().all(|a| self.aspect_match(f1, f2, a))
    }
}

impl<'a> Proc<'a> {
    pub fn dv_eq(&self, a: Option<DV>, b: Option<DV>) -> bool {
        match (&a, &b) {
            (Some(DV::Typed(x, fa, _)), Some(DV::Typed(y, fb, _))) => {
                if x == y {
                    return true;
                }
                let na = self.inst.node(*fa).elements().next();
                let nb = self.inst.node(*fb).elements().next();
                match (na, nb) {
                    (Some(p), Some(q)) => xml_eq(p, q),
                    _ => false,
                }
            }
            _ => dv_match(a, b),
        }
    }
}

pub fn dv_match(a: Option<DV>, b: Option<DV>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(DV::Typed(x, ..)), Some(DV::Typed(y, ..))) => x == y,
        (Some(DV::Typed(..)), _) | (_, Some(DV::Typed(..))) => false,
        (Some(x), Some(y)) => x.member() == y.member(),
        _ => false,
    }
}

/// Canonical form of an XML subtree consistent with `xml_eq`: element names, attributes
/// sorted by name (values normalized: numbers by value, QNames by expanded name), and
/// non-ignorable children; simple content by its normalized string value.
pub fn canon_xml(n: Node<'_>, out: &mut String) {
    match n.kind() {
        NodeKind::Text => {
            out.push('T');
            norm_value(n.parent_element(), n.text().unwrap_or(""), out);
        }
        NodeKind::Element => {
            out.push('<');
            out.push_str(&n.name().clark());
            let mut atts: Vec<_> = n
                .attributes()
                .iter()
                .filter(|x| {
                    &*x.name.ns != crossfoot_core::ns::XSI || &*x.name.local != "schemaLocation"
                })
                .collect();
            atts.sort_by_key(|a| a.name.clark());
            for a in atts {
                out.push(' ');
                out.push_str(&a.name.clark());
                out.push('=');
                norm_value(Some(n), &a.value, out);
            }
            out.push('>');
            let ch: Vec<_> = n.children().filter(|c| !ignorable(c)).collect();
            if !ch.is_empty() && ch.iter().all(|c| c.kind() == NodeKind::Text) {
                out.push('T');
                norm_value(Some(n), &n.string_value(), out);
            } else {
                for c in ch {
                    canon_xml(c, out);
                }
            }
            out.push_str("</>");
        }
        _ => {}
    }
}

fn norm_value(scope: Option<Node<'_>>, v: &str, out: &mut String) {
    let t = v.trim();
    if let Ok(x) = t.parse::<f64>() {
        if !x.is_nan() {
            out.push_str(&format!("#{:?}", x));
            return;
        }
    }
    if t.contains(':') {
        if let Some(q) = scope.and_then(|s| crate::xp::resolve_qname(s, t)) {
            out.push('Q');
            out.push_str(&q.clark());
            return;
        }
    }
    out.push('S');
    out.push_str(&t.replace('<', "&lt;"));
}

impl<'a> Proc<'a> {
    /// Interned id of a fact's value for an aspect: two facts match on the aspect exactly
    /// when their ids are equal (the semantics of `aspect_match`, which is built on it).
    pub fn aspect_id(&self, f: usize, a: &Aspect) -> u32 {
        let key = (f, a.clone());
        if let Some(id) = self.aspect_ids.borrow().get(&key) {
            return *id;
        }
        let canon = self.aspect_canon(f, a);
        let id = {
            let mut m = self.interned.borrow_mut();
            let next = m.len() as u32 + 2;
            *m.entry(canon).or_insert(next)
        };
        self.aspect_ids.borrow_mut().insert(key, id);
        id
    }

    /// Aspect ids of a fact for several aspects (an index key).
    pub fn aspect_sig(&self, f: usize, aspects: &[Aspect]) -> Vec<u32> {
        aspects.iter().map(|a| self.aspect_id(f, a)).collect()
    }

    fn aspect_canon(&self, f: usize, a: &Aspect) -> String {
        let fi = &self.facts[f];
        match a {
            Aspect::Location => return format!("L{}", fi.parent_x),
            Aspect::Concept => return format!("C{}", fi.concept.clark()),
            Aspect::Dims => return "*".into(),
            _ => {}
        }
        if fi.tuple {
            return "tuple".into();
        }
        if *a == Aspect::Unit {
            return match self.unit_of(f) {
                None => "U-".into(),
                Some(u) => {
                    let mut n: Vec<String> = u.numerator.iter().map(|q| q.clark()).collect();
                    let mut d: Vec<String> = u.denominator.iter().map(|q| q.clark()).collect();
                    n.sort();
                    d.sort();
                    format!("U{}/{}", n.join("*"), d.join("*"))
                }
            };
        }
        let Some(c) = self.ctx_of(f) else {
            // no context: matches nothing but itself
            return format!("noctx{}", f);
        };
        match a {
            Aspect::Period => format!("P{:?}", c.period),
            Aspect::Entity => format!("E{}|{}", c.entity_scheme, c.entity_id.trim()),
            Aspect::CSeg | Aspect::CScen => {
                let mut s = String::from(if *a == Aspect::CSeg { "S" } else { "R" });
                if let Some(x) = self.container_node(f, *a == Aspect::CSeg) {
                    if x.elements().next().is_some() {
                        canon_xml(x, &mut s);
                    }
                }
                s
            }
            Aspect::NSeg | Aspect::NScen => {
                let mut s = String::from(if *a == Aspect::NSeg { "NS" } else { "NR" });
                for x in self.non_dim_nodes(f, *a == Aspect::NSeg) {
                    canon_xml(x, &mut s);
                }
                s
            }
            Aspect::Dim(d) => match self.dim_value(f, d) {
                None => "D-".into(),
                Some(DV::Explicit(m, _)) | Some(DV::Default(m)) => format!("Dm{}", m.clark()),
                Some(DV::Typed(canon, fr, _)) => match self.inst.node(fr).elements().next() {
                    Some(x) => {
                        let mut s = String::from("Dx");
                        canon_xml(x, &mut s);
                        s
                    }
                    None => format!("Dt{}", canon),
                },
            },
            _ => "*".into(),
        }
    }
}
