//! crossfoot-core: the shared contracts of the Crossfoot XBRL platform.
//!
//! **Orchestrator-owned.** Workstreams build against these types and must not change them;
//! propose a change in `docs/WORKSTREAMS.md` instead.
//!
//! Layering: `crossfoot-xml` (DOM) → `crossfoot-xsd` (types, decimals) → `crossfoot-core`
//! (diagnostics, resolver, DTS + instance model, canonical dump) → component crates.

pub mod canonical;
pub mod datetime;
pub mod diag;
pub mod model;
pub mod resolve;
pub mod rules;

pub use crossfoot_xml as xml;
pub use crossfoot_xml::{Atom, Document, Node, NodeId, QName};
pub use crossfoot_xsd as xsd;
pub use crossfoot_xsd::Decimal;
pub use diag::{Diagnostic, Diagnostics, Location, Severity};
pub use model::*;
pub use resolve::{Resolver, StdResolver};

/// Well-known namespaces.
pub mod ns {
    pub const XBRLI: &str = "http://www.xbrl.org/2003/instance";
    pub const LINK: &str = "http://www.xbrl.org/2003/linkbase";
    pub const XLINK: &str = "http://www.w3.org/1999/xlink";
    pub const XL: &str = "http://www.xbrl.org/2003/XLink";
    pub const XSD: &str = "http://www.w3.org/2001/XMLSchema";
    pub const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    pub const XBRLDT: &str = "http://xbrl.org/2005/xbrldt";
    pub const XBRLDI: &str = "http://xbrl.org/2006/xbrldi";
    pub const ISO4217: &str = "http://www.xbrl.org/2003/iso4217";
    pub const IX10: &str = "http://www.xbrl.org/2008/inlineXBRL";
    pub const IX11: &str = "http://www.xbrl.org/2013/inlineXBRL";
    pub const XHTML: &str = "http://www.w3.org/1999/xhtml";
    pub const XML: &str = "http://www.w3.org/XML/1998/namespace";
    pub const GENERIC: &str = "http://xbrl.org/2008/generic";
    pub const GEN_LABEL: &str = "http://xbrl.org/2008/label";
    pub const GEN_REFERENCE: &str = "http://xbrl.org/2008/reference";
    pub const VARIABLE: &str = "http://xbrl.org/2008/variable";
    pub const FORMULA: &str = "http://xbrl.org/2008/formula";
    pub const TABLE: &str = "http://xbrl.org/2014/table";
    pub const ENUM2: &str = "http://xbrl.org/2020/extensible-enumerations-2.0";
    pub const DTR_TYPES: &str = "http://www.xbrl.org/dtr/type/2022-03-31";
}

/// Well-known arcroles.
pub mod arcrole {
    pub const SUMMATION_ITEM: &str = "http://www.xbrl.org/2003/arcrole/summation-item";
    pub const PARENT_CHILD: &str = "http://www.xbrl.org/2003/arcrole/parent-child";
    pub const CONCEPT_LABEL: &str = "http://www.xbrl.org/2003/arcrole/concept-label";
    pub const CONCEPT_REFERENCE: &str = "http://www.xbrl.org/2003/arcrole/concept-reference";
    pub const FACT_FOOTNOTE: &str = "http://www.xbrl.org/2003/arcrole/fact-footnote";
    pub const GENERAL_SPECIAL: &str = "http://www.xbrl.org/2003/arcrole/general-special";
    pub const ESSENCE_ALIAS: &str = "http://www.xbrl.org/2003/arcrole/essence-alias";
    pub const SIMILAR_TUPLES: &str = "http://www.xbrl.org/2003/arcrole/similar-tuples";
    pub const REQUIRES_ELEMENT: &str = "http://www.xbrl.org/2003/arcrole/requires-element";
    pub const ALL: &str = "http://xbrl.org/int/dim/arcrole/all";
    pub const NOT_ALL: &str = "http://xbrl.org/int/dim/arcrole/notAll";
    pub const HYPERCUBE_DIMENSION: &str = "http://xbrl.org/int/dim/arcrole/hypercube-dimension";
    pub const DIMENSION_DOMAIN: &str = "http://xbrl.org/int/dim/arcrole/dimension-domain";
    pub const DOMAIN_MEMBER: &str = "http://xbrl.org/int/dim/arcrole/domain-member";
    pub const DIMENSION_DEFAULT: &str = "http://xbrl.org/int/dim/arcrole/dimension-default";
    pub const ELEMENT_LABEL: &str = "http://xbrl.org/arcrole/2008/element-label";
    pub const ELEMENT_REFERENCE: &str = "http://xbrl.org/arcrole/2008/element-reference";
}

/// Well-known roles.
pub mod role {
    pub const LINK: &str = "http://www.xbrl.org/2003/role/link";
    pub const LABEL: &str = "http://www.xbrl.org/2003/role/label";
    pub const TERSE_LABEL: &str = "http://www.xbrl.org/2003/role/terseLabel";
    pub const VERBOSE_LABEL: &str = "http://www.xbrl.org/2003/role/verboseLabel";
    pub const DOCUMENTATION: &str = "http://www.xbrl.org/2003/role/documentation";
    pub const FOOTNOTE: &str = "http://www.xbrl.org/2003/role/footnote";
    pub const REFERENCE: &str = "http://www.xbrl.org/2003/role/reference";
}
