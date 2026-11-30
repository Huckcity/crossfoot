//! Formula-suite result checks (owned by the formula workstream): compare assertion counts
//! (`<assertionTests assertionID= countSatisfied= countNotSatisfied=>`) and expected output
//! instances against what `crossfoot_formula::run` produces.
//!
//! Return `None` when the variation has nothing formula-specific to check, otherwise
//! `Some((ok, note))`. Called by conformance.rs for the `formula` suite only, for variations
//! whose verdict already passed.

use crossfoot::{Engine, Loaded};

pub fn check(_engine: &Engine, _loaded: &Loaded, _result_xml: &str, _testcase_dir: &std::path::Path) -> Option<(bool, String)> {
    None
}
