//! Render judge driver: presentation row trees (the judge's view) plus HTML/JSON statements.
//!
//! usage: cargo run --release -p crossfoot-render --example render -- OUTDIR [--threads N] [--html] FILE... | --list LIST
//!
//! Writes OUTDIR/<base>.pre.json ({"roles":[{"role","definition","rows":[{c,depth,pref,label}]}]},
//! the shape bench/scripts/oim_arelle.py writes for Arelle) and, with --html,
//! OUTDIR/<base>.html and OUTDIR/<base>.statements.json.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crossfoot::Engine;
use crossfoot_render::{statements, statements_with, to_html_titled, to_json, RenderOptions};
use serde_json::json;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: render OUTDIR [--threads N] [--html] FILE... | --list LIST");
        std::process::exit(2);
    }
    let out = PathBuf::from(args.remove(0));
    let mut threads = 4usize;
    let mut html = false;
    let mut files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--threads" => {
                threads = args[i + 1].parse().unwrap_or(4);
                i += 1;
            }
            "--html" => html = true,
            "--list" => {
                let text = std::fs::read_to_string(&args[i + 1]).expect("list");
                files.extend(
                    text.lines()
                        .map(|l| l.trim().to_string())
                        .filter(|l| !l.is_empty()),
                );
                i += 1;
            }
            f => files.push(f.to_string()),
        }
        i += 1;
    }
    std::fs::create_dir_all(&out).expect("outdir");
    let home = std::env::var("HOME").unwrap_or_default();
    let resolver = crossfoot::default_resolver(&[PathBuf::from(home + "/.config/arelle/cache")]);
    let engine = Engine::new(Arc::new(resolver));
    let next = AtomicUsize::new(0);
    let print = Mutex::new(());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                let Some(file) = files.get(k) else { break };
                let t0 = Instant::now();
                let base = file.rsplit('/').next().unwrap_or(file).to_string();
                let loaded = engine.load(&[crossfoot::path_or_uri(file)]);
                let Some(inst) = loaded.instances.first() else {
                    let _g = print.lock();
                    println!("{} load-error", base);
                    continue;
                };
                let t1 = Instant::now();
                let full = statements_with(&loaded.dts, inst, &RenderOptions::full());
                let roles: Vec<_> = full
                    .iter()
                    .map(|st| {
                        json!({
                            "role": st.role,
                            "definition": st.definition,
                            "rows": st.rows.iter().map(|r| json!({"c": r.concept, "depth": r.depth, "pref": r.preferred_label.clone().unwrap_or_default(), "label": r.label})).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                let render_secs = t1.elapsed().as_secs_f64();
                let _ = std::fs::write(out.join(format!("{}.pre.json", base)), serde_json::to_string(&json!({"roles": roles})).unwrap_or_default());
                let mut n_st = 0;
                if html {
                    let sts = statements(&loaded.dts, inst);
                    n_st = sts.len();
                    let name = inst
                        .facts
                        .iter()
                        .find(|f| &*f.concept.local == "EntityCurrentLegalOrRegisteredName")
                        .and_then(|f| f.value.clone())
                        .unwrap_or_else(|| "Financial statements".into());
                    let _ = std::fs::write(out.join(format!("{}.html", base)), to_html_titled(&sts, name.trim(), &base));
                    let _ = std::fs::write(out.join(format!("{}.statements.json", base)), to_json(&sts));
                }
                let _g = print.lock();
                println!("{} roles={} statements={} render={:.3}s total={:.2}s", base, full.len(), n_st, render_secs, t0.elapsed().as_secs_f64());
            });
        }
    });
}
