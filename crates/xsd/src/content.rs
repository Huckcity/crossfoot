//! Complex-type content models and element (instance) validation.
//!
//! Each complex type is compiled once into a [`Model`]: its attribute uses and wildcard, and
//! its content — empty, simple (a compiled simple type) or an element automaton (a Thompson
//! NFA over element/wildcard leaves, or a dedicated matcher for `xs:all`). Models are
//! memoized in the `SchemaSet` cache.

use std::collections::HashSet;
use std::sync::Arc;

use crossfoot_xml::{Atom, Node, QName, XML_NS};

use crate::simple::{builtin_st, validate_st, veq, St};
use crate::{SchemaSet, TypeKind, XsdError, XS};

pub const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// Occurrence counts above this are expanded only up to the minimum, then looped.
const EXPAND_CAP: u32 = 128;

#[derive(Clone, Debug)]
pub(crate) enum NsConstraint {
    Any,
    /// `##other`: neither the listed namespaces nor absent.
    Not(Vec<Atom>),
    List(Vec<Atom>),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Process {
    Strict,
    Lax,
    Skip,
}

#[derive(Clone, Debug)]
pub(crate) struct Wildcard {
    pub ns: NsConstraint,
    pub process: Process,
}

impl Wildcard {
    pub fn allows(&self, ns: &str) -> bool {
        match &self.ns {
            NsConstraint::Any => true,
            NsConstraint::Not(v) => !ns.is_empty() && !v.iter().any(|x| &**x == ns),
            NsConstraint::List(v) => v.iter().any(|x| &**x == ns),
        }
    }

    fn any_lax() -> Wildcard {
        Wildcard {
            ns: NsConstraint::Any,
            process: Process::Lax,
        }
    }

    fn parse(n: Node<'_>, tns: &str) -> Wildcard {
        let process = match n.att("processContents").map(str::trim) {
            Some("lax") => Process::Lax,
            Some("skip") => Process::Skip,
            _ => Process::Strict,
        };
        let spec = n.att("namespace").map(str::trim).unwrap_or("##any");
        let ns = match spec {
            "##any" => NsConstraint::Any,
            "##other" => NsConstraint::Not(vec![Atom::from(tns)]),
            _ => NsConstraint::List(
                spec.split_whitespace()
                    .map(|t| match t {
                        "##targetNamespace" => Atom::from(tns),
                        "##local" => Atom::from(""),
                        _ => Atom::from(t),
                    })
                    .collect(),
            ),
        };
        Wildcard { ns, process }
    }

    /// Union of two wildcards (attribute wildcards met along derivation / groups).
    fn union(&self, o: &Wildcard) -> Wildcard {
        let ns = match (&self.ns, &o.ns) {
            (NsConstraint::Any, _) | (_, NsConstraint::Any) => NsConstraint::Any,
            (NsConstraint::List(a), NsConstraint::List(b)) => {
                let mut v = a.clone();
                v.extend(b.iter().filter(|x| !a.contains(x)).cloned());
                NsConstraint::List(v)
            }
            (NsConstraint::Not(a), NsConstraint::List(b))
            | (NsConstraint::List(b), NsConstraint::Not(a)) => {
                let rest: Vec<Atom> = a.iter().filter(|x| !b.contains(x)).cloned().collect();
                if rest.is_empty() {
                    NsConstraint::Any
                } else {
                    NsConstraint::Not(rest)
                }
            }
            (NsConstraint::Not(a), NsConstraint::Not(b)) => {
                let both: Vec<Atom> = a.iter().filter(|x| b.contains(x)).cloned().collect();
                if both.is_empty() {
                    NsConstraint::Any
                } else {
                    NsConstraint::Not(both)
                }
            }
        };
        Wildcard {
            ns,
            process: self.process,
        }
    }
}

/// An element declaration as used in a content model (global or local).
#[derive(Clone, Debug)]
pub(crate) struct ElemInfo {
    pub name: QName,
    /// `None` = `xs:anyType`.
    pub type_name: Option<QName>,
    pub nillable: bool,
    pub is_abstract: bool,
    pub fixed: Option<String>,
    pub default: Option<String>,
    pub global: bool,
}

impl ElemInfo {
    fn from_global(set: &SchemaSet, q: &QName) -> Option<ElemInfo> {
        let d = set.elements.get(q)?;
        Some(ElemInfo {
            name: d.name.clone(),
            type_name: d.type_name.clone(),
            nillable: d.nillable,
            is_abstract: d.is_abstract,
            fixed: d.fixed.as_ref().map(|s| s.to_string()),
            default: d.default.as_ref().map(|s| s.to_string()),
            global: true,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Leaf {
    Elem(Arc<ElemInfo>),
    Any(Wildcard),
}

#[derive(Clone, Debug)]
pub(crate) struct Particle {
    pub min: u32,
    /// `None` = unbounded.
    pub max: Option<u32>,
    pub term: Term,
}

#[derive(Clone, Debug)]
pub(crate) enum Term {
    Leaf(Leaf),
    Seq(Vec<Particle>),
    Choice(Vec<Particle>),
    All(Vec<Particle>),
}

impl Particle {
    fn has_leaves(&self) -> bool {
        match &self.term {
            Term::Leaf(_) => true,
            Term::Seq(v) | Term::Choice(v) | Term::All(v) => v.iter().any(Particle::has_leaves),
        }
    }
}

/// Thompson NFA over leaves.
#[derive(Debug, Default)]
pub(crate) struct Nfa {
    eps: Vec<Vec<usize>>,
    edges: Vec<Vec<(usize, usize)>>,
    leaves: Vec<Leaf>,
    start: usize,
    accept: usize,
}

impl Nfa {
    fn state(&mut self) -> usize {
        self.eps.push(Vec::new());
        self.edges.push(Vec::new());
        self.eps.len() - 1
    }

    fn build(p: &Particle) -> Nfa {
        let mut n = Nfa::default();
        n.start = n.state();
        n.accept = n.particle(p, n.start);
        n
    }

    fn particle(&mut self, p: &Particle, from: usize) -> usize {
        let min = p.min.min(EXPAND_CAP);
        let mut cur = from;
        for _ in 0..min {
            cur = self.term(&p.term, cur);
        }
        match p.max {
            Some(m) if m <= EXPAND_CAP => {
                let end = self.state();
                self.eps[cur].push(end);
                for _ in min..m {
                    let e = self.term(&p.term, cur);
                    self.eps[e].push(end);
                    cur = e;
                }
                end
            }
            _ => {
                // unbounded (or too large to expand): loop
                let s = self.state();
                self.eps[cur].push(s);
                let e = self.term(&p.term, s);
                self.eps[e].push(s);
                s
            }
        }
    }

    fn term(&mut self, t: &Term, from: usize) -> usize {
        match t {
            Term::Leaf(l) => {
                let to = self.state();
                self.leaves.push(l.clone());
                let li = self.leaves.len() - 1;
                self.edges[from].push((li, to));
                to
            }
            Term::Seq(ps) => ps.iter().fold(from, |cur, p| self.particle(p, cur)),
            Term::Choice(ps) => {
                let end = self.state();
                for p in ps {
                    let e = self.particle(p, from);
                    self.eps[e].push(end);
                }
                end
            }
            Term::All(ps) => {
                // `all` nested where XSD 1.0 does not allow it: approximate by a bounded loop
                let choice = Particle {
                    min: 0,
                    max: Some(ps.len() as u32),
                    term: Term::Choice(ps.clone()),
                };
                self.particle(&choice, from)
            }
        }
    }

    fn closure(&self, set: &mut [bool]) {
        let mut stack: Vec<usize> = set
            .iter()
            .enumerate()
            .filter(|(_, b)| **b)
            .map(|(i, _)| i)
            .collect();
        while let Some(s) = stack.pop() {
            for &t in &self.eps[s] {
                if !set[t] {
                    set[t] = true;
                    stack.push(t);
                }
            }
        }
    }
}

#[derive(Debug)]
pub(crate) enum Matcher {
    Nfa(Nfa),
    /// `xs:all`: each element at most once, in any order. (leaf, required)
    All {
        items: Vec<(Leaf, bool)>,
        optional: bool,
    },
}

#[derive(Debug)]
pub(crate) enum Body {
    Empty,
    Simple(Arc<St>),
    Elements { mixed: bool, matcher: Matcher },
}

#[derive(Clone, Debug)]
pub(crate) struct AttrUse {
    pub name: QName,
    pub ty: Arc<St>,
    pub required: bool,
    pub fixed: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AttrUses {
    pub uses: Vec<AttrUse>,
    pub wildcard: Option<Wildcard>,
}

/// A compiled complex type.
#[derive(Debug)]
pub(crate) struct Model {
    pub body: Body,
    pub attrs: Arc<AttrUses>,
    /// The content particle (kept so extensions can append to it).
    pub particle: Option<Particle>,
    pub mixed: bool,
}

fn occurs(n: Node<'_>) -> (u32, Option<u32>) {
    let min = n
        .att("minOccurs")
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(1);
    let max = match n.att("maxOccurs").map(str::trim) {
        Some("unbounded") => None,
        Some(v) => Some(v.parse().unwrap_or(1)),
        None => Some(1),
    };
    (min, max)
}

fn xs_bool(n: Node<'_>, name: &str) -> Option<bool> {
    match n.att(name).map(str::trim) {
        Some("true") | Some("1") => Some(true),
        Some("false") | Some("0") => Some(false),
        _ => None,
    }
}

fn schema_root(n: Node<'_>) -> Option<Node<'_>> {
    n.doc.document_element()
}

fn target_ns(n: Node<'_>) -> String {
    schema_root(n)
        .and_then(|r| r.att("targetNamespace"))
        .unwrap_or("")
        .to_string()
}

fn is_particle(n: Node<'_>) -> bool {
    n.ns() == XS && matches!(n.local(), "sequence" | "choice" | "all" | "group")
}

impl SchemaSet {
    /// The compiled model of a complex type, or `None` for simple types.
    pub(crate) fn model(&self, ty: &QName) -> Result<Option<Arc<Model>>, XsdError> {
        self.model_depth(ty, 0)
    }

    fn model_depth(&self, ty: &QName, depth: u32) -> Result<Option<Arc<Model>>, XsdError> {
        if depth > 48 {
            return Err(XsdError::new(
                "xmlSchema:typeNotFound",
                format!("circular type derivation at {}", ty),
            ));
        }
        if ty.is(XS, "anyType") {
            return Ok(Some(any_type_model()));
        }
        if &*ty.ns == XS && crate::is_builtin(ty) {
            return Ok(None);
        }
        let Some(td) = self.types.get(ty) else {
            return Err(XsdError::new(
                "xmlSchema:typeNotFound",
                format!("unknown type {}", ty),
            ));
        };
        if td.kind == TypeKind::Simple {
            return Ok(None);
        }
        if let Some(m) = self.cache.model_get(td.doc, td.node) {
            return Ok(Some(m));
        }
        let n = self.docs[td.doc].node(td.node);
        let m = Arc::new(self.build_model(td.doc, n, depth + 1)?);
        self.cache.model_put(td.doc, td.node, m.clone());
        Ok(Some(m))
    }

    fn build_model(&self, doc: usize, n: Node<'_>, depth: u32) -> Result<Model, XsdError> {
        let tns = target_ns(n);
        let mut mixed = xs_bool(n, "mixed").unwrap_or(false);
        let mut attrs = AttrUses::default();
        if let Some(sc) = n.first_element_named(XS, "simpleContent") {
            let st = self.simple_type_node(doc, n.id, depth)?;
            if let Some(d) = sc
                .elements()
                .find(|d| d.ns() == XS && matches!(d.local(), "extension" | "restriction"))
            {
                self.inherit_attrs(d, &mut attrs, depth)?;
                self.collect_attrs(doc, d, &tns, &mut attrs, d.local() == "restriction", depth)?;
            }
            return Ok(Model {
                body: Body::Simple(st),
                attrs: Arc::new(attrs),
                particle: None,
                mixed: false,
            });
        }
        let mut particle: Option<Particle> = None;
        if let Some(cc) = n.first_element_named(XS, "complexContent") {
            if let Some(m) = xs_bool(cc, "mixed") {
                mixed = m;
            }
            if let Some(d) = cc
                .elements()
                .find(|d| d.ns() == XS && matches!(d.local(), "extension" | "restriction"))
            {
                let own = match d.elements().find(|c| is_particle(*c)) {
                    Some(p) => self.particle(doc, p, &tns, depth)?,
                    None => None,
                };
                let base = d.att("base").and_then(|v| d.resolve_qname(v, true));
                if d.local() == "extension" {
                    let base_model = match &base {
                        Some(b) if !b.is(XS, "anyType") => self.model_depth(b, depth)?,
                        _ => None,
                    };
                    let base_particle = base_model.as_ref().and_then(|m| m.particle.clone());
                    if base_model.as_ref().is_some_and(|m| m.mixed) {
                        mixed = true;
                    }
                    particle = match (base_particle, own) {
                        (Some(b), Some(o)) => Some(Particle {
                            min: 1,
                            max: Some(1),
                            term: Term::Seq(vec![b, o]),
                        }),
                        (Some(b), None) => Some(b),
                        (None, o) => o,
                    };
                } else {
                    particle = own;
                }
                self.inherit_attrs(d, &mut attrs, depth)?;
                self.collect_attrs(doc, d, &tns, &mut attrs, d.local() == "restriction", depth)?;
            }
        } else {
            if let Some(p) = n.elements().find(|c| is_particle(*c)) {
                particle = self.particle(doc, p, &tns, depth)?;
            }
            self.collect_attrs(doc, n, &tns, &mut attrs, false, depth)?;
        }
        let particle = particle.filter(Particle::has_leaves);
        let body = match &particle {
            None if !mixed => Body::Empty,
            None => Body::Elements {
                mixed,
                matcher: Matcher::Nfa(Nfa::build(&Particle {
                    min: 0,
                    max: Some(0),
                    term: Term::Seq(vec![]),
                })),
            },
            Some(p) => Body::Elements {
                mixed,
                matcher: matcher_for(p),
            },
        };
        Ok(Model {
            body,
            attrs: Arc::new(attrs),
            particle,
            mixed,
        })
    }

    /// Attribute uses inherited from the base type of an extension/restriction.
    fn inherit_attrs(&self, d: Node<'_>, attrs: &mut AttrUses, depth: u32) -> Result<(), XsdError> {
        let Some(base) = d.att("base").and_then(|v| d.resolve_qname(v, true)) else {
            return Ok(());
        };
        if base.is(XS, "anyType") {
            if d.local() == "extension" {
                attrs.wildcard = Some(Wildcard::any_lax());
            }
            return Ok(());
        }
        if let Some(bm) = self.model_depth(&base, depth)? {
            attrs.uses = bm.attrs.uses.clone();
            if d.local() == "extension" {
                attrs.wildcard = bm.attrs.wildcard.clone();
            }
        }
        Ok(())
    }

    /// Read `xs:attribute`, `xs:attributeGroup` and `xs:anyAttribute` children of `parent`.
    /// Uses with the same name replace inherited ones; `use="prohibited"` removes them.
    fn collect_attrs(
        &self,
        doc: usize,
        parent: Node<'_>,
        tns: &str,
        attrs: &mut AttrUses,
        restriction: bool,
        depth: u32,
    ) -> Result<(), XsdError> {
        if depth > 48 {
            return Ok(());
        }
        let mut own_wildcard: Option<Wildcard> = None;
        for c in parent.elements() {
            if c.ns() != XS {
                continue;
            }
            match c.local() {
                "attribute" => {
                    let use_ = c.att("use").map(str::trim).unwrap_or("optional");
                    let (name, ty, mut fixed) = if let Some(r) = c.att("ref") {
                        let q = c.resolve_qname(r, true).ok_or_else(|| {
                            XsdError::new(
                                "xmlSchema:refNotFound",
                                format!("attribute ref {} not resolvable", r),
                            )
                            .at(c)
                        })?;
                        match self.attributes.get(&q) {
                            Some(decl) => {
                                let ty = match &decl.type_name {
                                    Some(t) => self.simple_type(t)?,
                                    None => Arc::new(builtin_st("anySimpleType").unwrap()),
                                };
                                (q, ty, decl.fixed.as_ref().map(|s| s.to_string()))
                            }
                            None if &*q.ns == XML_NS => {
                                (q, Arc::new(builtin_st("anySimpleType").unwrap()), None)
                            }
                            None => {
                                return Err(XsdError::new(
                                    "xmlSchema:refNotFound",
                                    format!("attribute ref {} not found", q),
                                )
                                .at(c))
                            }
                        }
                    } else {
                        let Some(local) = c.att("name") else { continue };
                        let qualified = match c.att("form").map(str::trim) {
                            Some(f) => f == "qualified",
                            None => {
                                schema_root(c)
                                    .and_then(|r| r.att("attributeFormDefault"))
                                    .map(str::trim)
                                    == Some("qualified")
                            }
                        };
                        let name = QName::new(if qualified { tns } else { "" }, local.trim());
                        let ty = if let Some(t) = c.att("type") {
                            let q = c.resolve_qname(t, true).ok_or_else(|| {
                                XsdError::new(
                                    "xmlSchema:typeNotFound",
                                    format!("type {} not resolvable", t),
                                )
                                .at(c)
                            })?;
                            self.simple_type(&q)?
                        } else if let Some(st) = c.first_element_named(XS, "simpleType") {
                            self.simple_type_node(doc, st.id, depth)?
                        } else {
                            Arc::new(builtin_st("anySimpleType").unwrap())
                        };
                        (name, ty, None)
                    };
                    if let Some(f) = c.att("fixed") {
                        fixed = Some(f.to_string());
                    }
                    attrs.uses.retain(|u| u.name != name);
                    if use_ != "prohibited" {
                        attrs.uses.push(AttrUse {
                            name,
                            ty,
                            required: use_ == "required",
                            fixed,
                        });
                    }
                }
                "attributeGroup" => {
                    let Some(r) = c.att("ref") else { continue };
                    let q = c.resolve_qname(r, true).ok_or_else(|| {
                        XsdError::new(
                            "xmlSchema:refNotFound",
                            format!("attributeGroup ref {} not resolvable", r),
                        )
                        .at(c)
                    })?;
                    let Some(&(gd, gn)) = self.attribute_groups.get(&q) else {
                        return Err(XsdError::new(
                            "xmlSchema:refNotFound",
                            format!("attributeGroup ref {} not found", q),
                        )
                        .at(c));
                    };
                    let g = self.docs[gd].node(gn);
                    let gtns = target_ns(g);
                    let mut sub = AttrUses::default();
                    self.collect_attrs(gd, g, &gtns, &mut sub, false, depth + 1)?;
                    for u in sub.uses {
                        attrs.uses.retain(|x| x.name != u.name);
                        attrs.uses.push(u);
                    }
                    if let Some(w) = sub.wildcard {
                        own_wildcard = Some(match own_wildcard {
                            Some(o) => o.union(&w),
                            None => w,
                        });
                    }
                }
                "anyAttribute" => {
                    let w = Wildcard::parse(c, tns);
                    own_wildcard = Some(match own_wildcard {
                        Some(o) => o.union(&w),
                        None => w,
                    });
                }
                _ => {}
            }
        }
        if restriction {
            attrs.wildcard = own_wildcard;
        } else if let Some(w) = own_wildcard {
            attrs.wildcard = Some(match &attrs.wildcard {
                Some(o) => o.union(&w),
                None => w,
            });
        }
        Ok(())
    }

    /// Compile a particle node (`element`, `any`, `sequence`, `choice`, `all`, `group`).
    fn particle(
        &self,
        doc: usize,
        n: Node<'_>,
        tns: &str,
        depth: u32,
    ) -> Result<Option<Particle>, XsdError> {
        if depth > 64 {
            return Ok(None);
        }
        let (min, max) = occurs(n);
        if max == Some(0) {
            return Ok(None);
        }
        let term = match n.local() {
            "element" => {
                let info = if let Some(r) = n.att("ref") {
                    let q = n.resolve_qname(r, true).ok_or_else(|| {
                        XsdError::new(
                            "xmlSchema:refNotFound",
                            format!("element ref {} not resolvable", r),
                        )
                        .at(n)
                    })?;
                    ElemInfo::from_global(self, &q).ok_or_else(|| {
                        XsdError::new(
                            "xmlSchema:refNotFound",
                            format!("element ref {} not found", q),
                        )
                        .at(n)
                    })?
                } else {
                    let Some(local) = n.att("name") else {
                        return Ok(None);
                    };
                    let qualified = match n.att("form").map(str::trim) {
                        Some(f) => f == "qualified",
                        None => {
                            schema_root(n)
                                .and_then(|r| r.att("elementFormDefault"))
                                .map(str::trim)
                                == Some("qualified")
                        }
                    };
                    let name = QName::new(if qualified { tns } else { "" }, local.trim());
                    let type_name = if let Some(t) = n.att("type") {
                        Some(n.resolve_qname(t, true).ok_or_else(|| {
                            XsdError::new(
                                "xmlSchema:typeNotFound",
                                format!("type {} not resolvable", t),
                            )
                            .at(n)
                        })?)
                    } else {
                        n.elements()
                            .find(|c| {
                                c.ns() == XS && matches!(c.local(), "complexType" | "simpleType")
                            })
                            .map(|t| crate::schema::anon_name(tns, doc, t))
                    };
                    ElemInfo {
                        name,
                        type_name,
                        nillable: xs_bool(n, "nillable").unwrap_or(false),
                        is_abstract: false,
                        fixed: n.att("fixed").map(str::to_string),
                        default: n.att("default").map(str::to_string),
                        global: false,
                    }
                };
                Term::Leaf(Leaf::Elem(Arc::new(info)))
            }
            "any" => Term::Leaf(Leaf::Any(Wildcard::parse(n, tns))),
            "sequence" | "choice" | "all" => {
                let mut ps = Vec::new();
                for c in n.elements() {
                    if c.ns() == XS
                        && matches!(
                            c.local(),
                            "element" | "any" | "sequence" | "choice" | "all" | "group"
                        )
                    {
                        if let Some(p) = self.particle(doc, c, tns, depth + 1)? {
                            ps.push(p);
                        }
                    }
                }
                match n.local() {
                    "sequence" => Term::Seq(ps),
                    "choice" => Term::Choice(ps),
                    _ => Term::All(ps),
                }
            }
            "group" => {
                let Some(r) = n.att("ref") else {
                    return Ok(None);
                };
                let q = n.resolve_qname(r, true).ok_or_else(|| {
                    XsdError::new(
                        "xmlSchema:refNotFound",
                        format!("group ref {} not resolvable", r),
                    )
                    .at(n)
                })?;
                let Some(&(gd, gn)) = self.groups.get(&q) else {
                    return Err(XsdError::new(
                        "xmlSchema:refNotFound",
                        format!("group ref {} not found", q),
                    )
                    .at(n));
                };
                let g = self.docs[gd].node(gn);
                let gtns = target_ns(g);
                let Some(inner) = g
                    .elements()
                    .find(|c| c.ns() == XS && matches!(c.local(), "sequence" | "choice" | "all"))
                else {
                    return Ok(None);
                };
                let Some(p) = self.particle(gd, inner, &gtns, depth + 1)? else {
                    return Ok(None);
                };
                p.term
            }
            _ => return Ok(None),
        };
        Ok(Some(Particle { min, max, term }))
    }
}

fn matcher_for(p: &Particle) -> Matcher {
    if let Term::All(items) = &p.term {
        let leaves: Option<Vec<(Leaf, bool)>> = items
            .iter()
            .map(|c| match &c.term {
                Term::Leaf(l @ Leaf::Elem(_)) if c.max.unwrap_or(u32::MAX) <= 1 => {
                    Some((l.clone(), c.min >= 1))
                }
                _ => None,
            })
            .collect();
        if let Some(items) = leaves {
            if p.max.unwrap_or(u32::MAX) <= 1 {
                return Matcher::All {
                    items,
                    optional: p.min == 0,
                };
            }
        }
    }
    Matcher::Nfa(Nfa::build(p))
}

/// The model of `xs:anyType` (mixed, any element and attribute, lax), built once.
fn any_type_model() -> Arc<Model> {
    static ANY: std::sync::OnceLock<Arc<Model>> = std::sync::OnceLock::new();
    ANY.get_or_init(build_any_type_model).clone()
}

fn build_any_type_model() -> Arc<Model> {
    let p = Particle {
        min: 0,
        max: None,
        term: Term::Leaf(Leaf::Any(Wildcard::any_lax())),
    };
    Arc::new(Model {
        body: Body::Elements {
            mixed: true,
            matcher: Matcher::Nfa(Nfa::build(&p)),
        },
        attrs: Arc::new(AttrUses {
            uses: Vec::new(),
            wildcard: Some(Wildcard::any_lax()),
        }),
        particle: Some(p),
        mixed: true,
    })
}

// ---------------------------------------------------------------------------------------
// Instance validation
// ---------------------------------------------------------------------------------------

struct Ctx<'s> {
    set: &'s SchemaSet,
    errs: Vec<XsdError>,
}

fn err(code: &str, msg: impl Into<String>, n: Node<'_>) -> XsdError {
    XsdError::new(code, msg).at(n)
}

fn has_text(n: Node<'_>) -> bool {
    n.children().any(|c| {
        c.is_text()
            && c.text()
                .is_some_and(|t| !t.trim_matches([' ', '\t', '\n', '\r']).is_empty())
    })
}

fn leaf_matches(set: &SchemaSet, leaf: &Leaf, name: &QName) -> bool {
    match leaf {
        Leaf::Elem(info) => {
            if &info.name == name {
                return true;
            }
            info.global && set.in_substitution_group(name, &info.name)
        }
        Leaf::Any(w) => w.allows(&name.ns),
    }
}

fn leaf_label(l: &Leaf) -> String {
    match l {
        Leaf::Elem(i) => i.name.to_string(),
        Leaf::Any(_) => "any element".to_string(),
    }
}

pub(crate) fn validate_element(
    set: &SchemaSet,
    node: Node<'_>,
    decl: Option<&QName>,
) -> Vec<XsdError> {
    let mut cx = Ctx {
        set,
        errs: Vec::new(),
    };
    if !node.is_element() {
        return cx.errs;
    }
    let name = decl.cloned().unwrap_or_else(|| node.name().clone());
    match ElemInfo::from_global(set, &name) {
        Some(info) => cx.element(node, &info),
        None => cx.errs.push(err(
            "xmlSchema:elementUndeclared",
            format!("no global declaration for element {}", name),
            node,
        )),
    }
    cx.errs
}

impl Ctx<'_> {
    fn element(&mut self, node: Node<'_>, info: &ElemInfo) {
        let set = self.set;
        if info.is_abstract {
            self.errs.push(err(
                "xmlSchema:abstractElement",
                format!("element {} is abstract", info.name),
                node,
            ));
            return;
        }
        let declared = info
            .type_name
            .clone()
            .unwrap_or_else(|| QName::new(XS, "anyType"));
        let mut ty = declared.clone();
        if let Some(xt) = node.attr(XSI, "type") {
            match node.resolve_qname(xt, true) {
                Some(q) if set.types.contains_key(&q) || crate::is_builtin(&q) => {
                    if !set.derives_from(&q, &declared)
                        && !declared.is(XS, "anyType")
                        && !union_member(set, &declared, &q)
                    {
                        self.errs.push(err(
                            "xmlSchema:xsiTypeNotDerived",
                            format!("xsi:type {} does not derive from {}", q, declared),
                            node,
                        ));
                        return;
                    }
                    ty = q;
                }
                _ => {
                    self.errs.push(err(
                        "xmlSchema:typeNotFound",
                        format!("xsi:type {} is not a known type", xt),
                        node,
                    ));
                    return;
                }
            }
        }
        if set.types.get(&ty).is_some_and(|t| t.is_abstract) {
            self.errs.push(err(
                "xmlSchema:abstractType",
                format!("type {} of element {} is abstract", ty, node.name()),
                node,
            ));
            return;
        }
        let nil = match node.attr(XSI, "nil").map(str::trim) {
            None => false,
            Some("true") | Some("1") => true,
            Some("false") | Some("0") => false,
            Some(v) => {
                self.errs.push(err(
                    "xmlSchema:valueError",
                    format!("xsi:nil value '{}' is not a boolean", v),
                    node,
                ));
                false
            }
        };
        let model = match set.model(&ty) {
            Ok(m) => m,
            Err(e) => {
                self.errs.push(e.at(node));
                return;
            }
        };
        if nil {
            if !info.nillable {
                self.errs.push(err(
                    "xmlSchema:nilNonNillableElement",
                    format!("element {} is not nillable", node.name()),
                    node,
                ));
            } else if node.elements().next().is_some() || has_text(node) {
                self.errs.push(err(
                    "xmlSchema:nilElementHasContent",
                    format!("nil element {} has content", node.name()),
                    node,
                ));
            } else if info.fixed.is_some() {
                self.errs.push(err(
                    "xmlSchema:nilElementHasContent",
                    format!("nil element {} has a fixed value", node.name()),
                    node,
                ));
            }
        }
        let Some(model) = model else {
            // simple type
            self.attributes(node, &AttrUses::default());
            if nil {
                return;
            }
            if let Some(c) = node.elements().next() {
                self.errs.push(err(
                    "xmlSchema:elementUnexpected",
                    format!(
                        "element {} has simple type; child {} not allowed",
                        node.name(),
                        c.name()
                    ),
                    c,
                ));
                return;
            }
            match set.simple_type(&ty) {
                Ok(st) => self.simple_value(node, &st, info),
                Err(e) => self.errs.push(e.at(node)),
            }
            return;
        };
        self.attributes(node, &model.attrs);
        if nil {
            return;
        }
        match &model.body {
            Body::Empty => {
                if let Some(c) = node.elements().next() {
                    self.errs.push(err(
                        "xmlSchema:elementUnexpected",
                        format!(
                            "element {} must be empty; child {} not allowed",
                            node.name(),
                            c.name()
                        ),
                        c,
                    ));
                } else if has_text(node) {
                    self.errs.push(err(
                        "xmlSchema:elementUnexpected",
                        format!("element {} must be empty; text not allowed", node.name()),
                        node,
                    ));
                }
            }
            Body::Simple(st) => {
                if let Some(c) = node.elements().next() {
                    self.errs.push(err(
                        "xmlSchema:elementUnexpected",
                        format!(
                            "element {} has simple content; child {} not allowed",
                            node.name(),
                            c.name()
                        ),
                        c,
                    ));
                    return;
                }
                self.simple_value(node, st, info);
            }
            Body::Elements { mixed, matcher } => {
                if !*mixed && has_text(node) {
                    self.errs.push(err(
                        "xmlSchema:elementUnexpected",
                        format!(
                            "element {} has element-only content; text not allowed",
                            node.name()
                        ),
                        node,
                    ));
                }
                if *mixed {
                    if let Some(f) = &info.fixed {
                        if node.elements().next().is_none()
                            && node.string_value() != *f
                            && !node.string_value().is_empty()
                        {
                            self.errs.push(err(
                                "xmlSchema:valueError",
                                format!(
                                    "element {} must have the fixed value '{}'",
                                    node.name(),
                                    f
                                ),
                                node,
                            ));
                        }
                    }
                }
                self.children(node, matcher);
            }
        }
    }

    fn simple_value(&mut self, node: Node<'_>, st: &St, info: &ElemInfo) {
        let mut text = node.string_value();
        if text.is_empty() {
            if let Some(d) = info.default.as_ref().or(info.fixed.as_ref()) {
                text = d.clone();
            }
        }
        match validate_st(st, &text, Some(node), true) {
            Some(v) => {
                if let Some(f) = &info.fixed {
                    let ok = validate_st(st, f, Some(node), false).is_some_and(|fv| veq(&v, &fv));
                    if !ok {
                        self.errs.push(err(
                            "xmlSchema:valueError",
                            format!("element {} must have the fixed value '{}'", node.name(), f),
                            node,
                        ));
                    }
                }
            }
            None => {
                let ty = info
                    .type_name
                    .clone()
                    .unwrap_or_else(|| QName::new(XS, "anySimpleType"));
                self.errs.push(crate::simple::verr(&ty, &text).at(node));
            }
        }
    }

    fn attributes(&mut self, node: Node<'_>, uses: &AttrUses) {
        let set = self.set;
        let mut seen: HashSet<usize> = HashSet::new();
        for a in node.attributes() {
            if &*a.name.ns == XSI {
                continue;
            }
            if let Some(i) = uses.uses.iter().position(|u| u.name == a.name) {
                seen.insert(i);
                let u = &uses.uses[i];
                match validate_st(&u.ty, &a.value, Some(node), true) {
                    Some(v) => {
                        if let Some(f) = &u.fixed {
                            if !validate_st(&u.ty, f, Some(node), false)
                                .is_some_and(|fv| veq(&v, &fv))
                            {
                                self.errs.push(err(
                                    "xmlSchema:valueError",
                                    format!(
                                        "attribute {} must have the fixed value '{}'",
                                        a.name, f
                                    ),
                                    node,
                                ));
                            }
                        }
                    }
                    None => self.errs.push(err(
                        "xmlSchema:valueError",
                        format!("attribute {}='{}' is not valid", a.name, a.value),
                        node,
                    )),
                }
                continue;
            }
            match &uses.wildcard {
                Some(w) if w.allows(&a.name.ns) => {
                    if w.process == Process::Skip {
                        continue;
                    }
                    match set.attributes.get(&a.name) {
                        Some(decl) => {
                            if let Some(t) = &decl.type_name {
                                if set.validate_simple(t, &a.value, Some(node)).is_err() {
                                    self.errs.push(err(
                                        "xmlSchema:valueError",
                                        format!("attribute {}='{}' is not valid", a.name, a.value),
                                        node,
                                    ));
                                }
                            }
                        }
                        None => {
                            if w.process == Process::Strict && &*a.name.ns != XML_NS {
                                self.errs.push(err(
                                    "xmlSchema:attributesExtraneous",
                                    format!("attribute {} is not declared", a.name),
                                    node,
                                ));
                            }
                        }
                    }
                }
                _ => {
                    self.errs.push(err(
                        "xmlSchema:attributesExtraneous",
                        format!("attribute {} is not allowed on {}", a.name, node.name()),
                        node,
                    ));
                }
            }
        }
        for (i, u) in uses.uses.iter().enumerate() {
            if u.required && !seen.contains(&i) {
                self.errs.push(err(
                    "xmlSchema:attributesRequired",
                    format!("attribute {} is required on {}", u.name, node.name()),
                    node,
                ));
            }
        }
    }

    fn child(&mut self, c: Node<'_>, leaf: &Leaf) {
        let set = self.set;
        match leaf {
            Leaf::Elem(info) => {
                if c.name() != &info.name {
                    // substitution group member: validate against its own declaration
                    match ElemInfo::from_global(set, c.name()) {
                        Some(sub) => self.element(c, &sub),
                        None => self.errs.push(err(
                            "xmlSchema:elementUndeclared",
                            format!("no declaration for {}", c.name()),
                            c,
                        )),
                    }
                } else {
                    self.element(c, info);
                }
            }
            Leaf::Any(w) => match w.process {
                Process::Skip => {}
                Process::Lax | Process::Strict => match ElemInfo::from_global(set, c.name()) {
                    Some(info) => self.element(c, &info),
                    None => {
                        if c.attr(XSI, "type").is_some() {
                            let info = ElemInfo {
                                name: c.name().clone(),
                                type_name: None,
                                nillable: true,
                                is_abstract: false,
                                fixed: None,
                                default: None,
                                global: false,
                            };
                            self.element(c, &info);
                        } else if w.process == Process::Strict {
                            self.errs.push(err(
                                "xmlSchema:elementUndeclared",
                                format!("no declaration for {} (strict wildcard)", c.name()),
                                c,
                            ));
                        } else {
                            // lax: assess the children laxly
                            for gc in c.elements() {
                                self.child(gc, leaf);
                            }
                        }
                    }
                },
            },
        }
    }

    fn children(&mut self, node: Node<'_>, matcher: &Matcher) {
        let set = self.set;
        match matcher {
            Matcher::Nfa(nfa) => {
                let mut cur = vec![false; nfa.eps.len()];
                cur[nfa.start] = true;
                nfa.closure(&mut cur);
                for c in node.elements() {
                    let name = c.name();
                    let mut next = vec![false; nfa.eps.len()];
                    let mut chosen: Option<&Leaf> = None;
                    let mut any = false;
                    for (s, on) in cur.iter().enumerate() {
                        if !on {
                            continue;
                        }
                        for &(li, t) in &nfa.edges[s] {
                            let leaf = &nfa.leaves[li];
                            if leaf_matches(set, leaf, name) {
                                any = true;
                                next[t] = true;
                                match (chosen, leaf) {
                                    (None, _) | (Some(Leaf::Any(_)), Leaf::Elem(_)) => {
                                        chosen = Some(leaf)
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    if !any {
                        let expected = expected_names(nfa, &cur);
                        self.errs.push(err(
                            "xmlSchema:elementUnexpected",
                            format!(
                                "element {} not allowed here in {}{}",
                                name,
                                node.name(),
                                if expected.is_empty() {
                                    String::new()
                                } else {
                                    format!("; expected {}", expected)
                                }
                            ),
                            c,
                        ));
                        return;
                    }
                    nfa.closure(&mut next);
                    cur = next;
                    if let Some(l) = chosen {
                        self.child(c, l);
                    }
                }
                if !cur[nfa.accept] {
                    let expected = expected_names(nfa, &cur);
                    self.errs.push(err(
                        "xmlSchema:missingParticlesError",
                        format!(
                            "content of {} is incomplete; expected {}",
                            node.name(),
                            expected
                        ),
                        node,
                    ));
                }
            }
            Matcher::All { items, optional } => {
                let mut seen = vec![false; items.len()];
                let mut count = 0;
                for c in node.elements() {
                    count += 1;
                    let pos = items
                        .iter()
                        .enumerate()
                        .position(|(i, (l, _))| !seen[i] && leaf_matches(set, l, c.name()));
                    match pos {
                        Some(i) => {
                            seen[i] = true;
                            self.child(c, &items[i].0);
                        }
                        None => {
                            self.errs.push(err(
                                "xmlSchema:elementUnexpected",
                                format!("element {} not allowed here in {}", c.name(), node.name()),
                                c,
                            ));
                            return;
                        }
                    }
                }
                if count == 0 && *optional {
                    return;
                }
                let missing: Vec<String> = items
                    .iter()
                    .enumerate()
                    .filter(|(i, (_, req))| *req && !seen[*i])
                    .map(|(_, (l, _))| leaf_label(l))
                    .collect();
                if !missing.is_empty() {
                    self.errs.push(err(
                        "xmlSchema:missingParticlesError",
                        format!(
                            "content of {} is incomplete; missing {}",
                            node.name(),
                            missing.join(", ")
                        ),
                        node,
                    ));
                }
            }
        }
    }
}

fn expected_names(nfa: &Nfa, cur: &[bool]) -> String {
    let mut names: Vec<String> = Vec::new();
    for (s, on) in cur.iter().enumerate() {
        if *on {
            for &(li, _) in &nfa.edges[s] {
                let l = leaf_label(&nfa.leaves[li]);
                if !names.contains(&l) {
                    names.push(l);
                }
            }
        }
    }
    names.join(", ")
}

/// Is `member` one of the member types of the union type `union`?
fn union_member(set: &SchemaSet, union: &QName, member: &QName) -> bool {
    let Some(td) = set.types.get(union) else {
        return false;
    };
    if td.derivation != crate::Derivation::Union {
        return false;
    }
    let n = set.docs[td.doc].node(td.node);
    let Some(u) = n.first_element_named(XS, "union") else {
        return false;
    };
    u.att("memberTypes").is_some_and(|m| {
        m.split_whitespace()
            .filter_map(|t| u.resolve_qname(t, true))
            .any(|q| set.derives_from(member, &q))
    })
}
