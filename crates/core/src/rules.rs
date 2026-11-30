//! Filing rule packs plug into the engine through this trait (the packs themselves are
//! Crossfoot Pro and live outside the public repository).

use crate::{Diagnostic, Dts, Instance};

/// Everything a rule pack can look at. `entries` are the loaded entry URIs (report package
/// files, inline documents); `package` is the report package URI when one was loaded.
pub struct RuleContext<'a> {
    pub dts: &'a Dts,
    pub instances: &'a [Instance],
    pub entries: &'a [String],
    pub package: Option<&'a str>,
}

/// A provider of one or more named rule packs (`esef`, `uk`, `efm`, `utr`, ...).
pub trait RulePack: Send + Sync {
    fn names(&self) -> &[&'static str];
    fn run(&self, pack: &str, ctx: &RuleContext<'_>) -> Vec<Diagnostic>;
}
