//! OIM judge driver: convert filings to xBRL-JSON and xBRL-CSV and check the round trip.
//!
//! usage: cargo run --release -p crossfoot-oim --example oim -- OUTDIR [--threads N] FILE... | --list LIST
//!
//! Per filing writes OUTDIR/<base>.cf.json, OUTDIR/<base>.csv/* and prints
//! `<base> facts=N json_rt=ok|diff:K csv_rt=ok|diff:K secs` (round trip = xBRL-JSON/CSV →
//! xBRL-XML → engine → canonical dump, compared with the original canonical dump).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crossfoot::core::canonical::{self, CanonFact};
use crossfoot::Engine;

fn multiset_diff(a: &[CanonFact], b: &[CanonFact]) -> (Vec<CanonFact>, Vec<CanonFact>) {
    let mut only_a = Vec::new();
    let mut only_b = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if j >= b.len() || (i < a.len() && a[i] < b[j]) {
            only_a.push(a[i].clone());
            i += 1;
        } else if i >= a.len() || b[j] < a[i] {
            only_b.push(b[j].clone());
            j += 1;
        } else {
            i += 1;
            j += 1;
        }
    }
    (only_a, only_b)
}

fn round_trip(
    engine: &Engine,
    xml: &str,
    path: &std::path::Path,
    orig: &[CanonFact],
) -> (String, String) {
    if std::fs::write(path, xml).is_err() {
        return ("write-error".into(), String::new());
    }
    let uri = crossfoot::path_or_uri(&path.to_string_lossy());
    let loaded = engine.load(&[uri]);
    let Some(inst) = loaded.instances.first() else {
        let msgs: Vec<String> = loaded
            .diags
            .iter()
            .take(3)
            .map(|d| d.message.to_string())
            .collect();
        return ("load-error".into(), msgs.join("\n"));
    };
    let back = canonical::dump(&loaded.dts, inst);
    let (a, b) = multiset_diff(orig, &back);
    if a.is_empty() && b.is_empty() {
        ("ok".into(), String::new())
    } else {
        let mut d = String::new();
        for f in a.iter().take(5) {
            d.push_str(&format!(
                "- {}\n",
                serde_json::to_string(f).unwrap_or_default()
            ));
        }
        for f in b.iter().take(5) {
            d.push_str(&format!(
                "+ {}\n",
                serde_json::to_string(f).unwrap_or_default()
            ));
        }
        (format!("diff:{}", a.len().max(b.len())), d)
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: oim OUTDIR [--threads N] FILE... | --list LIST");
        std::process::exit(2);
    }
    let out = PathBuf::from(args.remove(0));
    let mut threads = 4usize;
    let mut files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--threads" => {
                threads = args[i + 1].parse().unwrap_or(4);
                i += 1;
            }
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
                let orig = canonical::dump(&loaded.dts, inst);
                let mut notes = String::new();
                let json_rt = match crossfoot_oim::to_xbrl_json(&loaded.dts, inst) {
                    Ok(json) => {
                        let _ = std::fs::write(out.join(format!("{}.cf.json", base)), &json);
                        match crossfoot_oim::from_xbrl_json(&json, Some(&loaded.dts)) {
                            Ok(xml) => {
                                let (r, d) = round_trip(
                                    &engine,
                                    &xml,
                                    &out.join(format!("{}.rt-json.xbrl", base)),
                                    &orig,
                                );
                                notes.push_str(&d);
                                r
                            }
                            Err(e) => format!("from-error:{}", e.code),
                        }
                    }
                    Err(e) => format!("to-error:{}", e.code),
                };
                let csv_rt = match crossfoot_oim::to_xbrl_csv(&loaded.dts, inst) {
                    Ok(files) => {
                        let dir = out.join(format!("{}.csv", base));
                        let _ = std::fs::create_dir_all(&dir);
                        for (n, b) in &files {
                            let _ = std::fs::write(dir.join(n), b);
                        }
                        match crossfoot_oim::from_xbrl_csv(&files, Some(&loaded.dts)) {
                            Ok(xml) => {
                                let (r, d) = round_trip(
                                    &engine,
                                    &xml,
                                    &out.join(format!("{}.rt-csv.xbrl", base)),
                                    &orig,
                                );
                                notes.push_str(&d);
                                r
                            }
                            Err(e) => format!("from-error:{}", e.code),
                        }
                    }
                    Err(e) => format!("to-error:{}", e.code),
                };
                if !notes.is_empty() {
                    let _ = std::fs::write(out.join(format!("{}.rt-diff.txt", base)), &notes);
                }
                let _g = print.lock();
                println!(
                    "{} facts={} json_rt={} csv_rt={} {:.2}",
                    base,
                    orig.len(),
                    json_rt,
                    csv_rt,
                    t0.elapsed().as_secs_f64()
                );
            });
        }
    });
}
