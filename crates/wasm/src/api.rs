//! Crossfoot as a hosted API. Same fetch loop as the browser `Session` (`run` returns the
//! taxonomy URIs it still needs; the host fetches them through its allow-listed mirror and
//! calls `run` again), with an API-shaped result, and built to be long-lived: one `ApiEngine`
//! serves many validations, so the parsed taxonomy stays in the engine's document cache and
//! each later filing on the same taxonomy only parses its own files.
//!
//! Isolation rules for the host (the hosted API follows them):
//! - each validation adds its upload under a fresh unguessable prefix
//!   (`file:///upload/<random>/<name>`) and calls `drop_uploads(prefix)` when done;
//! - taxonomy packages and report packages (zip) go to a single-use `ApiEngine`, never a shared
//!   one, because a package's catalog adds URI remappings that would apply to later filings;
//! - only files fetched from taxonomy publishers go through `add_document`.
//!
//! Taxonomy bytes the host supplies are dropped as soon as they are parsed (the document cache
//! keeps the parsed form).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock};

use crossfoot::{CalcMode, Engine, ValidateOptions};
use crossfoot_core::resolve::{ResolveError, Resolver};
use crossfoot_core::{canonical, Diagnostic, Severity};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

struct ApiResolver {
    /// Embedded standard schemas and mounted packages.
    inner: RwLock<crossfoot_core::StdResolver>,
    /// Uploaded files, by URI, until the host drops them.
    uploads: RwLock<HashMap<String, Arc<[u8]>>>,
    /// Taxonomy files supplied by the host, consumed by the first fetch.
    pending: Mutex<HashMap<String, Arc<[u8]>>>,
    missing: Mutex<BTreeSet<String>>,
    unavailable: RwLock<BTreeSet<String>>,
    /// Documents asked for again after they were consumed (the host supplies them again).
    refetched: Mutex<usize>,
    consumed: Mutex<BTreeSet<String>>,
}

impl ApiResolver {
    fn new() -> Self {
        let mut r = crossfoot_core::StdResolver::new();
        r.allow_files = false;
        r.add_remap("http://xbrl.org/", "http://www.xbrl.org/");
        r.add_remap("https://xbrl.org/", "https://www.xbrl.org/");
        ApiResolver {
            inner: RwLock::new(r),
            uploads: RwLock::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            missing: Mutex::new(BTreeSet::new()),
            unavailable: RwLock::new(BTreeSet::new()),
            refetched: Mutex::new(0),
            consumed: Mutex::new(BTreeSet::new()),
        }
    }

    fn take(&self, key: &str) -> Option<Arc<[u8]>> {
        let b = self.pending.lock().unwrap().remove(key)?;
        self.consumed.lock().unwrap().insert(key.to_string());
        Some(b)
    }
}

impl Resolver for ApiResolver {
    fn map_uri(&self, uri: &str) -> String {
        self.inner.read().unwrap().map_uri(uri)
    }
    fn fetch(&self, uri: &str) -> Result<Arc<[u8]>, ResolveError> {
        let uri = self.map_uri(uri);
        let key = uri.split('#').next().unwrap_or(&uri);
        if let Some(b) = self.uploads.read().unwrap().get(key) {
            return Ok(b.clone());
        }
        if let Ok(b) = self.inner.read().unwrap().fetch(key) {
            return Ok(b);
        }
        if let Some(b) = self.take(key) {
            return Ok(b);
        }
        let alt = key
            .strip_prefix("https://")
            .map(|r| format!("http://{}", r))
            .or_else(|| {
                key.strip_prefix("http://")
                    .map(|r| format!("https://{}", r))
            });
        if let Some(a) = &alt {
            if let Ok(b) = self.inner.read().unwrap().fetch(a) {
                return Ok(b);
            }
            if let Some(b) = self.take(a) {
                return Ok(b);
            }
        }
        if !self.unavailable.read().unwrap().contains(key) {
            if self.consumed.lock().unwrap().contains(key) {
                *self.refetched.lock().unwrap() += 1;
            }
            self.missing.lock().unwrap().insert(key.to_string());
        }
        Err(ResolveError::NotFound(key.to_string()))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ApiOptions {
    /// "21" (XBRL 2.1, default), "11" (Calculation 1.1, round), "11t" (truncate), "off".
    calc: Option<String>,
    /// Include the canonical facts in the result.
    facts: bool,
    /// Dimensions validation (default on).
    dimensions: Option<bool>,
}

#[derive(Serialize)]
struct ApiLocation {
    uri: String,
    line: u32,
    col: u32,
}

#[derive(Serialize)]
struct ApiDiagnostic {
    code: String,
    severity: Severity,
    message: String,
    location: Option<ApiLocation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    related: Vec<ApiLocation>,
}

#[derive(Serialize, Default)]
struct ApiCounts {
    facts: usize,
    errors: usize,
    inconsistencies: usize,
    warnings: usize,
    info: usize,
    instances: usize,
    contexts: usize,
    units: usize,
    footnotes: usize,
    dts_documents: usize,
    concepts: usize,
}

#[derive(Serialize)]
struct ApiFact<'a> {
    concept: &'a str,
    entity: &'a str,
    period: &'a str,
    dimensions: &'a std::collections::BTreeMap<String, String>,
    unit: &'a str,
    value: &'a str,
    decimals: &'a str,
    nil: bool,
    #[serde(skip_serializing_if = "str::is_empty")]
    lang: &'a str,
}

#[derive(Serialize)]
struct ApiOut<'a> {
    /// Taxonomy URIs the host still has to supply; when non-empty nothing else is filled in.
    missing: Vec<String>,
    kind: String,
    /// "valid" (no errors or inconsistencies), "inconsistent" (calculation or assertion
    /// inconsistencies only), "invalid" (at least one error).
    verdict: &'static str,
    counts: ApiCounts,
    diagnostics: Vec<ApiDiagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    facts: Option<Vec<ApiFact<'a>>>,
    engine_ms: f64,
    refetched: usize,
}

fn loc(l: &crossfoot_core::Location) -> ApiLocation {
    ApiLocation {
        uri: l.uri.to_string(),
        line: l.line,
        col: l.col,
    }
}

/// The hosted API's engine: many validations, one taxonomy cache.
#[wasm_bindgen]
pub struct ApiEngine {
    resolver: Arc<ApiResolver>,
    engine: Engine,
}

impl Default for ApiEngine {
    fn default() -> Self {
        ApiEngine::new()
    }
}

#[wasm_bindgen]
impl ApiEngine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> ApiEngine {
        let resolver = Arc::new(ApiResolver::new());
        let engine = Engine::new(resolver.clone() as Arc<dyn Resolver>);
        ApiEngine { resolver, engine }
    }

    /// Add an uploaded file under its URI (use a fresh random prefix per validation).
    pub fn add_upload(&self, uri: &str, bytes: &[u8]) {
        self.resolver
            .uploads
            .write()
            .unwrap()
            .insert(uri.to_string(), Arc::from(bytes.to_vec()));
    }

    /// Forget every upload whose URI starts with `prefix` (call when a validation is done).
    pub fn drop_uploads(&self, prefix: &str) {
        self.resolver
            .uploads
            .write()
            .unwrap()
            .retain(|k, _| !k.starts_with(prefix));
    }

    /// Parsed documents held in the cache (the host recycles the engine when this grows).
    pub fn cached_documents(&self) -> usize {
        self.engine.cache.len()
    }

    /// Add a taxonomy file fetched by the host; it is dropped once the engine has parsed it.
    pub fn add_document(&self, uri: &str, bytes: &[u8]) {
        self.resolver
            .pending
            .lock()
            .unwrap()
            .insert(uri.to_string(), Arc::from(bytes.to_vec()));
    }

    /// Mount a taxonomy package (zip); returns its entry points as JSON.
    pub fn add_package(&self, name: &str, bytes: &[u8]) -> Result<String, JsValue> {
        let entries = self
            .resolver
            .inner
            .write()
            .unwrap()
            .add_taxonomy_package(name, bytes)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(serde_json::to_string(&entries).unwrap())
    }

    /// Load and validate. `entries`: JSON array of upload URIs; `options`: JSON
    /// `{"calc": "21"|"11"|"11t"|"off", "facts": bool, "dimensions": bool}`; `unavailable`:
    /// JSON array of URIs this validation could not fetch (validate without them instead of
    /// listing them as missing). Synchronous, so validations sharing the engine never interleave.
    pub fn run(&self, entries: &str, options: &str, unavailable: &str) -> String {
        let t0 = now();
        let entries: Vec<String> = serde_json::from_str(entries).unwrap_or_default();
        let opts: ApiOptions = serde_json::from_str(options).unwrap_or_default();
        let unavailable: Vec<String> = serde_json::from_str(unavailable).unwrap_or_default();
        *self.resolver.unavailable.write().unwrap() = unavailable.into_iter().collect();
        *self.resolver.refetched.lock().unwrap() = 0;
        self.resolver.missing.lock().unwrap().clear();
        self.engine.cache.forget_errors();
        let loaded = self.engine.load(&entries);
        // supplied but not asked for (e.g. the other scheme of a URI): don't keep it around
        self.resolver.pending.lock().unwrap().clear();
        let missing: Vec<String> = self
            .resolver
            .missing
            .lock()
            .unwrap()
            .iter()
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
            .cloned()
            .collect();
        let refetched = *self.resolver.refetched.lock().unwrap();
        if !missing.is_empty() {
            let out = ApiOut {
                missing,
                kind: String::new(),
                verdict: "",
                counts: ApiCounts::default(),
                diagnostics: vec![],
                facts: None,
                engine_ms: now() - t0,
                refetched,
            };
            return serde_json::to_string(&out).unwrap();
        }
        let vopts = ValidateOptions {
            dimensions: opts.dimensions.unwrap_or(true),
            calc: match opts.calc.as_deref() {
                Some("off") => None,
                Some("11") => Some(CalcMode::Calc11Round),
                Some("11t") => Some(CalcMode::Calc11Truncate),
                _ => Some(CalcMode::Xbrl21),
            },
            ..Default::default()
        };
        let diags: Vec<Diagnostic> = self.engine.validate(&loaded, &vopts);
        let mut counts = ApiCounts {
            instances: loaded.instances.len(),
            dts_documents: loaded.dts.documents.len(),
            concepts: loaded.dts.concepts.len(),
            ..Default::default()
        };
        for inst in &loaded.instances {
            counts.contexts += inst.contexts.len();
            counts.units += inst.units.len();
            counts.footnotes += inst.footnotes.len();
        }
        for d in &diags {
            match d.severity {
                Severity::Error => counts.errors += 1,
                Severity::Inconsistency => counts.inconsistencies += 1,
                Severity::Warning => counts.warnings += 1,
                Severity::Info => counts.info += 1,
            }
        }
        let canon: Vec<canonical::CanonFact> = loaded
            .instances
            .iter()
            .flat_map(|inst| canonical::dump(&loaded.dts, inst))
            .collect();
        counts.facts = canon.len();
        let facts = opts.facts.then(|| {
            canon
                .iter()
                .map(|f| ApiFact {
                    concept: &f.c,
                    entity: &f.e,
                    period: &f.p,
                    dimensions: &f.d,
                    unit: &f.u,
                    value: &f.v,
                    decimals: &f.dec,
                    nil: f.nil,
                    lang: &f.lang,
                })
                .collect()
        });
        let verdict = if counts.errors > 0 {
            "invalid"
        } else if counts.inconsistencies > 0 {
            "inconsistent"
        } else {
            "valid"
        };
        let out = ApiOut {
            missing: vec![],
            kind: format!("{:?}", loaded.kind),
            verdict,
            counts,
            diagnostics: diags
                .iter()
                .map(|d| ApiDiagnostic {
                    code: d.code.to_string(),
                    severity: d.severity,
                    message: d.message.clone(),
                    location: d.location.as_ref().map(loc),
                    related: d.related.iter().map(loc).collect(),
                })
                .collect(),
            facts,
            engine_ms: now() - t0,
            refetched,
        };
        serde_json::to_string(&out).unwrap()
    }
}

#[cfg(target_arch = "wasm32")]
fn now() -> f64 {
    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = Date, js_name = now)]
        fn date_now() -> f64;
    }
    date_now()
}

#[cfg(not(target_arch = "wasm32"))]
fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAX: &str = r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
  targetNamespace="http://example.com/t" elementFormDefault="qualified">
  <xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
  <xs:element name="A" id="t_A" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant"/>
</xs:schema>"#;

    const INST: &str = r#"<?xml version="1.0"?>
<xbrli:xbrl xmlns:xbrli="http://www.xbrl.org/2003/instance" xmlns:link="http://www.xbrl.org/2003/linkbase"
  xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:t="http://example.com/t" xmlns:iso4217="http://www.xbrl.org/2003/iso4217">
  <link:schemaRef xlink:type="simple" xlink:href="http://example.com/t.xsd"/>
  <xbrli:context id="c"><xbrli:entity><xbrli:identifier scheme="http://example.com">X</xbrli:identifier></xbrli:entity>
    <xbrli:period><xbrli:instant>2026-01-01</xbrli:instant></xbrli:period></xbrli:context>
  <xbrli:unit id="u"><xbrli:measure>iso4217:GBP</xbrli:measure></xbrli:unit>
  <t:A contextRef="c" unitRef="u" decimals="0">100</t:A>
</xbrli:xbrl>"#;

    fn run(e: &ApiEngine, entry: &str, unavailable: &str) -> serde_json::Value {
        serde_json::from_str(&e.run(
            &format!("[\"{}\"]", entry),
            r#"{"facts":true}"#,
            unavailable,
        ))
        .unwrap()
    }

    #[test]
    fn fetch_loop_cache_and_upload_isolation() {
        let e = ApiEngine::new();
        let a = "file:///upload/aaaa/a.xbrl";
        e.add_upload(a, INST.as_bytes());
        // round 1: the taxonomy is missing; the host fetches it and runs again
        let r = run(&e, a, "[]");
        assert_eq!(
            r["missing"],
            serde_json::json!(["http://example.com/t.xsd"])
        );
        e.add_document("http://example.com/t.xsd", TAX.as_bytes());
        let r = run(&e, a, "[]");
        assert_eq!(r["missing"], serde_json::json!([]));
        assert_eq!(r["verdict"], "valid", "{}", r["diagnostics"]);
        assert_eq!(r["counts"]["facts"], 1);
        assert_eq!(r["facts"][0]["value"], "100");
        // the supplied bytes were consumed; the parsed taxonomy stays cached for the next filing
        assert!(e.resolver.pending.lock().unwrap().is_empty());
        let b = "file:///upload/bbbb/b.xbrl";
        e.add_upload(b, INST.as_bytes());
        let r = run(&e, b, "[]");
        assert_eq!(r["missing"], serde_json::json!([]));
        assert_eq!(r["refetched"], 0);
        assert_eq!(r["counts"]["facts"], 1);
        // a dropped upload is gone for good; other uploads stay
        e.drop_uploads("file:///upload/aaaa/");
        assert!(e.resolver.uploads.read().unwrap().get(a).is_none());
        assert!(e.resolver.uploads.read().unwrap().get(b).is_some());
    }

    #[test]
    fn unavailable_files_are_validated_without() {
        let e = ApiEngine::new();
        let a = "file:///upload/cccc/a.xbrl";
        e.add_upload(a, INST.as_bytes());
        let r = run(&e, a, r#"["http://example.com/t.xsd"]"#);
        assert_eq!(r["missing"], serde_json::json!([]));
        assert_eq!(r["verdict"], "invalid");
        assert!(r["counts"]["errors"].as_u64().unwrap() > 0);
    }
}
