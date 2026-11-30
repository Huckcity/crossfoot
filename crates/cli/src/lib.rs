//! `crossfoot` — validate, inspect and convert XBRL and Inline XBRL from the command line.

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use crossfoot::{default_resolver, path_or_uri, CalcMode, Engine, ValidateOptions};

#[derive(Parser)]
#[command(
    name = "crossfoot",
    version,
    about = "XBRL and Inline XBRL validation, extraction and conversion"
)]
struct Cli {
    /// Extra taxonomy cache directories (Arelle-compatible layout: <dir>/http/host/path).
    #[arg(long = "cache", global = true)]
    cache: Vec<PathBuf>,
    /// Never download taxonomies; use only local caches and packages.
    #[arg(long, global = true)]
    offline: bool,
    /// Taxonomy packages (zip) to load before resolving.
    #[arg(long = "package", global = true)]
    packages: Vec<PathBuf>,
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
        /// Filing rule packs: esef, uk, efm, utr (comma-separated).
        #[arg(long, value_delimiter = ',')]
        rules: Vec<String>,
    },
    /// Print the canonical fact dump (JSON) used by the conformance judges.
    Dump { files: Vec<String> },
    /// List facts as a table.
    Facts { files: Vec<String> },
    /// Lay out Table Linkbase tables (layout model XML) for a taxonomy or an instance (Pro).
    Table {
        files: Vec<String>,
        /// Only the table whose id or link role ends with this.
        #[arg(long)]
        table: Option<String>,
        /// Write the layout model XML here instead of standard output.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Convert to xBRL-JSON or xBRL-CSV (Pro), or from xBRL-JSON back to XBRL XML.
    Convert {
        file: String,
        /// json, csv or xml
        #[arg(long)]
        to: String,
        /// Output file (json/xml) or directory (csv); standard output when omitted (json/xml).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Render financial statements from the presentation linkbase as HTML or JSON (Pro).
    Render {
        file: String,
        /// html or json
        #[arg(long, default_value = "html")]
        format: String,
        /// Every presentation role and row, including ones without facts.
        #[arg(long)]
        all: bool,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Manage the Crossfoot Pro licence key.
    Licence {
        #[command(subcommand)]
        cmd: LicenceCmd,
    },
}

#[derive(Subcommand)]
enum LicenceCmd {
    /// Verify a key and save it to ~/.config/crossfoot/licence.key.
    Activate { key: String },
    /// Show the configured licence.
    Status,
    /// Fetch a renewed key from the licence service (after a subscription renews).
    Refresh,
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(concat!("crossfoot/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// Refresh the cached revocation list when it is stale (best effort, short timeout).
fn refresh_revocations() {
    use crossfoot_licence::RevocationList;
    let now = crossfoot_licence::now();
    if RevocationList::load_cache()
        .map(|r| !r.is_stale(now))
        .unwrap_or(false)
    {
        return;
    }
    if let Ok(resp) = http_agent().get(&crossfoot_licence::revoked_url()).call() {
        if let Ok(body) = resp.into_string() {
            if let Ok(list) = RevocationList::from_service_json(&body, now) {
                let _ = list.save_cache();
            }
        }
    }
}

fn entitlements() -> anyhow::Result<crossfoot_licence::Entitlements> {
    crossfoot_licence::Entitlements::current().map_err(|e| anyhow::anyhow!("licence: {}", e))
}

fn require(
    ent: &crossfoot_licence::Entitlements,
    f: crossfoot_licence::Feature,
) -> anyhow::Result<()> {
    ent.require(f).map_err(|m| anyhow::anyhow!(m))
}

fn who(l: &crossfoot_licence::Licence) -> String {
    let seats = format!(
        "{} {}{}",
        l.seats,
        l.tier.unit(),
        if l.seats == 1 { "" } else { "s" }
    );
    if l.email_masked.is_empty() {
        seats
    } else {
        format!("{}, {}", seats, l.email_masked)
    }
}

fn licence_cmd(cmd: LicenceCmd) -> anyhow::Result<()> {
    use crossfoot_licence::{ymd, Status};
    match cmd {
        LicenceCmd::Activate { key } => {
            let (l, path) =
                crossfoot_licence::save_key(&key).map_err(|e| anyhow::anyhow!("{}", e))?;
            println!(
                "{} licence {} ({}), paid through {}. Saved to {}.",
                l.tier.name(),
                l.id,
                who(&l),
                ymd(l.paid_through),
                path.display()
            );
        }
        LicenceCmd::Status => {
            refresh_revocations();
            let ent = entitlements()?;
            match (&ent.licence, ent.status) {
                (Some(l), Some(st)) => {
                    let s = match st {
                        Status::Active => format!("active, paid through {}", ymd(l.paid_through)),
                        Status::Grace { days_left } => format!("in grace ({} day(s) left) — run `crossfoot licence refresh` after renewal", days_left),
                        Status::Expired => format!("expired on {}", ymd(l.expires)),
                        Status::Revoked => "cancelled or refunded".to_string(),
                    };
                    println!("{} licence {} ({}): {}.", l.tier.name(), l.id, who(l), s);
                }
                _ => println!("No licence configured: Crossfoot Community (free). See https://crossfoot.dev/pricing/"),
            }
        }
        LicenceCmd::Refresh => {
            let loaded = crossfoot_licence::load_from_env_or_file()
                .map_err(|e| anyhow::anyhow!("{}", e))?
                .ok_or_else(|| {
                    anyhow::anyhow!("no licence configured; run `crossfoot licence activate <key>`")
                })?;
            let resp = http_agent()
                .post(&crossfoot_licence::refresh_url())
                .set("content-type", "text/plain")
                .send_string(loaded.licence.key());
            let body: serde_json::Value = match resp {
                Ok(r) => serde_json::from_str(&r.into_string()?)?,
                Err(ureq::Error::Status(_, r)) => {
                    let v: serde_json::Value =
                        serde_json::from_str(&r.into_string().unwrap_or_default())
                            .unwrap_or_default();
                    anyhow::bail!(
                        "{}",
                        v["error"]
                            .as_str()
                            .unwrap_or("the licence service refused the refresh")
                    );
                }
                Err(e) => anyhow::bail!("cannot reach the licence service: {}", e),
            };
            let key = body["key"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("unexpected reply from the licence service"))?;
            let (l, path) =
                crossfoot_licence::save_key(key).map_err(|e| anyhow::anyhow!("{}", e))?;
            println!(
                "Licence {} refreshed: paid through {}. Saved to {}.",
                l.id,
                ymd(l.paid_through),
                path.display()
            );
        }
    }
    Ok(())
}

/// Run the CLI with the given rule pack providers (none in the community build).
pub fn main_with(
    packs: Vec<std::sync::Arc<dyn crossfoot_core::rules::RulePack>>,
) -> anyhow::Result<()> {
    let cli = Cli::parse();
    let user_cache = std::env::var_os("CROSSFOOT_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let base = std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")
                });
            base.join("crossfoot").join("taxonomies")
        });
    let mut resolver = default_resolver(&cli.cache).with_write_cache(user_cache);
    for p in &cli.packages {
        let bytes = std::fs::read(p)?;
        resolver
            .add_taxonomy_package(&p.to_string_lossy(), &bytes)
            .map_err(|e| anyhow::anyhow!("{}: {}", p.display(), e))?;
    }
    if !cli.offline {
        resolver = resolver.with_fetcher(Box::new(|url: &str| {
            let agent = ureq::AgentBuilder::new()
                .timeout(std::time::Duration::from_secs(60))
                .user_agent(concat!("crossfoot/", env!("CARGO_PKG_VERSION")))
                .build();
            let try_get = |u: &str| -> Option<Vec<u8>> {
                let resp = agent.get(u).call().ok()?;
                let mut buf = Vec::new();
                std::io::Read::read_to_end(&mut resp.into_reader(), &mut buf).ok()?;
                Some(buf)
            };
            try_get(url).or_else(|| {
                url.strip_prefix("http://")
                    .and_then(|r| try_get(&format!("https://{}", r)))
            })
        }));
    }
    let engine = Engine::new(Arc::new(resolver)).with_rule_packs(packs);
    if let Cmd::Licence { cmd } = cli.cmd {
        return licence_cmd(cmd);
    }
    match cli.cmd {
        Cmd::Licence { .. } => unreachable!(),
        Cmd::Validate {
            files,
            json,
            calc,
            no_dimensions,
            formula,
            rules,
        } => {
            if formula || !rules.is_empty() {
                refresh_revocations();
                let ent = entitlements()?;
                if formula {
                    require(&ent, crossfoot_licence::Feature::Formula)?;
                }
                if !rules.is_empty() {
                    require(&ent, crossfoot_licence::Feature::RulePacks)?;
                }
            }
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
                rules,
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
                eprintln!(
                    "{} facts, {} DTS documents, {} concepts — {} error(s), {} other message(s)",
                    facts,
                    loaded.dts.documents.len(),
                    loaded.dts.concepts.len(),
                    errors,
                    diags.len() - errors
                );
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
        Cmd::Table { files, table, out } => {
            refresh_revocations();
            require(&entitlements()?, crossfoot_licence::Feature::Tables)?;
            let entries: Vec<String> = files.iter().map(|f| path_or_uri(f)).collect();
            let loaded = engine.load(&entries);
            let (layouts, diags) =
                crossfoot_table::render(&loaded.dts, loaded.instances.first(), table.as_deref());
            for d in loaded.diags.iter().chain(diags.iter()) {
                eprintln!("{}", d);
            }
            let xml = crossfoot_table::to_layout_xml(&layouts);
            match out {
                Some(p) => std::fs::write(&p, xml)?,
                None => println!("{}", xml),
            }
            eprintln!("{} table(s)", layouts.len());
        }
        Cmd::Convert { file, to, out } => {
            refresh_revocations();
            require(&entitlements()?, crossfoot_licence::Feature::Oim)?;
            let write = |text: String, out: &Option<PathBuf>| -> anyhow::Result<()> {
                match out {
                    Some(p) => std::fs::write(p, text)?,
                    None => println!("{}", text),
                }
                Ok(())
            };
            match to.as_str() {
                "xml" => {
                    let text = std::fs::read_to_string(&file)?;
                    // the taxonomy named in documentInfo tells typed from explicit dimensions
                    let v: serde_json::Value = serde_json::from_str(&text)?;
                    let tax: Vec<String> = v["documentInfo"]["taxonomy"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    let dts_loaded = (!tax.is_empty()).then(|| engine.load(&tax));
                    let xml =
                        crossfoot_oim::from_xbrl_json(&text, dts_loaded.as_ref().map(|l| &l.dts))
                            .map_err(|e| anyhow::anyhow!("[{}] {}", e.code, e.message))?;
                    write(xml, &out)?;
                }
                "json" | "csv" => {
                    let loaded = engine.load(&[path_or_uri(&file)]);
                    let inst = loaded
                        .instances
                        .first()
                        .ok_or_else(|| anyhow::anyhow!("no instance in {}", file))?;
                    if to == "json" {
                        let j = crossfoot_oim::to_xbrl_json(&loaded.dts, inst)
                            .map_err(|e| anyhow::anyhow!("[{}] {}", e.code, e.message))?;
                        write(j, &out)?;
                    } else {
                        let dir = out.clone().unwrap_or_else(|| PathBuf::from("."));
                        std::fs::create_dir_all(&dir)?;
                        for (name, bytes) in crossfoot_oim::to_xbrl_csv(&loaded.dts, inst)
                            .map_err(|e| anyhow::anyhow!("[{}] {}", e.code, e.message))?
                        {
                            std::fs::write(dir.join(&name), bytes)?;
                            eprintln!("wrote {}", dir.join(&name).display());
                        }
                    }
                }
                other => anyhow::bail!("unknown target format '{}': use json, csv or xml", other),
            }
        }
        Cmd::Render {
            file,
            format,
            all,
            out,
        } => {
            refresh_revocations();
            require(&entitlements()?, crossfoot_licence::Feature::Render)?;
            let loaded = engine.load(&[path_or_uri(&file)]);
            let inst = loaded
                .instances
                .first()
                .ok_or_else(|| anyhow::anyhow!("no instance in {}", file))?;
            let sts = if all {
                crossfoot_render::statements_with(
                    &loaded.dts,
                    inst,
                    &crossfoot_render::RenderOptions::full(),
                )
            } else {
                crossfoot_render::statements(&loaded.dts, inst)
            };
            let text = if format == "json" {
                crossfoot_render::to_json(&sts)
            } else {
                let name = std::path::Path::new(&file)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                crossfoot_render::to_html_titled(&sts, "Financial statements", &name)
            };
            match out {
                Some(p) => std::fs::write(&p, text)?,
                None => println!("{}", text),
            }
            eprintln!("{} statement(s)", sts.len());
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
