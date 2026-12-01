//! crossfoot-versioning: XBRL Versioning 1.0 (Versioning Base, Concept Use/Basic, Concept
//! Details/Extended, Relationship Sets, Dimensions/Instance Aspects).
//!
//! * [`validate_report`] checks an existing versioning report against its from/to DTSes
//!   (the consumption tests of the XBRL International versioning conformance suite).
//! * [`generate`] compares two DTSes and produces a versioning report, the way Arelle's
//!   versioning report generator does (namespace and role renames, concept use and
//!   details changes, label/reference changes, relationship set changes for the
//!   presentation/calculation/definition arcroles, dimension (aspect model) changes).
//!
//! Both 2010 (CR) and 2013 (REC) namespaces are read; reports are written with the 2013
//! namespaces (Relationship Sets only exists as the 2010 draft).
//!
//! Public API: `load_dts`, `DtsSide`, `validate_report`, `validate_report_doc`, `generate`,
//! `GenerateOptions`, `Report`, `Event`, `report_events`.

mod generate;
mod validate;
mod xmlw;

use crossfoot_core::resolve::DocCache;
use crossfoot_core::xml::{resolve_uri, Node};
use crossfoot_core::{ns, Diagnostic, Document, Dts, Resolver};

pub use generate::{generate, Event, GenerateOptions, Report};
pub use validate::{validate_parsed_report, validate_report, validate_report_doc};

/// Versioning namespaces.
pub mod vns {
    pub const VER10: &str = "http://xbrl.org/2010/versioning-base";
    pub const VERCB: &str = "http://xbrl.org/2010/versioning-concept-basic";
    pub const VERCE: &str = "http://xbrl.org/2010/versioning-concept-extended";
    pub const VERRELS: &str = "http://xbrl.org/2010/versioning-relationship-sets";
    pub const VERIA: &str = "http://xbrl.org/2010/versioning-instance-aspects";
    pub const VER: &str = "http://xbrl.org/2013/versioning-base";
    pub const VERCU: &str = "http://xbrl.org/2013/versioning-concept-use";
    pub const VERCD: &str = "http://xbrl.org/2013/versioning-concept-details";
    pub const VERDIM: &str = "http://xbrl.org/2013/versioning-dimensions";
    pub const RELATED_REPORT_2010: &str = "http://xbrl.org/arcrole/2010/versioning/related-report";
    pub const RELATED_REPORT_2013: &str = "http://xbrl.org/arcrole/2013/versioning/related-report";

    pub fn is_base(ns: &str) -> bool {
        ns == VER10 || ns == VER
    }
    pub fn is_concept_use(ns: &str) -> bool {
        ns == VERCB || ns == VERCU
    }
    pub fn is_concept_details(ns: &str) -> bool {
        ns == VERCE || ns == VERCD
    }
    pub fn is_aspects(ns: &str) -> bool {
        ns == VERIA || ns == VERDIM
    }
    pub fn is_versioning(ns: &str) -> bool {
        is_base(ns)
            || is_concept_use(ns)
            || is_concept_details(ns)
            || is_aspects(ns)
            || ns == VERRELS
    }
}

/// One side (from or to) of a versioning comparison: the DTS and how it was loaded.
pub struct DtsSide {
    /// Entry documents (absolute URIs).
    pub entries: Vec<String>,
    pub dts: Dts,
    /// Discovery and DTS validation diagnostics.
    pub diags: Vec<Diagnostic>,
}

impl DtsSide {
    pub fn has_errors(&self) -> bool {
        self.diags.iter().any(|d| d.is_error())
    }
}

/// Discover and validate (XBRL 2.1 DTS rules) a DTS from entry documents.
pub fn load_dts(entries: &[String], resolver: &dyn Resolver, cache: &DocCache) -> DtsSide {
    let (dts, mut diags) = crossfoot_dts::discover(entries, resolver, cache, &Default::default());
    diags.extend(crossfoot_dts::validate_dts(&dts));
    DtsSide {
        entries: entries.to_vec(),
        dts,
        diags,
    }
}

/// Wrap an already loaded DTS.
pub fn side_from_dts(entries: &[String], dts: Dts) -> DtsSide {
    DtsSide {
        entries: entries.to_vec(),
        dts,
        diags: Vec::new(),
    }
}

/// The events of a versioning report as (namespace, local name) pairs, in document order.
pub fn report_events(doc: &Document) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(root) = doc.document_element() else {
        return out;
    };
    for a in root.elements() {
        if !(vns::is_base(a.ns()) && a.local() == "action") {
            continue;
        }
        for e in a.elements() {
            if matches!(e.local(), "assignmentRef" | "documentation" | "actionRef") {
                continue;
            }
            out.push((e.ns().to_string(), e.local().to_string()));
        }
    }
    out
}

/// Entry URIs named by `ver:fromDTS` / `ver:toDTS` (schemaRef and linkbaseRef hrefs).
pub(crate) fn dts_entries(el: Node<'_>) -> Vec<String> {
    let mut v = Vec::new();
    for r in el.elements() {
        if r.ns() == ns::LINK && matches!(r.local(), "schemaRef" | "linkbaseRef") {
            if let Some(h) = r.attr(ns::XLINK, "href") {
                v.push(resolve_uri(&r.base_uri(), h.trim()));
            }
        }
    }
    v
}

#[cfg(test)]
mod tests;
