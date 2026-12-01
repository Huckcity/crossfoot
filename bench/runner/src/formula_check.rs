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
    let debug = std::env::var("CROSSFOOT_FORMULA_DEBUG").ok().filter(|v| {
        loaded
            .instances
            .first()
            .and_then(|i| i.docs.first())
            .map(|d| d.uri.contains(v.as_str()))
            .unwrap_or(false)
    });
    if counts.is_empty() && expected_instance.is_none() && debug.is_none() {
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
    if debug.is_some() {
        if let Some(d) = loaded.instances.first().and_then(|i| i.docs.first()) {
            eprintln!("== {}", d.uri);
        }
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
    if counts.is_empty() && expected_instance.is_none() {
        return None;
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
        let mut el = engine.load(&[exp]);
        let mut want: Vec<CanonFact> = Vec::new();
        for inst in el.instances.iter_mut() {
            resolve_typed_qnames(inst, &loaded.dts);
            want.extend(canonical::dump(&el.dts, inst));
        }
        let mut got: Vec<CanonFact> = Vec::new();
        if let Some(xml) = &result.output_instance {
            match crossfoot_core::xml::parse_str("output.xml", xml) {
                Ok(d) => {
                    let (mut inst, _) = crossfoot_instance::load_instance(Arc::new(d), &loaded.dts);
                    resolve_typed_qnames(&mut inst, &loaded.dts);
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

/// Typed dimension values compare by value: QName-valued text (`a:Earth`) as its expanded
/// name, whatever prefix each document uses, and numeric-typed text as its number (as
/// Arelle's instance comparison does with typed values).
const XS: &str = "http://www.w3.org/2001/XMLSchema";

fn resolve_typed_qnames(inst: &mut crossfoot_core::Instance, dts: &crossfoot_core::Dts) {
    let numeric = |el: &crossfoot_core::QName| {
        dts.schemas
            .element(el)
            .and_then(|e| e.type_name.as_ref())
            .and_then(|t| dts.schemas.builtin_ancestor(t))
            .map(|b| {
                dts.schemas
                    .derives_from(&b, &crossfoot_core::QName::new(XS, "decimal"))
                    || matches!(&*b.local, "float" | "double")
            })
            .unwrap_or(false)
    };
    let docs = inst.docs.clone();
    for c in inst.contexts.values_mut() {
        for d in c.dims.iter_mut() {
            if let crossfoot_core::DimValue::Typed {
                value, canonical, ..
            } = d
            {
                let Some(doc) = docs.get(value.doc as usize) else {
                    continue;
                };
                let Some(child) = doc.node(value.node).elements().next() else {
                    continue;
                };
                let mut out = String::new();
                for t in child.descendants() {
                    if let (Some(text), Some(p)) = (t.text(), t.parent_element()) {
                        let s = text.trim();
                        if numeric(p.name()) {
                            if let Ok(v) = s.parse::<f64>() {
                                out.push_str(&format!("{}", v));
                                continue;
                            }
                        }
                        match s.split_once(':') {
                            Some((pre, local)) if !s.contains(' ') => {
                                match p.lookup_namespace(pre) {
                                    Some(ns) => out.push_str(&format!("{{{}}}{}", ns, local)),
                                    None => out.push_str(s),
                                }
                            }
                            _ => out.push_str(s),
                        }
                    }
                }
                *canonical = out;
            }
        }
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
