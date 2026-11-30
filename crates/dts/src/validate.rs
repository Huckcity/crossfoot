//! XBRL 2.1 taxonomy validation (§5): schema, linkbase, role/arcrole and relationship
//! constraints. Owned by the XBRL 2.1 workstream.

use crossfoot_core::{Diagnostic, Dts};

/// Validate the DTS itself (taxonomy schemas and linkbases) under XBRL 2.1.
pub fn validate_dts(_dts: &Dts) -> Vec<Diagnostic> {
    Vec::new()
}
