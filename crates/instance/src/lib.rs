//! crossfoot-instance: XBRL 2.1 instance loading (contexts, units, items, tuples, footnotes)
//! and instance validation (§4).
//!
//! Contract (frozen): `load_instance`, `parse_context`, `parse_unit`, `validate`.

pub mod enumerations;
pub mod equal;
mod load;

pub mod validate;

pub use load::{load_instance, parse_context, parse_unit};
pub use validate::validate;

pub(crate) fn xsd_diag(e: crossfoot_core::xsd::XsdError) -> crossfoot_core::Diagnostic {
    crossfoot_core::Diagnostic::error(&e.code, e.message).at_loc(e.uri.map(|u| {
        crossfoot_core::Location {
            uri: u,
            line: e.line,
            col: e.col,
        }
    }))
}
