//! Time XML parsing and inline extraction (no DTS) over a list of filings.
//!
//! usage: cargo run --release -p crossfoot-inline --example ixtime -- LISTFILE

use std::sync::Arc;
use std::time::Instant;

fn main() {
    let list = std::env::args().nth(1).expect("list file");
    let files: Vec<String> = std::fs::read_to_string(list)
        .unwrap()
        .lines()
        .map(|s| s.to_string())
        .collect();
    let (mut parse_t, mut load_t, mut worst) = (0.0, 0.0, (0.0, String::new()));
    let mut facts = 0usize;
    let mut diags = 0usize;
    for f in &files {
        let Ok(bytes) = std::fs::read(f) else {
            continue;
        };
        let t0 = Instant::now();
        let Ok(doc) = crossfoot_core::xml::parse(
            &crossfoot_core::resolve::path_to_uri(std::path::Path::new(f)),
            &bytes,
            &Default::default(),
        ) else {
            continue;
        };
        let t1 = Instant::now();
        let set = crossfoot_inline::load_document_set(vec![Arc::new(doc)]);
        let t2 = Instant::now();
        facts += set.instances.iter().map(|i| i.facts.len()).sum::<usize>();
        diags += set.diags.len();
        for d in &set.diags {
            if std::env::var("IXTIME_DIAGS").is_ok() {
                println!("{}\t{}", f.rsplit('/').next().unwrap_or(""), d);
            }
        }
        parse_t += (t1 - t0).as_secs_f64();
        let l = (t2 - t1).as_secs_f64();
        load_t += l;
        if l > worst.0 {
            worst = (l, f.clone());
        }
    }
    let n = files.len().max(1) as f64;
    println!("{} files, {} facts, {} diags; mean parse {:.4}s, mean inline load {:.4}s, worst load {:.4}s {}", files.len(), facts, diags, parse_t / n, load_t / n, worst.0, worst.1);
}
