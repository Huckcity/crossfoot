//! crossfoot-table: XBRL Table Linkbase 1.0 — the definition model (tables, breakdowns,
//! rule / relationship / aspect nodes, filters, parameters), static validation (`xbrlte:*`),
//! resolution into the structural model and the layout model (headers, spans, body cells
//! with facts), serialized as the conformance suite's layout model XML.
//!
//! Contract: `validate_linkbases`, `render`, `to_layout_xml` and the layout types in
//! `layout`.

pub mod aspects;
pub mod defn;
mod filters;
pub mod layout;
pub mod render;
mod statics;
mod xp;

pub use layout::{to_layout_xml, AspectName, Axis, BodyCell, Constraint, ConstraintValue, HeaderCell, HeaderGroup, HeaderRow, LayoutTable, TableLayout};

use crossfoot_core::{Diagnostic, Dts, Instance};

/// Static validation of table linkbases (`xbrlte:*`).
pub fn validate_linkbases(dts: &Dts) -> Vec<Diagnostic> {
    statics::validate(dts)
}

/// Resolve and lay out the tables of the DTS (all of them, or the one whose id or link role
/// ends with `table`), against an instance when one is given.
pub fn render(dts: &Dts, inst: Option<&Instance>, table: Option<&str>) -> (Vec<TableLayout>, Vec<Diagnostic>) {
    let mut r = render::Renderer::new(dts, inst);
    let out = r.render_all(table);
    (out, r.diags)
}
