//! crossfoot-rules: filing rule packs — ESEF (ESMA RTS + Reporting Manual), UK (FRC / HMRC /
//! Companies House joint filing validation checks), SEC EDGAR Filer Manual — and the Units
//! Registry (UTR) checks.
//!
//! Contract (frozen): `PACKS`, `run`, `RuleContext`.

use crossfoot_core::{Diagnostic, Dts, Instance};

/// Rule pack names accepted by `run` (and by `crossfoot validate --rules`).
pub const PACKS: &[&str] = &["esef", "uk", "efm", "utr"];

/// Everything a rule pack can look at. `entries` are the loaded entry URIs (report package
/// files, inline documents); `package` is the report package URI when one was loaded.
pub struct RuleContext<'a> {
    pub dts: &'a Dts,
    pub instances: &'a [Instance],
    pub entries: &'a [String],
    pub package: Option<&'a str>,
}

/// Run one rule pack. Unknown pack names return a single error diagnostic.
pub fn run(pack: &str, ctx: &RuleContext<'_>) -> Vec<Diagnostic> {
    match pack {
        "esef" | "uk" | "efm" | "utr" => {
            let _ = ctx;
            Vec::new()
        }
        other => vec![Diagnostic::error("crossfoot:unknownRulePack", format!("unknown rule pack {}", other))],
    }
}
