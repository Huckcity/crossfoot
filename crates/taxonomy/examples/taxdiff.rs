//! Judge helper: diff two taxonomy versions and generate the versioning report for the same
//! pair, printing both summaries so their counts can be cross-checked.
//!
//! usage: taxdiff OLD NEW [--html OUT] [--json OUT] [--text OUT] [--report OUT] [--cache DIR]...

use std::path::PathBuf;
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut pos = Vec::new();
    let mut caches = Vec::new();
    let mut outs: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--cache" {
            caches.push(PathBuf::from(&args[i + 1]));
            i += 2;
        } else if let Some(k) = a.strip_prefix("--") {
            outs.push((k.to_string(), args[i + 1].clone()));
            i += 2;
        } else {
            pos.push(a.clone());
            i += 1;
        }
    }
    let resolver = crossfoot::default_resolver(&caches);
    let engine = crossfoot::Engine::new(Arc::new(resolver));
    let t0 = std::time::Instant::now();
    let old = engine.load(&[crossfoot::path_or_uri(&pos[0])]);
    let new = engine.load(&[crossfoot::path_or_uri(&pos[1])]);
    for d in old
        .diags
        .iter()
        .chain(new.diags.iter())
        .filter(|d| d.is_error())
        .take(5)
    {
        eprintln!("{}", d);
    }
    eprintln!(
        "loaded {} / {} concepts in {:.1}s",
        old.dts.concepts.len(),
        new.dts.concepts.len(),
        t0.elapsed().as_secs_f64()
    );
    let t1 = std::time::Instant::now();
    let d = crossfoot_taxonomy::diff::diff(&old.dts, &new.dts, &pos[0..1], &pos[1..2], None);
    eprintln!("diff in {:.2}s", t1.elapsed().as_secs_f64());
    println!("{}", serde_json::to_string_pretty(&d.summary).unwrap());
    let t2 = std::time::Instant::now();
    let fs = crossfoot_versioning::side_from_dts(&old.entries, old.dts);
    let ts = crossfoot_versioning::side_from_dts(&new.entries, new.dts);
    let rep = crossfoot_versioning::generate(&fs, &ts, &Default::default());
    eprintln!("versioning report in {:.2}s", t2.elapsed().as_secs_f64());
    println!("versioning report events:");
    for (k, n) in rep.kind_counts() {
        println!("  {:>6}  {}", n, k);
    }
    for (k, path) in outs {
        let text = match k.as_str() {
            "html" => crossfoot_taxonomy::diff::to_html(&d, "Taxonomy diff"),
            "json" => serde_json::to_string_pretty(&d).unwrap(),
            "text" => crossfoot_taxonomy::diff::to_text(&d),
            "report" => rep.to_xml(),
            _ => continue,
        };
        std::fs::write(&path, text).unwrap();
    }
}
