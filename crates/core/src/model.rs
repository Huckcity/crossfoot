//! The shared data model: the DTS (taxonomy) and the instance (facts).
//!
//! Both keep the parsed XML documents so components that need the raw XML (formula, table,
//! schema validation of segments, footnote content) can reach it through `DocId`/`NodeId`.

use std::collections::HashMap;
use std::sync::Arc;

use indexmap::IndexMap;
use serde::Serialize;

use crate::datetime::XDateTime;
use crate::xsd::SchemaSet;
use crate::{Atom, Decimal, Document, Node, NodeId, QName};

// ---------------------------------------------------------------------------------------
// DTS
// ---------------------------------------------------------------------------------------

#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize)]
pub struct DocId(pub u32);

#[derive(Copy, Clone, PartialEq, Eq, Debug, Serialize)]
pub enum DocKind {
    Schema,
    Linkbase,
    Instance,
    Inline,
    Other,
}

/// How a document entered the DTS (XBRL 2.1 §3.2).
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub enum Discovery {
    EntryPoint,
    SchemaRef,
    LinkbaseRef,
    RoleRef,
    ArcroleRef,
    Import,
    Include,
    Locator,
    Redefine,
    LinkbaseInSchema,
}

pub struct DtsDocument {
    pub uri: Atom,
    pub doc: Arc<Document>,
    pub kind: DocKind,
    pub target_namespace: Option<Atom>,
    /// (referring document, how) for each time the document was discovered.
    pub referenced_by: Vec<(Option<DocId>, Discovery)>,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum PeriodType {
    Instant,
    Duration,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum Balance {
    Debit,
    Credit,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum ConceptKind {
    /// In the substitution group of `xbrli:item` (and not a hypercube/dimension).
    Item,
    Tuple,
    /// `xbrldt:hypercubeItem`
    Hypercube,
    /// `xbrldt:dimensionItem`
    Dimension,
    /// A global element that is not in an XBRL substitution group.
    Other,
}

/// A concept: a global element declaration in the DTS. Type facts are precomputed from the
/// schema set so hot paths need no type walking.
#[derive(Clone, Debug, Serialize)]
pub struct Concept {
    pub qname: QName,
    pub id: Option<Atom>,
    #[serde(skip)]
    pub doc: DocId,
    #[serde(skip)]
    pub node: NodeId,
    pub type_name: Option<QName>,
    pub substitution_group: Option<QName>,
    pub kind: ConceptKind,
    pub period_type: Option<PeriodType>,
    pub balance: Option<Balance>,
    pub is_abstract: bool,
    pub nillable: bool,
    /// Derived from a numeric XBRL item type (decimal, float, double, fraction...).
    pub is_numeric: bool,
    pub is_monetary: bool,
    pub is_shares: bool,
    pub is_pure: bool,
    pub is_fraction: bool,
    /// Derived from `xbrli:stringItemType` / text-block types (DTR `textBlockItemType`).
    pub is_text_block: bool,
    /// `xbrldt:typedDomainRef` resolved to the typed domain element, for typed dimensions.
    pub typed_domain: Option<QName>,
    /// Every attribute on the element declaration, for components that need more.
    pub attrs: Vec<(QName, Atom)>,
}

/// One end of a relationship.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum Endpoint {
    Concept(QName),
    Resource(ResourceId),
    /// A locator pointing at some other element (roleType, another resource in a different
    /// link, a non-concept element). The `(doc, node)` of the target.
    Element(DocId, NodeId),
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize)]
pub struct ResourceId(pub u32);

#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize)]
pub struct RelId(pub u32);

/// An XLink resource (label, reference, footnote, formula/table resources...).
#[derive(Clone, Debug, Serialize)]
pub struct Resource {
    #[serde(skip)]
    pub doc: DocId,
    #[serde(skip)]
    pub node: NodeId,
    pub element: QName,
    pub role: Option<Atom>,
    pub lang: Option<Atom>,
    /// `xlink:label`
    pub xlabel: Atom,
    pub id: Option<Atom>,
    pub link_role: Atom,
}

/// A relationship: one arc between two endpoints (after locator resolution). The raw arc list
/// keeps prohibited/overridden arcs; `Dts::networks` holds the effective ones.
#[derive(Clone, Debug, Serialize)]
pub struct Relationship {
    pub arcrole: Atom,
    pub link_role: Atom,
    pub link_name: QName,
    pub arc_name: QName,
    pub from: Endpoint,
    pub to: Endpoint,
    pub order: Decimal,
    pub priority: i32,
    pub prohibited: bool,
    /// Calculation weight.
    pub weight: Option<Decimal>,
    pub preferred_label: Option<Atom>,
    #[serde(skip)]
    pub doc: DocId,
    /// The arc element (read extra attributes such as `xbrldt:*` from it).
    #[serde(skip)]
    pub node: NodeId,
}

/// Key of a base set (XBRL 2.1 §3.5.3.9.7.3): arcrole, extended link role, link and arc names.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub struct BaseSetKey {
    pub arcrole: Atom,
    pub link_role: Atom,
    pub link_name: QName,
    pub arc_name: QName,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoleType {
    pub uri: Atom,
    pub id: Option<Atom>,
    pub definition: Option<String>,
    pub used_on: Vec<QName>,
    #[serde(skip)]
    pub doc: DocId,
    #[serde(skip)]
    pub node: NodeId,
}

#[derive(Clone, Debug, Serialize)]
pub struct ArcroleType {
    pub uri: Atom,
    pub id: Option<Atom>,
    pub definition: Option<String>,
    pub used_on: Vec<QName>,
    /// `any`, `undirected` or `none`.
    pub cycles_allowed: Atom,
    #[serde(skip)]
    pub doc: DocId,
    #[serde(skip)]
    pub node: NodeId,
}

/// The Discoverable Taxonomy Set.
pub struct Dts {
    pub documents: Vec<DtsDocument>,
    pub uri_index: HashMap<Atom, DocId>,
    /// Compiled XML Schema components of every schema in the DTS.
    pub schemas: SchemaSet,
    pub concepts: IndexMap<QName, Concept>,
    /// `uri#id` → concept, for locator resolution.
    pub concept_by_href: HashMap<String, QName>,
    pub role_types: IndexMap<Atom, Vec<RoleType>>,
    pub arcrole_types: IndexMap<Atom, Vec<ArcroleType>>,
    pub resources: Vec<Resource>,
    /// Every arc, including prohibited and overridden ones.
    pub arcs: Vec<Relationship>,
    /// Effective relationships per base set (prohibition and override applied), in arc order.
    pub networks: IndexMap<BaseSetKey, Vec<RelId>>,
}

impl Dts {
    pub fn empty() -> Dts {
        Dts {
            documents: Vec::new(),
            uri_index: HashMap::new(),
            schemas: SchemaSet::new(),
            concepts: IndexMap::new(),
            concept_by_href: HashMap::new(),
            role_types: IndexMap::new(),
            arcrole_types: IndexMap::new(),
            resources: Vec::new(),
            arcs: Vec::new(),
            networks: IndexMap::new(),
        }
    }
    pub fn doc(&self, id: DocId) -> &DtsDocument {
        &self.documents[id.0 as usize]
    }
    pub fn doc_by_uri(&self, uri: &str) -> Option<DocId> {
        self.uri_index.get(uri).copied()
    }
    pub fn node(&self, doc: DocId, node: NodeId) -> Node<'_> {
        self.documents[doc.0 as usize].doc.node(node)
    }
    pub fn concept(&self, q: &QName) -> Option<&Concept> {
        self.concepts.get(q)
    }
    pub fn concept_node(&self, c: &Concept) -> Node<'_> {
        self.node(c.doc, c.node)
    }
    pub fn resource(&self, id: ResourceId) -> &Resource {
        &self.resources[id.0 as usize]
    }
    pub fn resource_node(&self, id: ResourceId) -> Node<'_> {
        let r = &self.resources[id.0 as usize];
        self.node(r.doc, r.node)
    }
    pub fn rel(&self, id: RelId) -> &Relationship {
        &self.arcs[id.0 as usize]
    }
    pub fn arc_node(&self, id: RelId) -> Node<'_> {
        let r = &self.arcs[id.0 as usize];
        self.node(r.doc, r.node)
    }
    /// Effective relationships with this arcrole, optionally restricted to one link role.
    pub fn relationships<'a>(
        &'a self,
        arcrole: &'a str,
        link_role: Option<&'a str>,
    ) -> impl Iterator<Item = (RelId, &'a Relationship)> + 'a {
        self.networks
            .iter()
            .filter(move |(k, _)| {
                &*k.arcrole == arcrole && link_role.map(|l| &*k.link_role == l).unwrap_or(true)
            })
            .flat_map(move |(_, v)| v.iter().map(move |&id| (id, &self.arcs[id.0 as usize])))
    }
    /// Link roles that have at least one effective relationship with this arcrole.
    pub fn link_roles(&self, arcrole: &str) -> Vec<Atom> {
        let mut v: Vec<Atom> = Vec::new();
        for k in self.networks.keys() {
            if &*k.arcrole == arcrole && !v.contains(&k.link_role) {
                v.push(k.link_role.clone());
            }
        }
        v
    }
    /// Effective outgoing relationships from an endpoint.
    pub fn from_rels<'a>(
        &'a self,
        from: &'a Endpoint,
        arcrole: &'a str,
        link_role: Option<&'a str>,
    ) -> impl Iterator<Item = (RelId, &'a Relationship)> + 'a {
        self.relationships(arcrole, link_role)
            .filter(move |(_, r)| &r.from == from)
    }
    /// The label text for a concept (standard label linkbase and generic labels).
    pub fn label(&self, concept: &QName, role: Option<&str>, lang: Option<&str>) -> Option<String> {
        let role = role.unwrap_or(crate::role::LABEL);
        let from = Endpoint::Concept(concept.clone());
        let mut best: Option<(u8, String)> = None;
        for arcrole in [crate::arcrole::CONCEPT_LABEL, crate::arcrole::ELEMENT_LABEL] {
            for (_, r) in self.from_rels(&from, arcrole, None) {
                if let Endpoint::Resource(rid) = &r.to {
                    let res = self.resource(*rid);
                    if res.role.as_deref().unwrap_or(crate::role::LABEL) != role {
                        continue;
                    }
                    let score = match (lang, res.lang.as_deref()) {
                        (Some(l), Some(rl)) if rl.eq_ignore_ascii_case(l) => 3,
                        (Some(l), Some(rl)) if rl.split('-').next() == l.split('-').next() => 2,
                        (None, Some(rl)) if rl.starts_with("en") => 2,
                        _ => 1,
                    };
                    if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
                        best = Some((
                            score,
                            self.resource_node(*rid).string_value().trim().to_string(),
                        ));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }
}

// ---------------------------------------------------------------------------------------
// Instance
// ---------------------------------------------------------------------------------------

#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize)]
pub struct FactId(pub u32);

/// A reference to an XML node inside one of the instance's documents.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub struct Frag {
    /// Index into `Instance::docs`.
    pub doc: u32,
    pub node: NodeId,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum Period {
    Instant(XDateTime),
    Duration { start: XDateTime, end: XDateTime },
    Forever,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum DimContainer {
    Segment,
    Scenario,
}

#[derive(Clone, Debug, Serialize)]
pub enum DimValue {
    Explicit {
        dimension: QName,
        member: QName,
        container: DimContainer,
    },
    /// Typed dimension: the `xbrldi:typedMember` element; `canonical` is its normalized XML.
    Typed {
        dimension: QName,
        value: Frag,
        canonical: String,
        container: DimContainer,
    },
}

impl DimValue {
    pub fn dimension(&self) -> &QName {
        match self {
            DimValue::Explicit { dimension, .. } | DimValue::Typed { dimension, .. } => dimension,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Context {
    pub id: Atom,
    pub entity_scheme: Atom,
    pub entity_id: Atom,
    pub period: Period,
    pub segment: Option<Frag>,
    pub scenario: Option<Frag>,
    /// Dimension values found in segment/scenario (filled at load from `xbrldi:` children).
    pub dims: Vec<DimValue>,
    /// The `xbrli:context` element.
    pub node: Option<Frag>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Unit {
    pub id: Atom,
    /// Sorted measures.
    pub numerator: Vec<QName>,
    pub denominator: Vec<QName>,
    pub node: Option<Frag>,
}

impl Unit {
    /// `iso4217:GBP`, `xbrli:shares`, `iso4217:EUR/xbrli:shares` style key (Clark names).
    pub fn key(&self) -> String {
        let n: Vec<String> = self.numerator.iter().map(|q| q.clark()).collect();
        let d: Vec<String> = self.denominator.iter().map(|q| q.clark()).collect();
        if d.is_empty() {
            n.join("*")
        } else {
            format!("{}/{}", n.join("*"), d.join("*"))
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum Decimals {
    Inf,
    N(i32),
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Serialize)]
pub enum FactKind {
    Item,
    Tuple,
}

/// Inline XBRL provenance of a fact.
#[derive(Clone, Debug, Default, Serialize)]
pub struct InlineInfo {
    pub format: Option<QName>,
    pub scale: Option<i32>,
    pub sign_negative: bool,
    /// The displayed text before transformation.
    pub display: String,
    pub target: Option<Atom>,
    /// The ix element (`ix:nonFraction`, `ix:nonNumeric`, ...).
    pub element: Option<Frag>,
    /// Continuation chain / exclusions resolved into `value` already.
    pub continued: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Fact {
    pub id: Option<Atom>,
    pub concept: QName,
    pub kind: FactKind,
    pub context: Option<Atom>,
    pub unit: Option<Atom>,
    /// Lexical value after inline transformation, `None` when nil. For non-numeric facts with
    /// markup (escaped inline content) this is the serialized XML/XHTML.
    pub value: Option<String>,
    pub is_nil: bool,
    pub decimals: Option<Decimals>,
    pub precision: Option<Decimals>,
    pub lang: Option<Atom>,
    pub parent: Option<FactId>,
    pub children: Vec<FactId>,
    /// Element in the instance document (XML instance or generated target document).
    pub node: Option<Frag>,
    pub inline: Option<InlineInfo>,
    /// Numerator/denominator for fraction items.
    pub fraction: Option<(String, String)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Footnote {
    pub id: Option<Atom>,
    pub role: Option<Atom>,
    pub lang: Option<Atom>,
    /// Serialized content (XHTML allowed).
    pub content: String,
    pub node: Option<Frag>,
}

/// A fact-footnote or fact-fact relationship from footnote links.
#[derive(Clone, Debug, Serialize)]
pub struct FootnoteRel {
    pub arcrole: Atom,
    pub link_role: Atom,
    pub from: FactId,
    pub to: FootnoteTarget,
}

#[derive(Clone, Debug, Serialize)]
pub enum FootnoteTarget {
    Footnote(usize),
    Fact(FactId),
}

#[derive(Clone, Debug, Serialize)]
pub enum InstanceSource {
    Xml,
    /// An Inline XBRL document set; `target` is the ix target this instance was built for.
    Inline {
        documents: Vec<Atom>,
        target: Option<Atom>,
    },
}

pub struct Instance {
    pub uri: Atom,
    pub source: InstanceSource,
    /// Documents referenced by `Frag`s. For an XML instance, `docs[0]` is the instance. For
    /// inline, the XHTML documents come first, then the generated target instance if built.
    pub docs: Vec<Arc<Document>>,
    pub schema_refs: Vec<Atom>,
    pub linkbase_refs: Vec<Atom>,
    pub role_refs: Vec<(Atom, Atom)>,
    pub arcrole_refs: Vec<(Atom, Atom)>,
    pub contexts: IndexMap<Atom, Context>,
    pub units: IndexMap<Atom, Unit>,
    /// All facts (items and tuples, nested ones included) in document order.
    pub facts: Vec<Fact>,
    /// Facts that are direct children of the root (not inside a tuple).
    pub top_level: Vec<FactId>,
    pub footnotes: Vec<Footnote>,
    pub footnote_rels: Vec<FootnoteRel>,
}

impl Instance {
    pub fn new(uri: &str, source: InstanceSource) -> Instance {
        Instance {
            uri: uri.into(),
            source,
            docs: Vec::new(),
            schema_refs: Vec::new(),
            linkbase_refs: Vec::new(),
            role_refs: Vec::new(),
            arcrole_refs: Vec::new(),
            contexts: IndexMap::new(),
            units: IndexMap::new(),
            facts: Vec::new(),
            top_level: Vec::new(),
            footnotes: Vec::new(),
            footnote_rels: Vec::new(),
        }
    }
    pub fn fact(&self, id: FactId) -> &Fact {
        &self.facts[id.0 as usize]
    }
    pub fn node(&self, f: Frag) -> Node<'_> {
        self.docs[f.doc as usize].node(f.node)
    }
    pub fn context_of(&self, f: &Fact) -> Option<&Context> {
        f.context.as_ref().and_then(|c| self.contexts.get(c))
    }
    pub fn unit_of(&self, f: &Fact) -> Option<&Unit> {
        f.unit.as_ref().and_then(|u| self.units.get(u))
    }
    pub fn items(&self) -> impl Iterator<Item = (FactId, &Fact)> + '_ {
        self.facts
            .iter()
            .enumerate()
            .filter(|(_, f)| f.kind == FactKind::Item)
            .map(|(i, f)| (FactId(i as u32), f))
    }
}

/// A loaded filing: the DTS and the instance(s) it supports.
pub struct Filing {
    pub dts: Dts,
    /// One instance for XML; one per ix target for an inline document set.
    pub instances: Vec<Instance>,
}
