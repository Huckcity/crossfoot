//! crossfoot-xsd: XML Schema 1.0 components, simple-type validation and exact decimals.
//!
//! **Public API is a frozen contract** (orchestrator-owned): `SchemaSet`, `ElementDecl`,
//! `TypeDef`, `AttributeDecl`, `Value`, `XsdError`, `Decimal` and the method signatures on
//! `SchemaSet`. The implementation behind them belongs to the XSD workstream.

mod builtins;
mod cache;
mod content;
mod datetime;
mod decimal;
mod schema;
mod simple;
mod xsregex;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use crossfoot_xml::{Atom, Document, Node, NodeId, QName};

pub use builtins::{builtin_base, is_builtin, XS};
pub use decimal::Decimal;
/// Validate a lexical value against a built-in `xs:` type by local name (whitespace and
/// built-in facets applied); `None` when invalid.
pub use simple::builtin_value;

/// A schema validity or component-constraint error. `code` uses Arelle-style names
/// (`xmlSchema:valueError`, `xmlSchema:syntax`, `xmlSchema:elementUnexpected`, ...).
#[derive(Clone, Debug)]
pub struct XsdError {
    pub code: String,
    pub message: String,
    pub uri: Option<Atom>,
    pub line: u32,
    pub col: u32,
}

impl XsdError {
    pub fn new(code: &str, message: impl Into<String>) -> XsdError {
        XsdError {
            code: code.into(),
            message: message.into(),
            uri: None,
            line: 0,
            col: 0,
        }
    }
    pub fn at(mut self, n: Node<'_>) -> XsdError {
        let (l, c) = n.line_col();
        self.uri = Some(n.doc.uri.clone());
        self.line = l;
        self.col = c;
        self
    }
}

impl std::fmt::Display for XsdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum TypeKind {
    Simple,
    Complex,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Derivation {
    Restriction,
    Extension,
    List,
    Union,
    /// Built-in primitive / anyType root.
    None,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ContentKind {
    Empty,
    Simple,
    ElementOnly,
    Mixed,
}

/// A type definition. Anonymous types get a synthetic name `{targetNS}#anon-<doc>-<node>`.
#[derive(Clone, Debug)]
pub struct TypeDef {
    pub name: QName,
    pub kind: TypeKind,
    pub base: Option<QName>,
    pub derivation: Derivation,
    pub content: ContentKind,
    pub is_abstract: bool,
    pub anonymous: bool,
    /// Index into `SchemaSet::docs` (`usize::MAX` for built-ins).
    pub doc: usize,
    pub node: NodeId,
}

#[derive(Clone, Debug)]
pub struct ElementDecl {
    pub name: QName,
    /// Declared or synthetic anonymous type name; `None` means `xs:anyType`.
    pub type_name: Option<QName>,
    pub substitution_group: Option<QName>,
    pub is_abstract: bool,
    pub nillable: bool,
    pub id: Option<Atom>,
    pub default: Option<Atom>,
    pub fixed: Option<Atom>,
    /// Every attribute on the `xs:element`, including foreign ones (`xbrli:periodType`...).
    pub attrs: Vec<(QName, Atom)>,
    pub doc: usize,
    pub node: NodeId,
}

#[derive(Clone, Debug)]
pub struct AttributeDecl {
    pub name: QName,
    pub type_name: Option<QName>,
    pub default: Option<Atom>,
    pub fixed: Option<Atom>,
    pub doc: usize,
    pub node: NodeId,
}

/// A typed value in the XSD value space (the subset XBRL needs for comparison).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(String),
    Boolean(bool),
    Decimal(Decimal),
    Float(f64),
    Double(f64),
    /// Date/time types keep a normalized lexical form for equality.
    DateTime(String),
    Duration(String),
    QName(QName),
    AnyUri(String),
    Binary(Vec<u8>),
    List(Vec<Value>),
}

/// A set of compiled schemas (one per DTS).
#[derive(Clone, Default)]
pub struct SchemaSet {
    pub docs: Vec<Arc<Document>>,
    pub elements: HashMap<QName, ElementDecl>,
    pub types: HashMap<QName, TypeDef>,
    pub attributes: HashMap<QName, AttributeDecl>,
    /// Named model groups and attribute groups: (doc, node).
    pub groups: HashMap<QName, (usize, NodeId)>,
    pub attribute_groups: HashMap<QName, (usize, NodeId)>,
    /// target namespace → schema doc indexes
    pub namespaces: HashMap<Atom, Vec<usize>>,
    /// Memoized compiled simple types, patterns and content models (reset on change).
    pub(crate) cache: cache::Cache,
}

impl SchemaSet {
    pub fn new() -> SchemaSet {
        SchemaSet::default()
    }

    /// Register the top-level components of a schema document. Returns component errors
    /// found while reading it (duplicates, malformed declarations).
    pub fn add_schema(&mut self, doc: Arc<Document>) -> Vec<XsdError> {
        self.cache = cache::Cache::default();
        schema::add_schema(self, doc)
    }

    /// Resolve cross-references and check component constraints after all schemas are added.
    pub fn compile(&mut self) -> Vec<XsdError> {
        self.cache = cache::Cache::default();
        schema::compile(self)
    }

    pub fn element(&self, q: &QName) -> Option<&ElementDecl> {
        self.elements.get(q)
    }

    pub fn type_def(&self, q: &QName) -> Option<&TypeDef> {
        self.types.get(q)
    }

    pub fn attribute(&self, q: &QName) -> Option<&AttributeDecl> {
        self.attributes.get(q)
    }

    /// The base type of `ty` (user-defined or built-in).
    pub fn base_of(&self, ty: &QName) -> Option<QName> {
        if let Some(t) = self.types.get(ty) {
            return t.base.clone();
        }
        builtin_base(ty)
    }

    /// Does `ty` equal or derive (by any chain of restriction/extension) from `base`?
    pub fn derives_from(&self, ty: &QName, base: &QName) -> bool {
        let mut cur = Some(ty.clone());
        let mut guard = 0;
        while let Some(t) = cur {
            if &t == base {
                return true;
            }
            guard += 1;
            if guard > 64 {
                return false;
            }
            cur = self.base_of(&t);
        }
        false
    }

    /// Nearest built-in (`xs:`) ancestor of a simple type or simple-content complex type.
    pub fn builtin_ancestor(&self, ty: &QName) -> Option<QName> {
        let mut cur = Some(ty.clone());
        let mut guard = 0;
        while let Some(t) = cur {
            if &*t.ns == XS && is_builtin(&t) {
                return Some(t);
            }
            guard += 1;
            if guard > 64 {
                return None;
            }
            cur = self.base_of(&t);
        }
        None
    }

    /// `el`, its substitution group head, the head's head, ...
    pub fn substitution_chain(&self, el: &QName) -> Vec<QName> {
        let mut out = vec![el.clone()];
        let mut cur = self
            .elements
            .get(el)
            .and_then(|e| e.substitution_group.clone());
        while let Some(h) = cur {
            if out.contains(&h) || out.len() > 64 {
                break;
            }
            out.push(h.clone());
            cur = self
                .elements
                .get(&h)
                .and_then(|e| e.substitution_group.clone());
        }
        out
    }

    pub fn in_substitution_group(&self, el: &QName, head: &QName) -> bool {
        self.substitution_chain(el).iter().any(|q| q == head)
    }

    /// Validate a lexical value against a simple type (or the simple content of a complex
    /// type). `ctx` resolves QName prefixes. Returns the typed value.
    pub fn validate_simple(
        &self,
        ty: &QName,
        lexical: &str,
        ctx: Option<Node<'_>>,
    ) -> Result<Value, XsdError> {
        simple::validate(self, ty, lexical, ctx)
    }

    /// Schema-validate an element subtree against its global declaration (or the declaration
    /// named by `decl`). Returns every validity error found.
    pub fn validate_element(&self, node: Node<'_>, decl: Option<&QName>) -> Vec<XsdError> {
        schema::validate_element(self, node, decl)
    }

    /// The schema document index and node for a type or element (for workstreams that need
    /// to read facets / content models directly).
    pub fn doc(&self, i: usize) -> &Arc<Document> {
        &self.docs[i]
    }
}
