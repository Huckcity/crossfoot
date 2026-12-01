//! Edge-case corpus runner: like `corpus`, plus calculation verdicts in both modes, per-run
//! severities and peak memory, for real-filing sweeps (Companies House day file, ESEF
//! report packages from filings.xbrl.org).
//!
//! usage: edge OUTDIR --list FILE [--threads N] [--cache DIR]... [--force]
//! Writes OUTDIR/<basename>.json:
//!   {"facts": [...], "errors": [codes of errors and XBRL 2.1 calc inconsistencies],
//!    "calc11": [codes of Calculation 1.1 (round) inconsistencies], "seconds": t}
//! and prints a timing summary with the process's peak resident memory.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clap::Parser;
use crossfoot::{default_resolver, path_or_uri, CalcMode, Engine, ValidateOptions};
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
    /// Re-run files that already have output.
    #[arg(long)]
    force: bool,
}

fn peak_rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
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
    let calc11 = ValidateOptions {
        xbrl21: false,
        dimensions: false,
        inline: false,
        calc: Some(CalcMode::Calc11Round),
        ..Default::default()
    };
    let t0 = Instant::now();
    let times: Vec<f64> = pool.install(|| {
        files
            .par_iter()
            .filter_map(|f| {
                let base = std::path::Path::new(f)
                    .file_name()?
                    .to_string_lossy()
                    .to_string();
                let out = a.outdir.join(format!("{}.json", base));
                if out.exists() && !a.force {
                    return None;
                }
                let t = Instant::now();
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let loaded = engine.load(&[path_or_uri(f)]);
                    let diags = engine.validate(&loaded, &ValidateOptions::default());
                    let dump = engine.dump(&loaded, &diags);
                    let load_codes: std::collections::HashSet<String> =
                        loaded.diags.iter().map(|d| d.code.to_string()).collect();
                    let c11: Vec<String> = engine
                        .validate(&loaded, &calc11)
                        .iter()
                        .filter(|d| d.is_error() && !load_codes.contains(&*d.code))
                        .map(|d| d.code.to_string())
                        .collect();
                    (dump, c11)
                }));
                let secs = t.elapsed().as_secs_f64();
                let json = match r {
                    Ok((d, c11)) => serde_json::json!({"facts": d.facts, "errors": d.errors,
                        "calc11": c11, "seconds": secs}),
                    Err(_) => serde_json::json!({"facts": [], "errors": ["crossfoot:panic"],
                        "calc11": [], "seconds": secs}),
                };
                std::fs::write(&out, json.to_string()).ok()?;
                Some(secs)
            })
            .collect()
    });
    let n = times.len();
    let total: f64 = times.iter().sum();
    println!(
        "{{\"files\":{},\"wall_seconds\":{:.2},\"mean_seconds\":{:.4},\"max_seconds\":{:.3},\"peak_rss_mb\":{},\"taxonomy_docs_cached\":{}}}",
        n,
        t0.elapsed().as_secs_f64(),
        if n > 0 { total / n as f64 } else { 0.0 },
        times.iter().cloned().fold(0.0, f64::max),
        peak_rss_kb() / 1024,
        engine.cache.len()
    );
    Ok(())
}
