//! Static validation of table linkbases (`xbrlte:*` errors detectable without an instance).

use crossfoot_core::{Diagnostic, Dts};

pub fn validate(_dts: &Dts) -> Vec<Diagnostic> {
    Vec::new()
}
