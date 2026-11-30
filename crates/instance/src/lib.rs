//! crossfoot-instance: XBRL 2.1 instance loading (contexts, units, items, tuples, footnotes)
//! and instance validation (§4).
//!
//! Contract (frozen): `load_instance`, `parse_context`, `parse_unit`, `validate`.

mod load;
pub mod validate;

pub use load::{load_instance, parse_context, parse_unit};
pub use validate::validate;
