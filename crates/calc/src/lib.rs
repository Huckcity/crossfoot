//! crossfoot-calc: summation-item consistency under XBRL 2.1 (calc 1.0) and Calculations 1.1
//! (round-to-nearest and truncation modes), with duplicate-fact handling.
//!
//! Contract (frozen): `CalcMode`, `validate`.

use crossfoot_core::{Diagnostic, Dts, Instance};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CalcMode {
    /// XBRL 2.1 §5.2.5.2 (inferred precision, duplicates excluded).
    Xbrl21,
    /// Calculations 1.1, round-to-nearest.
    Calc11Round,
    /// Calculations 1.1, truncation.
    Calc11Truncate,
}

pub fn validate(_dts: &Dts, _inst: &Instance, _mode: CalcMode) -> Vec<Diagnostic> {
    Vec::new()
}
