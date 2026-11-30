//! crossfoot-oim: the Open Information Model formats — xBRL-JSON 1.0 and xBRL-CSV 1.0.
//!
//! **Public contract** (owned by the oim stream):
//!
//! - [`to_xbrl_json`]`(dts, inst) -> Result<String, OimError>` — an xBRL-JSON report with
//!   canonical values (`xbrl:canonicalValues`), the same fact set Arelle's
//!   `saveLoadableOIM` writes.
//! - [`to_xbrl_csv`]`(dts, inst) -> Result<Vec<(String, Vec<u8>)>, OimError>` — the files of
//!   an xBRL-CSV report: `<stem>-metadata.json`, `<stem>-facts.csv` and, when the report has
//!   footnotes, `<stem>-footnotes.csv`.
//! - [`from_xbrl_json`]`(json, dts) -> Result<String, OimError>` and
//!   [`from_xbrl_csv`]`(files, dts) -> Result<String, OimError>` — an xBRL-XML instance
//!   document equivalent to the OIM report, ready for `Engine::load`. The DTS is optional;
//!   with it, typed dimensions get their domain element and pure-unit numerics their unit.
//!
//! Tuples have no OIM representation: they make the writers fail with
//! `oime:tuplesNotAllowed` (Arelle's `arelleOIMsaver:tuplesNotAllowed`).

pub mod csv;
pub mod json;
pub mod load;
pub mod model;
pub mod values;

use crossfoot_core::{Dts, FactKind, Instance};

pub use model::{OimFact, OimReport};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OimError {
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for OimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for OimError {}

fn check_tuples(inst: &Instance) -> Result<(), OimError> {
    if let Some(t) = inst.facts.iter().find(|f| f.kind == FactKind::Tuple) {
        return Err(OimError {
            code: "oime:tuplesNotAllowed".into(),
            message: format!(
                "tuples cannot be represented in OIM (first: {})",
                t.concept.clark()
            ),
        });
    }
    Ok(())
}

/// The OIM report model of an instance (facts, prefixes, links).
pub fn report(dts: &Dts, inst: &Instance) -> OimReport {
    model::build(dts, inst)
}

/// Serialize an instance as xBRL-JSON.
pub fn to_xbrl_json(dts: &Dts, inst: &Instance) -> Result<String, OimError> {
    check_tuples(inst)?;
    Ok(json::write(&model::build(dts, inst)))
}

/// File stem used for xBRL-CSV output: the instance file name without its extension.
pub fn csv_stem(inst: &Instance) -> String {
    let name = inst.uri.rsplit('/').next().unwrap_or("report");
    let stem = name.split('.').next().unwrap_or(name);
    if stem.is_empty() {
        "report".into()
    } else {
        stem.to_string()
    }
}

/// Serialize an instance as an xBRL-CSV report (metadata JSON + CSV tables).
pub fn to_xbrl_csv(dts: &Dts, inst: &Instance) -> Result<Vec<(String, Vec<u8>)>, OimError> {
    to_xbrl_csv_named(dts, inst, &csv_stem(inst))
}

/// [`to_xbrl_csv`] with an explicit file stem.
pub fn to_xbrl_csv_named(
    dts: &Dts,
    inst: &Instance,
    stem: &str,
) -> Result<Vec<(String, Vec<u8>)>, OimError> {
    check_tuples(inst)?;
    Ok(csv::write(&model::build(dts, inst), stem))
}

/// Convert an xBRL-JSON report into an xBRL-XML instance document.
pub fn from_xbrl_json(json: &str, dts: Option<&Dts>) -> Result<String, OimError> {
    load::to_xml(&load::parse_json(json)?, dts)
}

/// Convert an xBRL-CSV report (metadata JSON plus its CSV files, by name) into an xBRL-XML
/// instance document.
pub fn from_xbrl_csv(files: &[(String, Vec<u8>)], dts: Option<&Dts>) -> Result<String, OimError> {
    load::to_xml(&load::parse_csv_report(files)?, dts)
}
