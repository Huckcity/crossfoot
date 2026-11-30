//! Corpus dumper: canonical fact dumps for many filings, sharing one taxonomy cache.
//!
//! usage: corpus OUTDIR --list FILE [--threads N] [--cache DIR]...
//! Writes OUTDIR/<basename>.json in the shape of bench/scripts/arelle_dump.py and prints
//! a timing summary.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clap::Parser;
use crossfoot::{default_resolver, path_or_uri, Engine, ValidateOptions};
use rayon::prelude::*;

#[derive(Parser)]
struct Args {
    outdir: PathBuf,
    #[arg(long)]
    list: PathBuf,
    #[arg(long, default_value_t = 4)]
    threads: usize,
    #[arg(long)]
    cache: Vec<PathBuf>,
    /// Re-dump files that already have output.
    #[arg(long)]
    force: bool,
}

fn main() -> anyhow::Result<()> {
    let a = Args::parse();
    std::fs::create_dir_all(&a.outdir)?;
    let files: Vec<String> = std::fs::read_to_string(&a.list)?
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let engine = Arc::new(Engine::new(Arc::new(default_resolver(&a.cache))));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(a.threads)
        .stack_size(64 << 20)
        .build()?;
    let t0 = Instant::now();
    let times: Vec<f64> = pool.install(|| {
        files
            .par_iter()
            .filter_map(|f| {
                let base = std::path::Path::new(f).file_name()?.to_string_lossy().to_string();
                let out = a.outdir.join(format!("{}.json", base));
                if out.exists() && !a.force {
                    return None;
                }
                let t = Instant::now();
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let loaded = engine.load(&[path_or_uri(f)]);
                    let diags = engine.validate(&loaded, &ValidateOptions::default());
                    engine.dump(&loaded, &diags)
                }));
                let secs = t.elapsed().as_secs_f64();
                let json = match r {
                    Ok(d) => serde_json::json!({"facts": d.facts, "errors": d.errors, "seconds": secs}),
                    Err(_) => serde_json::json!({"facts": [], "errors": ["crossfoot:panic"], "seconds": secs}),
                };
                std::fs::write(&out, json.to_string()).ok()?;
                Some(secs)
            })
            .collect()
    });
    let n = times.len();
    let total: f64 = times.iter().sum();
    println!(
        "{{\"files\":{},\"wall_seconds\":{:.2},\"mean_seconds\":{:.4},\"max_seconds\":{:.3},\"taxonomy_docs_cached\":{}}}",
        n,
        t0.elapsed().as_secs_f64(),
        if n > 0 { total / n as f64 } else { 0.0 },
        times.iter().cloned().fold(0.0, f64::max),
        engine.cache.len()
    );
    Ok(())
}
