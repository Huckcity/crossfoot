//! Formula-suite result checks (owned by the formula workstream): compare assertion counts
//! (`<assertionTests assertionID= countSatisfied= countNotSatisfied=>`) and expected output
//! instances against what `crossfoot_formula::run` produces.
//!
//! Return `None` when the variation has nothing formula-specific to check, otherwise
//! `Some((ok, note))`. Called by conformance.rs for the `formula` suite only, for variations
//! whose verdict already passed.
//!
//! Output instances are compared the way Arelle's `CompareInstance` does: same number of
//! facts, and every expected fact matched by an output fact with the same concept, context
//! (entity, period, dimensions), unit, value, decimals and precision (language ignored).

use std::sync::Arc;

use crossfoot::{Engine, Loaded};
use crossfoot_core::canonical::{self, CanonFact};

pub fn check(
    engine: &Engine,
    loaded: &Loaded,
    result_xml: &str,
    testcase_dir: &std::path::Path,
    parameters: &[(String, String, String)],
) -> Option<(bool, String)> {
    let doc = crossfoot_core::xml::parse_str("result.xml", result_xml).ok()?;
    let root = doc.document_element()?;
    let mut counts: Vec<(String, usize, usize)> = Vec::new();
    let mut expected_instance: Option<String> = None;
    for e in root.elements() {
        match e.local() {
            "assertionTests" => {
                let id = e.att("assertionID").unwrap_or("").trim().to_string();
                let s = e
                    .att("countSatisfied")
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                let n = e
                    .att("countNotSatisfied")
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                counts.push((id, s, n));
            }
            "instance" => {
                let f = e.string_value().trim().to_string();
                if !f.is_empty() {
                    expected_instance =
                        Some(crossfoot_core::resolve::path_to_uri(&testcase_dir.join(f)));
                }
            }
            _ => {}
        }
    }
    if counts.is_empty() && expected_instance.is_none() {
        return None;
    }
    let result = match loaded.instances.first() {
        Some(inst) => crossfoot_formula::run(
            &loaded.dts,
            inst,
            &crossfoot_formula::FormulaOptions::with_typed_parameters(parameters),
        ),
        None => crossfoot_formula::FormulaResult::default(),
    };
    let uri = loaded
        .instances
        .first()
        .and_then(|i| i.docs.first())
        .map(|d| d.uri.to_string())
        .unwrap_or_default();
    if std::env::var("CROSSFOOT_FORMULA_DEBUG")
        .map(|v| uri.contains(&v))
        .unwrap_or(false)
    {
        eprintln!("== {}", uri);
        for d in &result.diags {
            eprintln!("  diag {}", d);
        }
        for a in &result.assertions {
            eprintln!(
                "  assertion {} {:?} {}/{} {:?}",
                a.assertion, a.id, a.satisfied, a.not_satisfied, a.messages
            );
        }
        if let Some(o) = &result.output_instance {
            eprintln!("{}", o);
        }
    }
    let mut notes: Vec<String> = Vec::new();
    for (id, s, n) in &counts {
        let (gs, gn) = result
            .assertions
            .iter()
            .filter(|a| {
                a.id.as_deref() == Some(id.as_str()) || (a.id.is_none() && a.assertion == *id)
            })
            .fold((0, 0), |acc, a| {
                (acc.0 + a.satisfied, acc.1 + a.not_satisfied)
            });
        if (gs, gn) != (*s, *n) {
            notes.push(format!(
                "assertion {}: expected {}/{} got {}/{}",
                id, s, n, gs, gn
            ));
        }
    }
    if let Some(exp) = expected_instance {
        let el = engine.load(&[exp]);
        let mut want: Vec<CanonFact> = Vec::new();
        for inst in &el.instances {
            want.extend(canonical::dump(&el.dts, inst));
        }
        let mut got: Vec<CanonFact> = Vec::new();
        if let Some(xml) = &result.output_instance {
            match crossfoot_core::xml::parse_str("output.xml", xml) {
                Ok(d) => {
                    let (inst, _) = crossfoot_instance::load_instance(Arc::new(d), &loaded.dts);
                    got = canonical::dump(&loaded.dts, &inst);
                }
                Err(e) => notes.push(format!("output instance not well-formed: {}", e.message)),
            }
        }
        let norm = |v: &mut Vec<CanonFact>| {
            for f in v.iter_mut() {
                f.lang.clear();
                if f.dec == "p0" {
                    f.dec = "pINF".into();
                }
            }
            v.sort();
        };
        norm(&mut want);
        norm(&mut got);
        if want != got {
            let missing: Vec<String> = want
                .iter()
                .filter(|f| !got.contains(f))
                .take(2)
                .map(short)
                .collect();
            let extra: Vec<String> = got
                .iter()
                .filter(|f| !want.contains(f))
                .take(2)
                .map(short)
                .collect();
            notes.push(format!(
                "output facts: expected {} got {}; missing {:?}; unexpected {:?}",
                want.len(),
                got.len(),
                missing,
                extra
            ));
        }
    }
    if notes.is_empty() {
        Some((true, String::new()))
    } else {
        Some((false, notes.join("; ")))
    }
}

fn short(f: &CanonFact) -> String {
    let c = f.c.rsplit('}').next().unwrap_or(&f.c);
    let d: Vec<String> =
        f.d.iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    k.rsplit('}').next().unwrap_or(k),
                    v.rsplit('}').next().unwrap_or(v)
                )
            })
            .collect();
    format!(
        "{} {} {} [{}] u={} v={} dec={}{}",
        c,
        f.e,
        f.p,
        d.join(","),
        f.u.rsplit('}').next().unwrap_or(&f.u),
        f.v,
        f.dec,
        if f.nil { " nil" } else { "" }
    )
}
