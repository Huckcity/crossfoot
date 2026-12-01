//! Conformance-suite runner: runs XBRL International (and ESEF/UK) conformance suites through
//! the Crossfoot engine and scores them.
//!
//! Scores per suite:
//!   verdict — expected valid ⇔ no error diagnostics
//!   strict  — verdict, plus (when the variation names error codes) one expected code matched
//!             by local name, plus (when it names an expected output instance) identical facts.
//!
//! usage: conformance <suite> [--filter S] [--limit N] [--threads N] [--fails N] [--json OUT]
//!        conformance --list

#[path = "formula_check.rs"]
mod formula_check;
#[path = "table_check.rs"]
mod table_check;

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use clap::Parser;
use crossfoot::{default_resolver, CalcMode, Engine, ValidateOptions};
use crossfoot_core::xml::{self, Node};
use rayon::prelude::*;
use serde::Serialize;

struct Suite {
    name: &'static str,
    index: &'static str,
    mode: &'static str,
}

const SUITES: &[Suite] = &[
    Suite { name: "xbrl21", index: "XBRL-CONF-2025-07-16/XBRL-CONF-2025-07-16/xbrl.xml", mode: "xbrl21" },
    Suite { name: "dimensions", index: "XBRL-XDT-CONF-2025-09-09/XBRL-XDT-CONF-2025-09-09/xdt.xml", mode: "dimensions" },
    Suite { name: "inline", index: "inlineXBRL-1.1-conformanceSuite-2020-04-08/inlineXBRL-1.1-conformanceSuite-2020-04-08/index.xml", mode: "inline" },
    Suite { name: "formula", index: "formula-conformance-2022-07-21/formula-conformance-2022-07-21/index.xml", mode: "formula" },
    Suite { name: "table", index: "table-linkbase-conformance-2024-12-17/table-linkbase-conformance-2024-12-17/testcases-index.xml", mode: "table" },
    Suite { name: "utr", index: "utr-structure-conf-cr-2013-11-18/conf/utr-structure/index.xml", mode: "utr" },
    Suite { name: "xsd", index: "xsdtests/index.xml", mode: "xbrl21" },
    Suite { name: "esef", index: "esef_conformance_suite_2024/esef_conformance_suite_2024/index_inline_xbrl.xml", mode: "esef" },
    // XBRL Versioning 1.0: consumption = validate the shipped reports; creation = generate a
    // report from the two DTSes and compare its event kinds with the shipped report's.
    Suite { name: "versioning", index: "versioning-conformance-suite-2011-10-19/conf/consumption-testcases-index.xml", mode: "versioning" },
    Suite { name: "versioning-creation", index: "versioning-conformance-suite-2011-10-19/conf/creation-testcases-index.xml", mode: "versioning-creation" },
    Suite { name: "enumerations", index: "extensible-enumerations-CONF-2014-10-29/extensible-enumerations-CONF-2014-10-29/enumerations-index.xml", mode: "enumerations" },
];

#[derive(Parser)]
struct Args {
    suite: Option<String>,
    #[arg(long)]
    list: bool,
    #[arg(long)]
    filter: Option<String>,
    #[arg(long, default_value_t = 0)]
    limit: usize,
    #[arg(long, default_value_t = 4)]
    threads: usize,
    /// Print this many failures.
    #[arg(long, default_value_t = 25)]
    fails: usize,
    #[arg(long)]
    json: Option<PathBuf>,
    /// Root of the extracted suites.
    #[arg(long, default_value = "bench/conformance/x")]
    root: PathBuf,
    /// Extra taxonomy cache dirs.
    #[arg(long)]
    cache: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
struct Variation {
    testcase: String,
    id: String,
    name: String,
    description: String,
    /// Entry documents (readMeFirst), absolute URIs.
    entries: Vec<String>,
    expected_valid: bool,
    expected_codes: Vec<String>,
    /// Expected output instance (inline extraction / formula output).
    expected_instance: Option<String>,
    /// Codes the variation says to ignore (`<ignore-error>`).
    ignore_codes: Vec<String>,
    /// Codes the variation expects as warnings (`<warning>`): reported (as a warning or an
    /// error) for strict, without making the variation invalid.
    expected_warnings: Vec<String>,
    /// All expected outputs with their ix target (inline multi-target variations).
    expected_targets: Vec<(Option<String>, String)>,
    /// Formula parameters from `<data><parameter name= datatype= value=>` (Clark name,
    /// datatype Clark name, lexical value).
    parameters: Vec<(String, String, String)>,
    /// Raw `<result>` text for workstreams (assertion counts, table outputs).
    result_xml: String,
    /// `<versioningReport>` (data or result), absolute URI.
    versioning_report: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
struct Outcome {
    testcase: String,
    id: String,
    name: String,
    expected_valid: bool,
    expected_codes: Vec<String>,
    got_codes: Vec<String>,
    verdict_ok: bool,
    strict_ok: bool,
    note: String,
    millis: u128,
}

/// Local part of an error code: after the last `:`, then after the last `.` unless that
/// segment is a rule number (`NL.FR-NL-1.01`) — as Arelle's runner matches
/// `xbrl.efr.esef.uk.unsupportedEntryPoint` against `ESEF.UKFRC1.unsupportedEntryPoint`.
fn local_of(code: &str) -> String {
    let c = code.trim().trim_end_matches(['”', '"']);
    let c = c.rsplit(':').next().unwrap_or(c).trim();
    let last = c.rsplit('.').next().unwrap_or(c).trim();
    if last.is_empty() || last.starts_with(|ch: char| ch.is_ascii_digit()) {
        c.to_ascii_lowercase()
    } else {
        last.to_ascii_lowercase()
    }
}

fn lenient_parse(path: &Path) -> Option<xml::Document> {
    let bytes = std::fs::read(path).ok()?;
    let uri = crossfoot_core::resolve::path_to_uri(path);
    if let Ok(d) = xml::parse(&uri, &bytes, &Default::default()) {
        return Some(d);
    }
    // indexes sometimes put a comment before the XML declaration
    let s = String::from_utf8_lossy(&bytes).to_string();
    let s = match s.find("<?xml ") {
        Some(i) if i > 0 => {
            let end = s[i..].find("?>").map(|e| i + e + 2).unwrap_or(i);
            format!("{}{}", &s[..i], &s[end..])
        }
        _ => s,
    };
    xml::parse_str(&uri, &s).ok()
}

fn el_local<'a>(n: Node<'a>, local: &'a str) -> impl Iterator<Item = Node<'a>> + 'a {
    n.elements().filter(move |c| c.local() == local)
}

/// Collect testcase file paths from an index (plain `testcases` or `documentation` style).
fn testcase_files(index: &Path) -> Vec<PathBuf> {
    let Some(doc) = lenient_parse(index) else {
        return vec![];
    };
    let dir = index.parent().unwrap().to_path_buf();
    let mut out = Vec::new();
    let root = doc.document_element().unwrap();
    for n in root.descendant_elements() {
        if n.local() == "testcase" {
            if let Some(u) = n.att("uri") {
                // documentation-style: <testcases root='...'> parent supplies a root dir
                let mut base = dir.clone();
                if let Some(p) = n.parent_element() {
                    if p.local() == "testcases" {
                        if let Some(r) = p.att("root") {
                            base = base.join(r);
                        }
                    }
                }
                let p = base.join(u);
                // nested indexes
                if let Some(d) = lenient_parse(&p) {
                    if d.document_element()
                        .map(|r| r.local() == "testcases" || r.local() == "documentation")
                        .unwrap_or(false)
                    {
                        out.extend(testcase_files(&p));
                        continue;
                    }
                }
                out.push(p);
            }
        }
    }
    out
}

fn variations(tc: &Path) -> Vec<Variation> {
    let Some(doc) = lenient_parse(tc) else {
        return vec![];
    };
    let root = doc.document_element().unwrap();
    let dir = tc.parent().unwrap();
    let tcname = tc.to_string_lossy().to_string();
    let mut out = Vec::new();
    for v in el_local(root, "variation") {
        let id = v.att("id").unwrap_or("").to_string();
        let name = v.att("name").unwrap_or("").to_string();
        let description = el_local(v, "description")
            .next()
            .map(|d| d.string_value().trim().to_string())
            .unwrap_or_default();
        let mut entries = Vec::new();
        let mut all = Vec::new();
        let mut parameters = Vec::new();
        let mut versioning_report = None;
        if let Some(data) = el_local(v, "data").next() {
            for d in data.elements() {
                if d.local() == "parameter" {
                    // formula parameters supplied by the test driver: Clark name, datatype, value
                    let clark = |lex: &str| {
                        let lex = lex.trim();
                        let (p, l) = lex.split_once(':').unwrap_or(("", lex));
                        let ns = d.lookup_namespace(p).unwrap_or("");
                        if ns.is_empty() {
                            l.to_string()
                        } else {
                            format!("{{{}}}{}", ns, l)
                        }
                    };
                    if let Some(n) = d.att("name") {
                        parameters.push((
                            clark(n),
                            d.att("datatype").map(clark).unwrap_or_default(),
                            d.att("value").unwrap_or("").to_string(),
                        ));
                    }
                    continue;
                }
                let f = d.string_value().trim().to_string();
                if f.is_empty() {
                    continue;
                }
                let p = crossfoot_core::resolve::path_to_uri(&dir.join(&f));
                let kind = d.local();
                if kind == "versioningReport" {
                    versioning_report = Some(p);
                    continue;
                }
                if !matches!(
                    kind,
                    "instance" | "xsd" | "schema" | "linkbase" | "taxonomyPackage"
                ) {
                    continue;
                }
                if d.att("readMeFirst")
                    .map(|x| x.trim() == "true")
                    .unwrap_or(false)
                {
                    entries.push(p.clone());
                }
                all.push((kind.to_string(), p));
            }
        }
        if entries.is_empty() {
            // no readMeFirst: use instances, else schemas
            let inst: Vec<String> = all
                .iter()
                .filter(|(k, _)| k == "instance")
                .map(|(_, p)| p.clone())
                .collect();
            entries = if !inst.is_empty() {
                inst
            } else {
                all.iter().map(|(_, p)| p.clone()).collect()
            };
        }
        let result = el_local(v, "result").next();
        let mut expected_valid = true;
        let mut expected_codes = Vec::new();
        let mut expected_instance = None;
        let mut expected_targets = Vec::new();
        let mut result_xml = String::new();
        let mut ignore_codes = Vec::new();
        let mut expected_warnings = Vec::new();
        if let Some(r) = result {
            result_xml = r.to_xml();
            match r.att("expected").map(|s| s.trim()) {
                Some("invalid") => expected_valid = false,
                Some("valid") => expected_valid = true,
                _ => {}
            }
            for e in el_local(r, "error") {
                expected_codes.push(e.string_value().trim().to_string());
                expected_valid = false;
            }
            for e in el_local(r, "ignore-error") {
                ignore_codes.push(e.string_value().trim().to_string());
            }
            for e in el_local(r, "warning") {
                expected_warnings.push(e.string_value().trim().to_string());
            }
            for e in el_local(r, "versioningReport") {
                let f = e.string_value().trim().to_string();
                if !f.is_empty() {
                    versioning_report = Some(crossfoot_core::resolve::path_to_uri(&dir.join(f)));
                }
            }
            for i in el_local(r, "instance") {
                let f = i.string_value().trim().to_string();
                if !f.is_empty() {
                    let u = crossfoot_core::resolve::path_to_uri(&dir.join(f));
                    expected_targets
                        .push((i.att("target").map(|t| t.trim().to_string()), u.clone()));
                    expected_instance = Some(u);
                }
            }
            if r.att("expected").is_none() && expected_codes.is_empty() {
                expected_valid = true;
            }
        }
        out.push(Variation {
            testcase: tcname.clone(),
            id,
            name,
            description,
            entries,
            expected_valid,
            expected_codes,
            expected_instance,
            expected_targets,
            ignore_codes,
            expected_warnings,
            parameters,
            result_xml,
            versioning_report,
        });
    }
    out
}

fn options(mode: &str) -> ValidateOptions {
    let mut o = ValidateOptions {
        calc: Some(CalcMode::Xbrl21),
        ..Default::default()
    };
    match mode {
        "formula" => o.formula = true,
        "esef" => o.rules = vec!["esef".into()],
        "utr" => o.rules = vec!["utr".into()],
        _ => {}
    }
    o
}

fn run_one(engine: &Engine, v: &Variation, mode: &str) -> Outcome {
    let t0 = Instant::now();
    let mut opts = options(mode);
    opts.formula_parameters = v.parameters.clone();
    let res = std::panic::catch_unwind(AssertUnwindSafe(|| {
        if mode == "versioning" || mode == "versioning-creation" {
            return versioning_check(engine, v, mode);
        }
        let loaded = engine.load(&v.entries);
        let mut diags = engine.validate(&loaded, &opts);
        if mode == "enumerations" {
            // taxonomy-level enumeration checks (engine wiring proposed in WORKSTREAMS.md)
            diags.extend(crossfoot_instance::enumerations::validate_dts(&loaded.dts));
        }
        let mut note = String::new();
        let mut output_ok = true;
        if let Some(exp) = &v.expected_instance {
            if mode == "inline" {
                let _ = exp;
                for (target, uri) in &v.expected_targets {
                    let el = engine.load(std::slice::from_ref(uri));
                    let a = engine.dump(&el, &[]).facts;
                    let b: Vec<_> = loaded
                        .instances
                        .iter()
                        .filter(|i| match &i.source {
                            crossfoot_core::InstanceSource::Inline { target: t, .. } => {
                                t.as_deref() == target.as_deref()
                            }
                            _ => target.is_none(),
                        })
                        .flat_map(|i| crossfoot_core::canonical::dump(&loaded.dts, i))
                        .collect();
                    let mut b = b;
                    b.sort();
                    if a != b {
                        output_ok = false;
                        note = format!(
                            "output facts differ for target {:?}: expected {} got {}",
                            target,
                            a.len(),
                            b.len()
                        );
                        break;
                    }
                }
            }
        }
        if mode == "formula" {
            let dir = std::path::Path::new(&v.testcase)
                .parent()
                .unwrap_or(std::path::Path::new("."));
            if let Some((ok, n)) =
                formula_check::check(engine, &loaded, &v.result_xml, dir, &v.parameters)
            {
                if !ok {
                    output_ok = false;
                    note = n;
                }
            }
        }
        if mode == "table" {
            let dir = std::path::Path::new(&v.testcase)
                .parent()
                .unwrap_or(std::path::Path::new("."));
            let (extra, chk) = table_check::check(engine, &loaded, &v.result_xml, dir);
            diags.extend(extra);
            if let Some((false, n)) = chk {
                output_ok = false;
                note = n;
            }
        }
        (diags, output_ok, note)
    }));
    let millis = t0.elapsed().as_millis();
    match res {
        Ok((diags, output_ok, note)) => {
            let expected_l: Vec<String> = v.expected_codes.iter().map(|c| local_of(c)).collect();
            // an ignored code never hides an expected one with the same local name
            let ignored: Vec<String> = v
                .ignore_codes
                .iter()
                .map(|c| local_of(c))
                .filter(|c| !expected_l.contains(c))
                .collect();
            let mut got: Vec<String> = diags
                .iter()
                .filter(|d| d.is_error())
                .map(|d| d.code.to_string())
                .filter(|c| !ignored.contains(&local_of(c)))
                .collect();
            got.sort();
            got.dedup();
            // warnings carrying an expected code count for invalid variations (as in Arelle's runner)
            let warn_hit: Vec<String> = diags
                .iter()
                .filter(|d| !d.is_error())
                .map(|d| d.code.to_string())
                .filter(|c| expected_l.contains(&local_of(c)))
                .collect();
            let has_err = !got.is_empty() || (!v.expected_valid && !warn_hit.is_empty());
            let verdict_ok = has_err != v.expected_valid;
            let code_ok = v.expected_codes.is_empty() || {
                let gl: Vec<String> = got
                    .iter()
                    .chain(warn_hit.iter())
                    .map(|c| local_of(c))
                    .collect();
                expected_l.iter().any(|e| gl.contains(e))
            };
            let all_l: Vec<String> = diags.iter().map(|d| local_of(&d.code)).collect();
            let warn_ok = v
                .expected_warnings
                .iter()
                .all(|w| all_l.contains(&local_of(w)));
            let strict_ok =
                verdict_ok && code_ok && warn_ok && if v.expected_valid { output_ok } else { true };
            let mut note = note;
            if !strict_ok && note.is_empty() {
                note = diags
                    .iter()
                    .filter(|d| d.is_error())
                    .take(2)
                    .map(|d| d.to_string())
                    .collect::<Vec<_>>()
                    .join(" | ");
            }
            Outcome {
                testcase: v.testcase.clone(),
                id: v.id.clone(),
                name: v.name.clone(),
                expected_valid: v.expected_valid,
                expected_codes: v.expected_codes.clone(),
                got_codes: got,
                verdict_ok,
                strict_ok,
                note,
                millis,
            }
        }
        Err(p) => {
            let msg = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            Outcome {
                testcase: v.testcase.clone(),
                id: v.id.clone(),
                name: v.name.clone(),
                expected_valid: v.expected_valid,
                expected_codes: v.expected_codes.clone(),
                got_codes: vec!["panic".into()],
                verdict_ok: false,
                strict_ok: false,
                note: format!("panic: {}", msg),
                millis,
            }
        }
    }
}

/// Packaging repairs for the 2011 versioning suite (documented in the scoreboard notes):
/// a testcase that names its report `x-report.xml` while the file is `x_report.xml` (names
/// compared without `-`/`_` and case), and reports that use the standard versioning prefixes
/// (`verrels`, `vercb`, ..., `xbrldt`) without declaring them get the declarations added. Returns `None`
/// when no repair applies.
fn repaired_report(uri: &str) -> Option<xml::Document> {
    let path = crossfoot_core::resolve::uri_to_path(uri)?;
    let norm = |s: &str| s.replace(['-', '_'], "").to_ascii_lowercase();
    let mut real = path.clone();
    if !path.exists() {
        let want = norm(&path.file_name()?.to_string_lossy());
        real = std::fs::read_dir(path.parent()?)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .map(|n| norm(&n.to_string_lossy()) == want)
                    .unwrap_or(false)
            })?;
    }
    let text = std::fs::read_to_string(&real).ok()?;
    let real_uri = crossfoot_core::resolve::path_to_uri(&real);
    if let Ok(d) = xml::parse_str(&real_uri, &text) {
        return (real != path).then_some(d);
    }
    let decls = [
        ("ver", "http://xbrl.org/2010/versioning-base"),
        ("vercb", "http://xbrl.org/2010/versioning-concept-basic"),
        ("verce", "http://xbrl.org/2010/versioning-concept-extended"),
        (
            "verrels",
            "http://xbrl.org/2010/versioning-relationship-sets",
        ),
        ("veria", "http://xbrl.org/2010/versioning-instance-aspects"),
        ("xbrldt", "http://xbrl.org/2005/xbrldt"),
    ];
    let start = text.find("<report").or_else(|| text.find("<ver:report"))?;
    let end = start + text[start..].find('>')?;
    let head = &text[start..end];
    let mut add = String::new();
    for (p, u) in decls {
        let used = text.contains(&format!("<{}:", p)) || text.contains(&format!(" {}:", p));
        if !head.contains(&format!("xmlns:{}=", p)) && used {
            add.push_str(&format!(" xmlns:{}=\"{}\"", p, u));
        }
    }
    let fixed = format!("{}{}{}", &text[..end], add, &text[end..]);
    xml::parse_str(&real_uri, &fixed).ok()
}

/// Versioning suites. Consumption: validate the variation's versioning report. Creation:
/// generate a report from the from/to DTSes and compare the set of event kinds (local names)
/// with the shipped report's (or, when that file is missing, the `expectedEvent` parameter).
fn versioning_check(
    engine: &Engine,
    v: &Variation,
    mode: &str,
) -> (Vec<crossfoot_core::Diagnostic>, bool, String) {
    use crossfoot_core::Diagnostic;
    let Some(report) = &v.versioning_report else {
        return (
            vec![Diagnostic::error(
                "runner:noReport",
                "variation has no versioningReport",
            )],
            false,
            String::new(),
        );
    };
    if mode == "versioning" {
        let diags = match repaired_report(report) {
            Some(doc) => {
                crossfoot_versioning::validate_parsed_report(&doc, &*engine.resolver, &engine.cache)
            }
            None => crossfoot_versioning::validate_report(report, &*engine.resolver, &engine.cache),
        };
        return (diags, true, String::new());
    }
    let expected_doc = engine.cache.get_or_parse(report, &*engine.resolver).ok();
    let (from_e, to_e) = if v.entries.len() == 2 {
        (vec![v.entries[0].clone()], vec![v.entries[1].clone()])
    } else if let Some(d) = &expected_doc {
        let side = |name: &str| -> Vec<String> {
            d.document_element()
                .and_then(|r| r.elements().find(|e| e.local() == name))
                .map(|e| {
                    e.elements()
                        .filter_map(|s| {
                            s.attr(crossfoot_core::ns::XLINK, "href")
                                .map(|h| xml::resolve_uri(&s.base_uri(), h.trim()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        (side("fromDTS"), side("toDTS"))
    } else {
        return (vec![], false, "no from/to DTS".into());
    };
    let from = crossfoot_versioning::load_dts(&from_e, &*engine.resolver, &engine.cache);
    let to = crossfoot_versioning::load_dts(&to_e, &*engine.resolver, &engine.cache);
    let rep = crossfoot_versioning::generate(&from, &to, &Default::default());
    let got: std::collections::BTreeSet<String> =
        rep.events.iter().map(|e| e.kind.clone()).collect();
    let want: std::collections::BTreeSet<String> = match &expected_doc {
        Some(d) => crossfoot_versioning::report_events(d)
            .into_iter()
            .map(|(_, l)| l)
            .collect(),
        None => v
            .parameters
            .iter()
            .filter(|p| p.0 == "expectedEvent")
            .flat_map(|p| {
                p.2.split_whitespace()
                    .map(|s| s.rsplit(':').next().unwrap_or(s).to_string())
                    .collect::<Vec<_>>()
            })
            .collect(),
    };
    if got == want {
        (vec![], true, String::new())
    } else {
        (
            vec![],
            false,
            format!("events differ: expected {:?} got {:?}", want, got),
        )
    }
}

#[derive(Serialize)]
struct Report {
    suite: String,
    total: usize,
    verdict_pass: usize,
    strict_pass: usize,
    seconds: f64,
    by_area: BTreeMap<String, (usize, usize)>,
    outcomes: Vec<Outcome>,
}

pub fn main_with(packs: Vec<Arc<dyn crossfoot_core::rules::RulePack>>) -> anyhow::Result<()> {
    let args = Args::parse();
    if args.list || args.suite.is_none() {
        for s in SUITES {
            println!("{:12} {}", s.name, s.index);
        }
        return Ok(());
    }
    let name = args.suite.clone().unwrap();
    let suite = SUITES
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| anyhow::anyhow!("unknown suite {}", name))?;
    let root = std::fs::canonicalize(&args.root).unwrap_or_else(|_| args.root.clone());
    let index = root.join(suite.index);
    let t0 = Instant::now();
    let mut vars: Vec<Variation> = testcase_files(&index)
        .iter()
        .flat_map(|t| variations(t))
        .collect();
    if let Some(f) = &args.filter {
        vars.retain(|v| v.testcase.contains(f.as_str()) || v.id.contains(f.as_str()));
    }
    if args.limit > 0 {
        vars.truncate(args.limit);
    }
    if suite.mode == "utr" {
        // the UTR structure suite runs against its own registry (suite README)
        std::env::set_var(
            "CROSSFOOT_UTR",
            index
                .parent()
                .unwrap()
                .join("utr-for-structure-conformance-tests.xml"),
        );
    }
    let mut resolver = default_resolver(&args.cache);
    // taxonomy packages shipped with a suite (e.g. inline tests/schemas/*.zip)
    if let Some(dir) = index.parent() {
        for sub in ["tests/schemas", "schemas"] {
            if let Ok(rd) = std::fs::read_dir(dir.join(sub)) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().map(|x| x == "zip").unwrap_or(false) {
                        if let Ok(b) = std::fs::read(&p) {
                            let _ = resolver.add_taxonomy_package(&p.to_string_lossy(), &b);
                        }
                    }
                }
            }
        }
    }
    let engine = Arc::new(Engine::new(Arc::new(resolver)).with_rule_packs(packs));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(args.threads)
        .stack_size(64 << 20)
        .build()?;
    let outcomes: Vec<Outcome> = pool.install(|| {
        vars.par_iter()
            .map(|v| run_one(&engine, v, suite.mode))
            .collect()
    });
    let total = outcomes.len();
    let verdict_pass = outcomes.iter().filter(|o| o.verdict_ok).count();
    let strict_pass = outcomes.iter().filter(|o| o.strict_ok).count();
    let root_s = index.parent().unwrap().to_string_lossy().to_string();
    let mut by_area: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for o in &outcomes {
        let rel = o
            .testcase
            .strip_prefix(&root_s)
            .unwrap_or(&o.testcase)
            .trim_start_matches('/');
        let area = rel.split('/').take(2).collect::<Vec<_>>().join("/");
        let area = area
            .rsplit_once('/')
            .map(|(a, _)| a.to_string())
            .unwrap_or(area);
        let e = by_area.entry(area).or_default();
        e.0 += 1;
        if o.strict_ok {
            e.1 += 1;
        }
    }
    let mut fails: Vec<&Outcome> = outcomes.iter().filter(|o| !o.strict_ok).collect();
    fails.sort_by(|a, b| a.testcase.cmp(&b.testcase).then(a.id.cmp(&b.id)));
    for o in fails.iter().take(args.fails) {
        let rel = o.testcase.strip_prefix(&root_s).unwrap_or(&o.testcase);
        println!(
            "FAIL {} {} [{}] expected {} {:?} got {:?} — {}",
            rel,
            o.id,
            o.name,
            if o.expected_valid { "valid" } else { "invalid" },
            o.expected_codes,
            o.got_codes,
            o.note.chars().take(300).collect::<String>()
        );
    }
    for (a, (n, p)) in &by_area {
        println!("  {:60} {:4}/{:4}", a, p, n);
    }
    let secs = t0.elapsed().as_secs_f64();
    println!(
        "{{\"suite\":\"{}\",\"total\":{},\"verdict\":{},\"strict\":{},\"verdict_pct\":{:.2},\"strict_pct\":{:.2},\"seconds\":{:.1}}}",
        name,
        total,
        verdict_pass,
        strict_pass,
        100.0 * verdict_pass as f64 / total.max(1) as f64,
        100.0 * strict_pass as f64 / total.max(1) as f64,
        secs
    );
    if let Some(p) = &args.json {
        let r = Report {
            suite: name,
            total,
            verdict_pass,
            strict_pass,
            seconds: secs,
            by_area,
            outcomes,
        };
        std::fs::write(p, serde_json::to_string_pretty(&r)?)?;
    }
    Ok(())
}
