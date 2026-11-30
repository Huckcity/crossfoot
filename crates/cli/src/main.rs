//! `crossfoot` — validate, inspect and convert XBRL and Inline XBRL from the command line.

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use crossfoot::{default_resolver, path_or_uri, CalcMode, Engine, ValidateOptions};

#[derive(Parser)]
#[command(name = "crossfoot", version, about = "XBRL and Inline XBRL validation, extraction and conversion")]
struct Cli {
    /// Extra taxonomy cache directories (Arelle-compatible layout: <dir>/http/host/path).
    #[arg(long = "cache", global = true)]
    cache: Vec<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Validate an instance, an inline document set or a taxonomy.
    Validate {
        files: Vec<String>,
        /// Output JSON diagnostics.
        #[arg(long)]
        json: bool,
        /// Calculation mode: 21 (XBRL 2.1), 11 (Calc 1.1 round), 11t (truncate), off.
        #[arg(long, default_value = "21")]
        calc: String,
        #[arg(long)]
        no_dimensions: bool,
        #[arg(long)]
        formula: bool,
    },
    /// Print the canonical fact dump (JSON) used by the conformance judges.
    Dump {
        files: Vec<String>,
    },
    /// List facts as a table.
    Facts {
        files: Vec<String>,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let resolver = default_resolver(&cli.cache);
    let engine = Engine::new(Arc::new(resolver));
    match cli.cmd {
        Cmd::Validate { files, json, calc, no_dimensions, formula } => {
            let entries: Vec<String> = files.iter().map(|f| path_or_uri(f)).collect();
            let loaded = engine.load(&entries);
            let opts = ValidateOptions {
                dimensions: !no_dimensions,
                calc: match calc.as_str() {
                    "off" => None,
                    "11" => Some(CalcMode::Calc11Round),
                    "11t" => Some(CalcMode::Calc11Truncate),
                    _ => Some(CalcMode::Xbrl21),
                },
                formula,
                ..Default::default()
            };
            let diags = engine.validate(&loaded, &opts);
            if json {
                println!("{}", serde_json::to_string_pretty(&diags)?);
            } else {
                for d in &diags {
                    println!("{}", d);
                }
                let errors = diags.iter().filter(|d| d.is_error()).count();
                let facts: usize = loaded.instances.iter().map(|i| i.facts.len()).sum();
                eprintln!("{} facts, {} DTS documents, {} concepts — {} error(s), {} other message(s)", facts, loaded.dts.documents.len(), loaded.dts.concepts.len(), errors, diags.len() - errors);
            }
            if diags.iter().any(|d| d.is_error()) {
                std::process::exit(1);
            }
        }
        Cmd::Dump { files } => {
            let entries: Vec<String> = files.iter().map(|f| path_or_uri(f)).collect();
            let loaded = engine.load(&entries);
            let diags = engine.validate(&loaded, &ValidateOptions::default());
            let dump = engine.dump(&loaded, &diags);
            println!("{}", serde_json::to_string(&dump)?);
        }
        Cmd::Facts { files } => {
            let entries: Vec<String> = files.iter().map(|f| path_or_uri(f)).collect();
            let loaded = engine.load(&entries);
            for inst in &loaded.instances {
                for f in crossfoot::core::canonical::dump(&loaded.dts, inst) {
                    println!("{}\t{}\t{}\t{}\t{}", f.c, f.p, f.u, f.dec, f.v);
                }
            }
        }
    }
    Ok(())
}
