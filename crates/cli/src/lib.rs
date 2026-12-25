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
        #[arg(required = true)]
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
        /// Inline XBRL target to load, as Arelle's --inlineTarget: '(default)' for the facts
        /// without a target attribute, or a target name such as DKGAAP or UKFRS. Without it,
        /// every target is validated over its own taxonomy (as Arelle with its ESEF or
        /// inline document set plugin).
        #[arg(long, value_name = "TARGET")]
        inline_target: Option<String>,
    },
    /// Print the canonical fact dump (JSON) used by the conformance judges.
    Dump {
        #[arg(required = true)]
        files: Vec<String>,
        /// Inline XBRL target to dump: '(default)' or a target name (default: every target
        /// covered by the loaded taxonomy).
        #[arg(long, value_name = "TARGET")]
        inline_target: Option<String>,
    },
    /// List facts as a table.
    Facts {
        #[arg(required = true)]
        files: Vec<String>,
    },
    /// Lay out Table Linkbase tables (layout model XML) for a taxonomy or an instance (Pro).
    Table {
        #[arg(required = true)]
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
    /// Browse, search and compare taxonomies (diff is Pro).
    Taxonomy {
        #[command(subcommand)]
        cmd: TaxonomyCmd,
    },
    /// XBRL Versioning 1.0 reports: generate from two taxonomies, validate (Pro).
    Versioning {
        #[command(subcommand)]
        cmd: VersioningCmd,
    },
}

#[derive(Subcommand)]
enum TaxonomyCmd {
    /// Search concepts by name, label (any language), reference or documentation text.
    Search {
        /// Taxonomy entry point (schema, linkbase, package zip or URL).
        entry: String,
        query: String,
        #[arg(long, default_value_t = 25)]
        limit: usize,
        /// Label language (default en).
        #[arg(long)]
        lang: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Show everything about one concept (prefix:name, {ns}name or name).
    Show {
        entry: String,
        concept: String,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List the link roles, or print the presentation/calculation/definition tree of one.
    Tree {
        entry: String,
        /// Role URI, URI suffix or part of its definition; omit to list roles.
        role: Option<String>,
        /// presentation, calculation or definition (dimensional DRS included).
        #[arg(long, default_value = "presentation")]
        kind: String,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Compare two versions of a taxonomy (Pro): concepts, labels, references, relationships, roles.
    Diff {
        old: String,
        new: String,
        /// text, json or html
        #[arg(long, default_value = "text")]
        format: String,
        #[arg(long)]
        lang: Option<String>,
        /// Compare every reference part (by default URI, URIDate and IssueDate are ignored).
        #[arg(long)]
        full_references: bool,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum VersioningCmd {
    /// Generate a versioning report from two DTSes (Pro).
    Generate {
        from: String,
        to: String,
        /// technical, business or errata
        #[arg(long, default_value = "technical")]
        assignment: String,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Validate a versioning report against its from/to DTSes (Pro).
    Validate {
        report: String,
        #[arg(long)]
        json: bool,
    },
}

fn with_target(engine: Engine, target: Option<&str>) -> Engine {
    match target {
        Some(t) => engine.with_inline_target(crossfoot::InlineTarget::parse(t)),
        None => engine,
    }
}

fn load_taxonomy(engine: &Engine, entry: &str) -> anyhow::Result<crossfoot::Loaded> {
    let loaded = engine.load(&[path_or_uri(entry)]);
    for d in loaded.load_diags().filter(|d| d.is_error()).take(5) {
        eprintln!("{}", d);
    }
    if loaded.dts.concepts.is_empty() {
        anyhow::bail!("no concepts found in {}", entry);
    }
    Ok(loaded)
}

fn taxonomy_cmd(engine: &Engine, cmd: TaxonomyCmd) -> anyhow::Result<()> {
    use crossfoot_taxonomy::{Taxonomy, TreeKind};
    match cmd {
        TaxonomyCmd::Search {
            entry,
            query,
            limit,
            lang,
            json,
        } => {
            let loaded = load_taxonomy(engine, &entry)?;
            let t = Taxonomy::new(&loaded.dts);
            let hits = t.search(&query, limit, lang.as_deref());
            if json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
            } else {
                for h in &hits {
                    println!(
                        "{:<60} {}{}",
                        h.name,
                        h.label.as_deref().unwrap_or(""),
                        if h.matched == "name" || h.matched == "label" {
                            String::new()
                        } else {
                            format!("  ({} match)", h.matched)
                        }
                    );
                }
                eprintln!("{} match(es)", hits.len());
            }
        }
        TaxonomyCmd::Show {
            entry,
            concept,
            lang,
            json,
        } => {
            let loaded = load_taxonomy(engine, &entry)?;
            let t = Taxonomy::new(&loaded.dts);
            let q = t.resolve_name(&concept).ok_or_else(|| {
                anyhow::anyhow!("no concept {} (try `crossfoot taxonomy search`)", concept)
            })?;
            let d = t.concept(&q, lang.as_deref()).unwrap();
            if json {
                println!("{}", serde_json::to_string_pretty(&d)?);
            } else {
                println!("{}  {}", d.name, d.label.as_deref().unwrap_or(""));
                println!("  namespace      {}", d.namespace);
                for (k, v) in [
                    ("kind", Some(d.kind.clone())),
                    ("type", d.type_name.clone()),
                    ("substitution", d.substitution_group.clone()),
                    ("period type", d.period_type.clone()),
                    ("balance", d.balance.clone()),
                    ("abstract", Some(d.is_abstract.to_string())),
                    ("nillable", Some(d.nillable.to_string())),
                    ("typed domain", d.typed_domain.clone()),
                    ("schema", Some(d.schema.clone())),
                ] {
                    if let Some(v) = v {
                        println!("  {:<14} {}", k, v);
                    }
                }
                println!("Labels");
                for l in &d.labels {
                    println!(
                        "  [{} {}] {}",
                        crossfoot_taxonomy::short_role(&l.role),
                        l.lang,
                        l.text
                    );
                }
                if !d.references.is_empty() {
                    println!("References");
                    for r in &d.references {
                        println!(
                            "  [{}] {}",
                            crossfoot_taxonomy::short_role(&r.role),
                            r.one_line()
                        );
                    }
                }
                for (title, rels, out) in [
                    ("Relationships out", &d.outgoing, true),
                    ("Relationships in", &d.incoming, false),
                ] {
                    if rels.is_empty() {
                        continue;
                    }
                    println!("{}", title);
                    for r in rels {
                        println!(
                            "  {:<16} {} {}{}  [{}]",
                            crossfoot_taxonomy::short_arcrole(&r.arcrole),
                            if out { "->" } else { "<-" },
                            if out { &r.to } else { &r.from },
                            r.weight
                                .map(|w| format!(" (weight {})", w))
                                .unwrap_or_default(),
                            r.role_definition.as_deref().unwrap_or(&r.link_role)
                        );
                    }
                }
            }
        }
        TaxonomyCmd::Tree {
            entry,
            role,
            kind,
            lang,
            json,
        } => {
            let loaded = load_taxonomy(engine, &entry)?;
            let t = Taxonomy::new(&loaded.dts);
            let kind = TreeKind::parse(&kind).ok_or_else(|| {
                anyhow::anyhow!(
                    "unknown tree kind '{}': use presentation, calculation or definition",
                    kind
                )
            })?;
            match role {
                None => {
                    let roles = t.roles();
                    if json {
                        println!("{}", serde_json::to_string_pretty(&roles)?);
                    } else {
                        println!("{:>5} {:>5} {:>5}  role", "pre", "cal", "def");
                        for r in &roles {
                            println!(
                                "{:>5} {:>5} {:>5}  {}  {}",
                                r.presentation,
                                r.calculation,
                                r.definition_rels,
                                r.definition.as_deref().unwrap_or(""),
                                r.uri
                            );
                        }
                    }
                }
                Some(r) => {
                    let uri = t.find_role(&r).ok_or_else(|| {
                        anyhow::anyhow!(
                            "no role matching '{}' (run without a role to list them)",
                            r
                        )
                    })?;
                    let tree = t.tree(kind, &uri, lang.as_deref());
                    if json {
                        println!("{}", serde_json::to_string_pretty(&tree)?);
                    } else {
                        print!("{}", tree.to_text());
                    }
                }
            }
        }
        TaxonomyCmd::Diff {
            old,
            new,
            format,
            lang,
            full_references,
            out,
        } => {
            refresh_revocations();
            require(&entitlements()?, crossfoot_licence::Feature::Versioning)?;
            let a = load_taxonomy(engine, &old)?;
            let b = load_taxonomy(engine, &new)?;
            let d = crossfoot_taxonomy::diff::diff_with(
                &a.dts,
                &b.dts,
                std::slice::from_ref(&old),
                std::slice::from_ref(&new),
                &crossfoot_taxonomy::diff::DiffOptions {
                    lang,
                    full_references,
                },
            );
            let text = match format.as_str() {
                "json" => serde_json::to_string_pretty(&d)?,
                "html" => {
                    let name = |s: &str| s.rsplit('/').next().unwrap_or(s).to_string();
                    crossfoot_taxonomy::diff::to_html(
                        &d,
                        &format!("{} → {}", name(&old), name(&new)),
                    )
                }
                "text" => crossfoot_taxonomy::diff::to_text(&d),
                other => anyhow::bail!("unknown format '{}': use text, json or html", other),
            };
            match out {
                Some(p) => std::fs::write(&p, text)?,
                None => print!("{}", text),
            }
            let s = &d.summary;
            eprintln!(
                "concepts +{} -{} ~{}; relationships +{} -{} moved {} changed {}; roles +{} -{}",
                s.concepts_added,
                s.concepts_removed,
                s.concepts_changed,
                s.relationships_added,
                s.relationships_removed,
                s.relationships_moved,
                s.relationships_changed,
                s.roles_added,
                s.roles_removed
            );
        }
    }
    Ok(())
}

fn versioning_cmd(engine: &Engine, cmd: VersioningCmd) -> anyhow::Result<()> {
    refresh_revocations();
    require(&entitlements()?, crossfoot_licence::Feature::Versioning)?;
    match cmd {
        VersioningCmd::Generate {
            from,
            to,
            assignment,
            out,
        } => {
            let fe = vec![path_or_uri(&from)];
            let te = vec![path_or_uri(&to)];
            let f = crossfoot_versioning::load_dts(&fe, &*engine.resolver, &engine.cache);
            let t = crossfoot_versioning::load_dts(&te, &*engine.resolver, &engine.cache);
            let report_uri = out.as_ref().map(|p| {
                let abs = std::fs::canonicalize(
                    p.parent()
                        .filter(|x| !x.as_os_str().is_empty())
                        .unwrap_or(std::path::Path::new(".")),
                )
                .map(|d| d.join(p.file_name().unwrap_or_default()))
                .unwrap_or_else(|_| p.clone());
                crossfoot::core::resolve::path_to_uri(&abs)
            });
            let rep = crossfoot_versioning::generate(
                &f,
                &t,
                &crossfoot_versioning::GenerateOptions {
                    assignment,
                    report_uri,
                },
            );
            let xml = rep.to_xml();
            match out {
                Some(p) => std::fs::write(&p, xml)?,
                None => print!("{}", xml),
            }
            for (k, n) in rep.kind_counts() {
                eprintln!("{:>6}  {}", n, k);
            }
        }
        VersioningCmd::Validate { report, json } => {
            let diags = crossfoot_versioning::validate_report(
                &path_or_uri(&report),
                &*engine.resolver,
                &engine.cache,
            );
            if json {
                println!("{}", serde_json::to_string_pretty(&diags)?);
            } else {
                for d in &diags {
                    println!("{}", d);
                }
                eprintln!("{} error(s)", diags.iter().filter(|d| d.is_error()).count());
            }
            if diags.iter().any(|d| d.is_error()) {
                std::process::exit(1);
            }
        }
    }
    Ok(())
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
        Cmd::Taxonomy { cmd } => taxonomy_cmd(&engine, cmd)?,
        Cmd::Versioning { cmd } => versioning_cmd(&engine, cmd)?,
        Cmd::Validate {
            files,
            json,
            calc,
            no_dimensions,
            formula,
            rules,
            inline_target,
        } => {
            let engine = with_target(engine, inline_target.as_deref());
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
            let facts: usize = loaded.instances.iter().map(|i| i.facts.len()).sum();
            let (dts_docs, concepts) = (loaded.dts.documents.len(), loaded.dts.concepts.len());
            let reports = loaded.reports.len();
            let diags = engine.validate_by_target(loaded, &opts);
            if json {
                println!("{}", serde_json::to_string_pretty(&diags)?);
            } else {
                for d in &diags {
                    println!("{}", d);
                }
                let errors = diags.iter().filter(|d| d.is_error()).count();
                if reports > 1 {
                    eprintln!("{} separate reports, each validated on its own", reports);
                }
                eprintln!(
                    "{} facts, {} DTS documents, {} concepts — {} error(s), {} other message(s)",
                    facts,
                    dts_docs,
                    concepts,
                    errors,
                    diags.len() - errors
                );
            }
            if diags.iter().any(|d| d.is_error()) {
                std::process::exit(1);
            }
        }
        Cmd::Dump {
            files,
            inline_target,
        } => {
            let engine = with_target(engine, inline_target.as_deref());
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
            for d in loaded.load_diags().chain(diags.iter()) {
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
