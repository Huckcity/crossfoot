//! crossfoot-xpath: XPath 2.0/3.1 engine for XBRL Formula.
//!
//! Derived from xmloom (MIT), github.com/Huckcity/xmloom — the XML tree, XDM and XPath
//! parser/evaluator, without the XSLT/Schematron layers. Crossfoot additions: an extension
//! hook (`xpath::eval::Extension`) through which the formula crate registers the XBRL
//! function registry and custom functions, and type annotations on tree nodes
//! (`xml::tree::Document::types`) so facts atomize to their schema types.
#![allow(
    clippy::all,
    dead_code,
    unused_imports,
    unused_variables,
    unused_mut,
    unused_assignments,
    unreachable_code,
    unreachable_patterns
)]

pub mod error;
pub mod uri;
pub mod xdm;
pub mod xml;
pub mod xpath;

pub use error::{XError, XResult};
