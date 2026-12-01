//! crossfoot-taxonomy: browse, search and compare XBRL taxonomies (a loaded [`Dts`]).
//!
//! * [`Taxonomy`] indexes a DTS once (labels, references, relationships in/out, namespace
//!   prefixes) and answers: [`Taxonomy::search`] (name / label / reference text, ranked),
//!   [`Taxonomy::concept`] (every attribute, labels by role and language, references,
//!   relationships in and out by arcrole), [`Taxonomy::roles`] and [`Taxonomy::tree`]
//!   (presentation, calculation and definition trees, the dimensional DRS followed through
//!   `xbrldt:targetRole`).
//! * [`diff::diff`] compares two taxonomy versions: concepts added/removed/changed (type,
//!   period type, balance, abstract, substitution group, labels per language, references),
//!   relationship changes per network (added, removed, moved, weight/order/preferred label
//!   changes) and roles added/removed; [`diff::to_text`], [`diff::to_html`] and serde JSON.
//!
//! Public API: `Taxonomy`, `TreeKind`, `SearchHit`, `ConceptDetail`, `LabelInfo`,
//! `ReferenceInfo`, `RelInfo`, `RoleInfo`, `Tree`, `TreeNode`, module `diff`.

pub mod diff;
mod html;

use std::collections::{HashMap, HashSet};

use crossfoot_core::{arcrole, ns, role, Concept, ConceptKind, Dts, Endpoint, QName, RelId};
use serde::Serialize;

pub const DEFINITION_LINK: &str = "definitionLink";

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct LabelInfo {
    pub role: String,
    pub lang: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReferenceInfo {
    pub role: String,
    /// (part local name, value) in document order.
    pub parts: Vec<(String, String)>,
}

impl ReferenceInfo {
    /// The one-liner without the parts that change with every release of a taxonomy while the
    /// citation stays the same (`URI`, `URIDate`, `IssueDate`).
    pub fn citation(&self) -> String {
        self.parts
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "URI" | "URIDate" | "IssueDate"))
            .map(|(k, v)| format!("{}: {}", k, v))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// `Name: IAS 1; Paragraph: 54` style one-liner.
    pub fn one_line(&self) -> String {
        self.parts
            .iter()
            .map(|(k, v)| format!("{}: {}", k, v))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RelInfo {
    pub arcrole: String,
    pub link_role: String,
    pub role_definition: Option<String>,
    pub from: String,
    pub to: String,
    /// Label of the other end (the target for outgoing, the source for incoming).
    pub other_label: Option<String>,
    pub order: f64,
    pub weight: Option<f64>,
    pub preferred_label: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConceptDetail {
    pub name: String,
    pub namespace: String,
    pub local_name: String,
    pub id: Option<String>,
    pub label: Option<String>,
    pub kind: String,
    pub type_name: Option<String>,
    pub substitution_group: Option<String>,
    pub period_type: Option<String>,
    pub balance: Option<String>,
    pub is_abstract: bool,
    pub nillable: bool,
    pub typed_domain: Option<String>,
    pub schema: String,
    /// Every attribute of the element declaration.
    pub attributes: Vec<(String, String)>,
    pub labels: Vec<LabelInfo>,
    pub references: Vec<ReferenceInfo>,
    pub outgoing: Vec<RelInfo>,
    pub incoming: Vec<RelInfo>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchHit {
    pub name: String,
    pub label: Option<String>,
    pub score: u32,
    /// What matched best: `name`, `label`, `reference` or `documentation`.
    pub matched: &'static str,
    pub period_type: Option<String>,
    pub balance: Option<String>,
    pub is_abstract: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoleInfo {
    pub uri: String,
    pub definition: Option<String>,
    pub used_on: Vec<String>,
    /// Relationship counts by network kind.
    pub presentation: usize,
    pub calculation: usize,
    pub definition_rels: usize,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
pub enum TreeKind {
    Presentation,
    Calculation,
    Definition,
}

impl TreeKind {
    pub fn parse(s: &str) -> Option<TreeKind> {
        match s.to_ascii_lowercase().as_str() {
            "presentation" | "pre" | "p" => Some(TreeKind::Presentation),
            "calculation" | "cal" | "calc" | "c" => Some(TreeKind::Calculation),
            "definition" | "def" | "d" | "dimensions" | "drs" => Some(TreeKind::Definition),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            TreeKind::Presentation => "presentation",
            TreeKind::Calculation => "calculation",
            TreeKind::Definition => "definition",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TreeNode {
    pub name: String,
    pub label: Option<String>,
    /// Arcrole of the relationship to this node (short form: `parent-child`, `domain-member`).
    pub arcrole: Option<String>,
    pub order: Option<f64>,
    pub weight: Option<f64>,
    pub preferred_label: Option<String>,
    pub is_abstract: bool,
    /// The node repeats an ancestor (cycle); children are not expanded.
    pub cycle: bool,
    pub children: Vec<TreeNode>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Tree {
    pub kind: TreeKind,
    pub role: String,
    pub definition: Option<String>,
    pub roots: Vec<TreeNode>,
}

impl Tree {
    /// Indented text rendering.
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "{} — {}\n",
            self.definition.as_deref().unwrap_or(&self.role),
            self.kind.name()
        );
        fn walk(n: &TreeNode, depth: usize, out: &mut String) {
            out.push_str(&"  ".repeat(depth + 1));
            if let Some(w) = n.weight {
                out.push_str(if w < 0.0 { "- " } else { "+ " });
            }
            out.push_str(n.label.as_deref().unwrap_or(&n.name));
            out.push_str(&format!("  [{}]", n.name));
            if let Some(a) = &n.arcrole {
                if a != "parent-child" && a != "summation-item" {
                    out.push_str(&format!(" ({})", a));
                }
            }
            if n.cycle {
                out.push_str(" (cycle)");
            }
            out.push('\n');
            for c in &n.children {
                walk(c, depth + 1, out);
            }
        }
        for r in &self.roots {
            walk(r, 0, &mut out);
        }
        out
    }
}

/// An indexed taxonomy.
pub struct Taxonomy<'a> {
    pub dts: &'a Dts,
    prefixes: HashMap<String, String>,
    labels: HashMap<QName, Vec<LabelInfo>>,
    references: HashMap<QName, Vec<ReferenceInfo>>,
    out_rels: HashMap<QName, Vec<RelId>>,
    in_rels: HashMap<QName, Vec<RelId>>,
    search_index: Vec<SearchEntry>,
}

struct SearchEntry {
    qname: QName,
    local: String,
    words: Vec<String>,
    labels: Vec<String>,
    refs: String,
    ref_tokens: HashSet<String>,
    docs: String,
}

/// Split `ProfitLossBeforeTax` into `profit loss before tax`.
fn camel_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let boundary = c.is_uppercase()
            && !cur.is_empty()
            && (chars[i - 1].is_lowercase()
                || chars.get(i + 1).map(|n| n.is_lowercase()).unwrap_or(false));
        if boundary || !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(cur.to_lowercase());
                cur.clear();
            }
            if !c.is_alphanumeric() {
                continue;
            }
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur.to_lowercase());
    }
    out
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

/// Calculation 1.1 summation-item arcrole (IFRS from 2024, ESEF).
pub const CALC11_SUMMATION_ITEM: &str = "https://xbrl.org/2023/arcrole/summation-item";

/// XBRL 2.1 or Calculation 1.1 summation-item.
pub fn is_summation(a: &str) -> bool {
    a == arcrole::SUMMATION_ITEM || a == CALC11_SUMMATION_ITEM
}

pub fn short_arcrole(a: &str) -> String {
    a.rsplit('/').next().unwrap_or(a).to_string()
}

pub fn short_role(r: &str) -> String {
    r.rsplit('/').next().unwrap_or(r).to_string()
}

fn kind_name(k: ConceptKind) -> &'static str {
    match k {
        ConceptKind::Item => "item",
        ConceptKind::Tuple => "tuple",
        ConceptKind::Hypercube => "hypercube",
        ConceptKind::Dimension => "dimension",
        ConceptKind::Other => "element",
    }
}

fn decimal_f64(d: &crossfoot_core::Decimal) -> f64 {
    d.to_string().parse().unwrap_or(0.0)
}

impl<'a> Taxonomy<'a> {
    pub fn new(dts: &'a Dts) -> Taxonomy<'a> {
        // namespace prefixes declared by the schemas for their target namespace
        let mut prefixes: HashMap<String, String> = HashMap::new();
        for d in &dts.documents {
            let (Some(tns), Some(root)) = (&d.target_namespace, d.doc.document_element()) else {
                continue;
            };
            if tns.is_empty() || prefixes.contains_key(&**tns) {
                continue;
            }
            if let Some((p, _)) = root
                .ns_decls()
                .iter()
                .find(|(p, u)| **u == **tns && !p.is_empty())
            {
                prefixes.insert(tns.to_string(), p.to_string());
            }
        }
        let mut labels: HashMap<QName, Vec<LabelInfo>> = HashMap::new();
        let mut references: HashMap<QName, Vec<ReferenceInfo>> = HashMap::new();
        let mut out_rels: HashMap<QName, Vec<RelId>> = HashMap::new();
        let mut in_rels: HashMap<QName, Vec<RelId>> = HashMap::new();
        for (k, rels) in &dts.networks {
            let ar = &*k.arcrole;
            let is_label = ar == arcrole::CONCEPT_LABEL || ar == arcrole::ELEMENT_LABEL;
            let is_ref = ar == arcrole::CONCEPT_REFERENCE || ar == arcrole::ELEMENT_REFERENCE;
            for &id in rels {
                let r = dts.rel(id);
                let Endpoint::Concept(from) = &r.from else {
                    continue;
                };
                match &r.to {
                    Endpoint::Resource(rid) if is_label => {
                        let res = dts.resource(*rid);
                        labels.entry(from.clone()).or_default().push(LabelInfo {
                            role: res.role.as_deref().unwrap_or(role::LABEL).to_string(),
                            lang: res.lang.as_deref().unwrap_or("").to_string(),
                            text: dts
                                .resource_node(*rid)
                                .string_value()
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" "),
                        });
                    }
                    Endpoint::Resource(rid) if is_ref => {
                        let res = dts.resource(*rid);
                        let parts = dts
                            .resource_node(*rid)
                            .elements()
                            .map(|p| (p.local().to_string(), p.string_value().trim().to_string()))
                            .collect();
                        references
                            .entry(from.clone())
                            .or_default()
                            .push(ReferenceInfo {
                                role: res.role.as_deref().unwrap_or(role::REFERENCE).to_string(),
                                parts,
                            });
                    }
                    Endpoint::Concept(to) => {
                        out_rels.entry(from.clone()).or_default().push(id);
                        in_rels.entry(to.clone()).or_default().push(id);
                    }
                    _ => {}
                }
            }
        }
        for v in labels.values_mut() {
            v.sort();
            v.dedup();
        }
        for v in references.values_mut() {
            v.sort();
            v.dedup();
        }
        let mut t = Taxonomy {
            dts,
            prefixes,
            labels,
            references,
            out_rels,
            in_rels,
            search_index: Vec::new(),
        };
        t.search_index = dts
            .concepts
            .values()
            .filter(|c| c.kind != ConceptKind::Other)
            .map(|c| {
                let labels: Vec<String> = t
                    .labels
                    .get(&c.qname)
                    .map(|v| {
                        v.iter()
                            .filter(|l| l.role != role::DOCUMENTATION)
                            .map(|l| l.text.to_lowercase())
                            .collect()
                    })
                    .unwrap_or_default();
                let docs = t
                    .labels
                    .get(&c.qname)
                    .map(|v| {
                        v.iter()
                            .filter(|l| l.role == role::DOCUMENTATION)
                            .map(|l| l.text.to_lowercase())
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                let refs = t
                    .references
                    .get(&c.qname)
                    .map(|v| {
                        v.iter()
                            .map(|r| r.one_line().to_lowercase())
                            .collect::<Vec<_>>()
                            .join(" | ")
                    })
                    .unwrap_or_default();
                SearchEntry {
                    qname: c.qname.clone(),
                    local: c.qname.local.to_lowercase(),
                    words: camel_words(&c.qname.local),
                    labels,
                    ref_tokens: tokens(&refs).into_iter().collect(),
                    refs,
                    docs,
                }
            })
            .collect();
        t
    }

    /// `prefix:local` for a QName (Clark notation when the namespace has no known prefix).
    pub fn prefixed(&self, q: &QName) -> String {
        match self.prefixes.get(&*q.ns) {
            Some(p) => format!("{}:{}", p, q.local),
            None if !q.prefix.is_empty() => format!("{}:{}", q.prefix, q.local),
            None => q.clark(),
        }
    }

    /// Resolve `prefix:local`, `{ns}local` or a bare local name (first match) to a concept.
    pub fn resolve_name(&self, name: &str) -> Option<QName> {
        let name = name.trim();
        if name.starts_with('{') {
            let q = QName::from_clark(name);
            return self.dts.concepts.contains_key(&q).then_some(q);
        }
        if let Some((p, l)) = name.split_once(':') {
            for (ns_, pp) in &self.prefixes {
                if pp == p {
                    let q = QName::new(ns_, l);
                    if self.dts.concepts.contains_key(&q) {
                        return Some(q);
                    }
                }
            }
            return None;
        }
        self.dts
            .concepts
            .keys()
            .find(|q| &*q.local == name)
            .cloned()
            .or_else(|| {
                let l = name.to_lowercase();
                self.dts
                    .concepts
                    .keys()
                    .find(|q| q.local.to_lowercase() == l)
                    .cloned()
            })
    }

    /// All labels of a concept (sorted by role, language).
    pub fn labels(&self, q: &QName) -> &[LabelInfo] {
        self.labels.get(q).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn references(&self, q: &QName) -> &[ReferenceInfo] {
        self.references.get(q).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// The label with this role (standard label when `None`) in the best matching language.
    pub fn label(&self, q: &QName, role_: Option<&str>, lang: Option<&str>) -> Option<String> {
        let role_ = role_.unwrap_or(role::LABEL);
        let lang = lang.unwrap_or("en");
        let mut best: Option<(u8, &LabelInfo)> = None;
        for l in self.labels(q).iter().filter(|l| l.role == role_) {
            let s = if l.lang.eq_ignore_ascii_case(lang) {
                3
            } else if l.lang.split('-').next() == lang.split('-').next() {
                2
            } else {
                1
            };
            if best.map(|b| s > b.0).unwrap_or(true) {
                best = Some((s, l));
            }
        }
        best.map(|b| b.1.text.clone()).or_else(|| {
            (role_ != role::LABEL)
                .then(|| self.label(q, None, Some(lang)))
                .flatten()
        })
    }

    /// Ranked concept search over names, labels (any language), references and documentation.
    pub fn search(&self, query: &str, limit: usize, lang: Option<&str>) -> Vec<SearchHit> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return vec![];
        }
        let qt = tokens(&q);
        let q_nospace: String = qt.concat();
        let mut hits: Vec<(u32, &'static str, &SearchEntry)> = Vec::new();
        for e in &self.search_index {
            let mut best: (u32, &'static str) = (0, "");
            fn bump(best: &mut (u32, &'static str), s: u32, m: &'static str) {
                if s > best.0 {
                    *best = (s, m);
                }
            }
            macro_rules! take {
                ($s:expr, $m:expr) => {
                    bump(&mut best, $s, $m)
                };
            }
            if e.local == q || e.local == q_nospace {
                take!(1000, "name");
            } else if e.local.starts_with(&q_nospace) && !q_nospace.is_empty() {
                take!(700 - (e.local.len().min(200) as u32), "name");
            } else if !qt.is_empty()
                && qt
                    .iter()
                    .all(|t| e.words.iter().any(|w| w.starts_with(t.as_str())))
            {
                let extra = e.words.len().saturating_sub(qt.len()) as u32;
                take!(600u32.saturating_sub(extra * 10), "name");
            } else if e.local.contains(&q_nospace) && !q_nospace.is_empty() {
                take!(400, "name");
            }
            for l in &e.labels {
                if *l == q {
                    take!(950, "label");
                } else if l.starts_with(&q) {
                    take!(800 - (l.len().min(200) as u32), "label");
                } else if !qt.is_empty() {
                    let lt = tokens(l);
                    if qt
                        .iter()
                        .all(|t| lt.iter().any(|w| w.starts_with(t.as_str())))
                    {
                        let extra = lt.len().saturating_sub(qt.len()) as u32;
                        take!(650u32.saturating_sub(extra * 8).max(300), "label");
                    }
                }
            }
            if best.0 == 0
                && !e.refs.is_empty()
                && (e.refs.contains(&q)
                    || (!qt.is_empty() && qt.iter().all(|t| e.ref_tokens.contains(t))))
            {
                take!(250, "reference");
            }
            if best.0 == 0 && !e.docs.is_empty() && qt.iter().all(|t| e.docs.contains(t.as_str())) {
                take!(150, "documentation");
            }
            if best.0 > 0 {
                hits.push((best.0, best.1, e));
            }
        }
        hits.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(a.2.local.len().cmp(&b.2.local.len()))
                .then(a.2.local.cmp(&b.2.local))
        });
        hits.truncate(limit.max(1));
        hits.into_iter()
            .map(|(score, matched, e)| {
                let c = &self.dts.concepts[&e.qname];
                SearchHit {
                    name: self.prefixed(&e.qname),
                    label: self.label(&e.qname, None, lang),
                    score,
                    matched,
                    period_type: c.period_type.map(|p| format!("{:?}", p).to_lowercase()),
                    balance: c.balance.map(|b| format!("{:?}", b).to_lowercase()),
                    is_abstract: c.is_abstract,
                }
            })
            .collect()
    }

    fn role_definition(&self, uri: &str) -> Option<String> {
        self.dts
            .role_types
            .get(uri)
            .and_then(|v| v.iter().find_map(|r| r.definition.clone()))
    }

    fn rel_info(&self, id: RelId, outgoing: bool, lang: Option<&str>) -> RelInfo {
        let r = self.dts.rel(id);
        let name = |e: &Endpoint| match e {
            Endpoint::Concept(q) => self.prefixed(q),
            _ => String::new(),
        };
        let other = if outgoing { &r.to } else { &r.from };
        RelInfo {
            arcrole: r.arcrole.to_string(),
            link_role: r.link_role.to_string(),
            role_definition: self.role_definition(&r.link_role),
            from: name(&r.from),
            to: name(&r.to),
            other_label: match other {
                Endpoint::Concept(q) => self.label(q, None, lang),
                _ => None,
            },
            order: decimal_f64(&r.order),
            weight: r.weight.as_ref().map(decimal_f64),
            preferred_label: r.preferred_label.as_deref().map(String::from),
        }
    }

    /// Everything about one concept.
    pub fn concept(&self, q: &QName, lang: Option<&str>) -> Option<ConceptDetail> {
        let c: &Concept = self.dts.concepts.get(q)?;
        let qn = |x: &Option<QName>| x.as_ref().map(|x| self.prefixed(x));
        let mut outgoing: Vec<RelInfo> = self
            .out_rels
            .get(q)
            .map(|v| v.iter().map(|&id| self.rel_info(id, true, lang)).collect())
            .unwrap_or_default();
        let mut incoming: Vec<RelInfo> = self
            .in_rels
            .get(q)
            .map(|v| v.iter().map(|&id| self.rel_info(id, false, lang)).collect())
            .unwrap_or_default();
        let key = |r: &RelInfo| {
            (
                r.arcrole.clone(),
                r.link_role.clone(),
                (r.order * 1000.0) as i64,
            )
        };
        outgoing.sort_by_key(key);
        incoming.sort_by_key(key);
        Some(ConceptDetail {
            name: self.prefixed(q),
            namespace: q.ns.to_string(),
            local_name: q.local.to_string(),
            id: c.id.as_deref().map(String::from),
            label: self.label(q, None, lang),
            kind: kind_name(c.kind).into(),
            type_name: qn(&c.type_name),
            substitution_group: qn(&c.substitution_group),
            period_type: c.period_type.map(|p| format!("{:?}", p).to_lowercase()),
            balance: c.balance.map(|b| format!("{:?}", b).to_lowercase()),
            is_abstract: c.is_abstract,
            nillable: c.nillable,
            typed_domain: qn(&c.typed_domain),
            schema: self.dts.doc(c.doc).uri.to_string(),
            attributes: c
                .attrs
                .iter()
                .map(|(k, v)| {
                    let n = if k.ns.is_empty() {
                        k.local.to_string()
                    } else if &*k.ns == ns::XBRLI {
                        format!("xbrli:{}", k.local)
                    } else if &*k.ns == ns::XBRLDT {
                        format!("xbrldt:{}", k.local)
                    } else {
                        k.clark()
                    };
                    (n, v.to_string())
                })
                .collect(),
            labels: self.labels(q).to_vec(),
            references: self.references(q).to_vec(),
            outgoing,
            incoming,
        })
    }

    /// Role types with the number of relationships each network kind has in them.
    pub fn roles(&self) -> Vec<RoleInfo> {
        let mut counts: HashMap<&str, (usize, usize, usize)> = HashMap::new();
        for (k, v) in &self.dts.networks {
            let e = counts.entry(&k.link_role).or_default();
            match &*k.link_name.local {
                "presentationLink" => e.0 += v.len(),
                "calculationLink" => e.1 += v.len(),
                DEFINITION_LINK => e.2 += v.len(),
                _ => {}
            }
        }
        let mut out: Vec<RoleInfo> = self
            .dts
            .role_types
            .iter()
            .map(|(uri, v)| {
                let c = counts.get(&**uri).copied().unwrap_or_default();
                RoleInfo {
                    uri: uri.to_string(),
                    definition: v.iter().find_map(|r| r.definition.clone()),
                    used_on: v
                        .iter()
                        .flat_map(|r| r.used_on.iter().map(|q| q.local.to_string()))
                        .collect::<HashSet<_>>()
                        .into_iter()
                        .collect(),
                    presentation: c.0,
                    calculation: c.1,
                    definition_rels: c.2,
                }
            })
            .collect();
        if let Some(c) = counts.get(role::LINK) {
            out.push(RoleInfo {
                uri: role::LINK.into(),
                definition: Some("Default link role".into()),
                used_on: vec![],
                presentation: c.0,
                calculation: c.1,
                definition_rels: c.2,
            });
        }
        out.sort_by(|a, b| a.definition.cmp(&b.definition).then(a.uri.cmp(&b.uri)));
        out
    }

    /// Find a role by URI, URI suffix or definition text (case-insensitive substring).
    pub fn find_role(&self, s: &str) -> Option<String> {
        let roles = self.roles();
        if let Some(r) = roles.iter().find(|r| r.uri == s) {
            return Some(r.uri.clone());
        }
        if let Some(r) = roles.iter().find(|r| r.uri.ends_with(s)) {
            return Some(r.uri.clone());
        }
        let l = s.to_lowercase();
        roles
            .iter()
            .find(|r| {
                r.definition
                    .as_deref()
                    .map(|d| d.to_lowercase().contains(&l))
                    .unwrap_or(false)
            })
            .map(|r| r.uri.clone())
    }

    /// Effective relationships of a tree kind in a link role, from one concept, by order.
    fn children(&self, kind: TreeKind, lr: &str, from: &QName, after: Option<&str>) -> Vec<RelId> {
        let mut v: Vec<RelId> = Vec::new();
        let Some(out) = self.out_rels.get(from) else {
            return v;
        };
        for &id in out {
            let r = self.dts.rel(id);
            if *r.link_role != *lr {
                continue;
            }
            let ok = match kind {
                TreeKind::Presentation => &*r.arcrole == arcrole::PARENT_CHILD,
                TreeKind::Calculation => is_summation(&r.arcrole),
                TreeKind::Definition => {
                    &*r.link_name.local == DEFINITION_LINK && drs_allows(after, &r.arcrole)
                }
            };
            if ok {
                v.push(id);
            }
        }
        v.sort_by(|a, b| {
            self.dts
                .rel(*a)
                .order
                .partial_cmp(&self.dts.rel(*b).order)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        v
    }

    /// The tree of one network kind in a link role.
    pub fn tree(&self, kind: TreeKind, lr: &str, lang: Option<&str>) -> Tree {
        let mut froms: Vec<QName> = Vec::new();
        let mut tos: HashSet<QName> = HashSet::new();
        for (k, v) in &self.dts.networks {
            if *k.link_role != *lr {
                continue;
            }
            let ok = match kind {
                TreeKind::Presentation => &*k.arcrole == arcrole::PARENT_CHILD,
                TreeKind::Calculation => is_summation(&k.arcrole),
                TreeKind::Definition => &*k.link_name.local == DEFINITION_LINK,
            };
            if !ok {
                continue;
            }
            for &id in v {
                let r = self.dts.rel(id);
                if let (Endpoint::Concept(a), Endpoint::Concept(b)) = (&r.from, &r.to) {
                    if !froms.contains(a) {
                        froms.push(a.clone());
                    }
                    tos.insert(b.clone());
                }
            }
        }
        let roots: Vec<QName> = froms.into_iter().filter(|q| !tos.contains(q)).collect();
        let mut path = Vec::new();
        let roots = roots
            .iter()
            .map(|q| self.node(kind, lr, q, None, &mut path, lang))
            .collect();
        Tree {
            kind,
            role: lr.to_string(),
            definition: self.role_definition(lr),
            roots,
        }
    }

    fn node(
        &self,
        kind: TreeKind,
        lr: &str,
        q: &QName,
        via: Option<RelId>,
        path: &mut Vec<QName>,
        lang: Option<&str>,
    ) -> TreeNode {
        let rel = via.map(|id| self.dts.rel(id));
        let pref = rel.and_then(|r| r.preferred_label.as_deref());
        let mut n = TreeNode {
            name: self.prefixed(q),
            label: self.label(q, pref, lang),
            arcrole: rel.map(|r| short_arcrole(&r.arcrole)),
            order: rel.map(|r| decimal_f64(&r.order)),
            weight: rel.and_then(|r| r.weight.as_ref().map(decimal_f64)),
            preferred_label: pref.map(String::from),
            is_abstract: self
                .dts
                .concepts
                .get(q)
                .map(|c| c.is_abstract)
                .unwrap_or(false),
            cycle: path.contains(q),
            children: Vec::new(),
        };
        if n.cycle || path.len() > 64 {
            return n;
        }
        path.push(q.clone());
        // DRS: consecutive relationships continue in xbrldt:targetRole
        let next_lr = via
            .and_then(|id| {
                self.dts
                    .arc_node(id)
                    .attr(ns::XBRLDT, "targetRole")
                    .map(|s| s.trim().to_string())
            })
            .unwrap_or_else(|| lr.to_string());
        let after = rel.map(|r| &*r.arcrole);
        for id in self.children(kind, &next_lr, q, after) {
            if let Endpoint::Concept(c) = &self.dts.rel(id).to {
                let child = self.node(kind, &next_lr, c, Some(id), path, lang);
                n.children.push(child);
            }
        }
        path.pop();
        n
    }

    /// Link roles that have a tree of this kind.
    pub fn tree_roles(&self, kind: TreeKind) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for k in self.dts.networks.keys() {
            let ok = match kind {
                TreeKind::Presentation => &*k.arcrole == arcrole::PARENT_CHILD,
                TreeKind::Calculation => is_summation(&k.arcrole),
                TreeKind::Definition => &*k.link_name.local == DEFINITION_LINK,
            };
            if ok && !v.iter().any(|x| **x == *k.link_role) {
                v.push(k.link_role.to_string());
            }
        }
        v
    }
}

/// Dimensional consecutive-relationship rules (after `all` only `hypercube-dimension` and so
/// on); other definition arcroles are unrestricted.
fn drs_allows(after: Option<&str>, ar: &str) -> bool {
    match after {
        Some(a) if a == arcrole::ALL || a == arcrole::NOT_ALL => ar == arcrole::HYPERCUBE_DIMENSION,
        Some(a) if a == arcrole::HYPERCUBE_DIMENSION => ar == arcrole::DIMENSION_DOMAIN,
        Some(a) if a == arcrole::DIMENSION_DOMAIN || a == arcrole::DOMAIN_MEMBER => {
            ar == arcrole::DOMAIN_MEMBER || ar == arcrole::ALL || ar == arcrole::NOT_ALL
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests;
