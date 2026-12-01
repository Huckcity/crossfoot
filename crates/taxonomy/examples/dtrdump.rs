//! Crossfoot side of the DTR/LRR coverage check (compare with bench Arelle dump): per-concept
//! type facts, label/reference roles and arcroles in use, and validation error codes.
//!
//! usage: dtrdump OUT.json ENTRY [--cache DIR]...

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use crossfoot::core::{arcrole, role, ConceptKind, Endpoint};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut caches = Vec::new();
    let mut pos = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--cache" {
            caches.push(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            pos.push(args[i].clone());
            i += 1;
        }
    }
    let engine = crossfoot::Engine::new(Arc::new(crossfoot::default_resolver(&caches)));
    let loaded = engine.load(&[crossfoot::path_or_uri(&pos[1])]);
    let diags = engine.validate(&loaded, &Default::default());
    let dts = &loaded.dts;
    let mut concepts = BTreeMap::new();
    for c in dts.concepts.values() {
        if !matches!(
            c.kind,
            ConceptKind::Item
                | ConceptKind::Tuple
                | ConceptKind::Hypercube
                | ConceptKind::Dimension
        ) {
            continue;
        }
        concepts.insert(
            c.qname.clark(),
            serde_json::json!({
                "numeric": c.is_numeric,
                "textblock": c.is_text_block,
                "type": c.type_name.as_ref().map(|t| t.clark()),
            }),
        );
    }
    let mut label_roles = BTreeSet::new();
    let mut ref_roles = BTreeSet::new();
    let mut arcroles = BTreeSet::new();
    for (k, rels) in &dts.networks {
        arcroles.insert(k.arcrole.to_string());
        for &id in rels {
            let r = dts.rel(id);
            if let Endpoint::Resource(rid) = &r.to {
                let res = dts.resource(*rid);
                if &*k.arcrole == arcrole::CONCEPT_LABEL {
                    label_roles.insert(res.role.as_deref().unwrap_or(role::LABEL).to_string());
                } else if &*k.arcrole == arcrole::CONCEPT_REFERENCE {
                    ref_roles.insert(res.role.as_deref().unwrap_or(role::REFERENCE).to_string());
                }
            }
        }
    }
    let errors: BTreeSet<String> = diags
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code.to_string())
        .collect();
    for d in diags.iter().filter(|d| d.is_error()).take(5) {
        eprintln!("{}", d);
    }
    let out = serde_json::json!({
        "concepts": concepts,
        "label_roles": label_roles,
        "reference_roles": ref_roles,
        "arcroles": arcroles,
        "errors": errors,
    });
    std::fs::write(&pos[0], serde_json::to_string_pretty(&out).unwrap()).unwrap();
    println!(
        "{} concepts; {} error codes {:?}",
        concepts.len(),
        errors.len(),
        errors
    );
}
