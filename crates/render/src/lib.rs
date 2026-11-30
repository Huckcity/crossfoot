//! crossfoot-render: financial statements from presentation linkbases.
//!
//! **Public contract** (owned by the render stream):
//!
//! - [`statements`]`(dts, inst) -> Vec<Statement>` — one statement per presentation link role
//!   that has facts (roles sorted by definition, as Arelle lists them). Rows follow the
//!   parent-child tree in arc order with depth, preferred-label text and abstract headers;
//!   rows whose subtree has no facts are pruned. Columns are the distinct periods (and
//!   dimension members the role's hypercubes allow); instants sit in the duration column they
//!   close (or open, for `periodStartLabel` rows). Cells hold formatted values.
//! - [`statements_with`]`(dts, inst, &RenderOptions)` — the same with options
//!   ([`RenderOptions::full`] keeps every role and row: the judge's view).
//! - [`to_html`]`(&[Statement]) -> String` — a self-contained HTML document;
//!   [`html::statement_html`] and [`html::STYLE`] for embedding one statement.
//! - [`to_json`]`(&[Statement]) -> String`.
//! - [`trees`]`(dts, lang)` — the bare presentation trees (Arelle `--pre` walk).

pub mod format;
pub mod html;
pub mod statement;
pub mod tree;

use crossfoot_core::{Dts, Instance};

pub use html::{to_html, to_html_titled};
pub use statement::{statements_with, Cell, Column, ColumnDim, RenderOptions, Row, Statement};
pub use tree::{trees, Tree, TreeRow};

/// Statements with facts, empty rows pruned.
pub fn statements(dts: &Dts, inst: &Instance) -> Vec<Statement> {
    statements_with(dts, inst, &RenderOptions::default())
}

/// The statements as JSON (an array of [`Statement`]).
pub fn to_json(statements: &[Statement]) -> String {
    serde_json::to_string_pretty(statements).unwrap_or_else(|_| "[]".into())
}
