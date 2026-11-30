//! Crossfoot in the browser. A `Session` holds the documents the page has supplied (the
//! filing, uploaded taxonomy packages, taxonomy files fetched from the mirror). `run` loads
//! and validates; when documents are missing it returns their URIs so the page can fetch
//! them and call `run` again.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock};

use crossfoot::{Engine, ValidateOptions};
use crossfoot_core::resolve::{ResolveError, Resolver};
use crossfoot_core::{DimValue, Endpoint, FactKind};
use serde::Serialize;
use wasm_bindgen::prelude::*;

include!(concat!(env!("OUT_DIR"), "/standard.rs"));

/// Page-supplied documents and packages (via an inner `StdResolver` with no file or
/// network access), the embedded standard schemas, and a record of what was missing.
struct PageResolver {
    inner: RwLock<crossfoot_core::StdResolver>,
    missing: Mutex<BTreeSet<String>>,
}

impl Default for PageResolver {
    fn default() -> Self {
        let mut r = crossfoot_core::StdResolver::new();
        r.allow_files = false;
        PageResolver { inner: RwLock::new(r), missing: Mutex::new(BTreeSet::new()) }
    }
}

impl Resolver for PageResolver {
    fn map_uri(&self, uri: &str) -> String {
        self.inner.read().unwrap().map_uri(uri)
    }
    fn fetch(&self, uri: &str) -> Result<Arc<[u8]>, ResolveError> {
        let uri = self.map_uri(uri);
        let key = uri.split('#').next().unwrap_or(&uri);
        if let Ok(b) = self.inner.read().unwrap().fetch(key) {
            return Ok(b);
        }
        let alt = key.strip_prefix("https://").map(|r| format!("http://{}", r)).or_else(|| key.strip_prefix("http://").map(|r| format!("https://{}", r)));
        if let Some(a) = &alt {
            if let Ok(b) = self.inner.read().unwrap().fetch(a) {
                return Ok(b);
            }
        }
        if let Some((_, b)) = STANDARD.iter().find(|(u, _)| *u == key || alt_eq(u, key)) {
            return Ok(Arc::from(*b));
        }
        self.missing.lock().unwrap().insert(key.to_string());
        Err(ResolveError::NotFound(key.to_string()))
    }
}

fn alt_eq(a: &str, b: &str) -> bool {
    let strip = |s: &str| s.split_once("://").map(|(_, r)| r.to_string()).unwrap_or_default();
    strip(a) == strip(b)
}

#[wasm_bindgen]
pub struct Session {
    resolver: Arc<PageResolver>,
    engine: Engine,
}

#[derive(Serialize)]
struct FactOut {
    concept: String,
    prefix: String,
    label: String,
    period: String,
    dims: Vec<(String, String)>,
    unit: String,
    value: String,
    display: String,
    decimals: String,
    nil: bool,
    numeric: bool,
    doc: u32,
    /// Ordinal of the ix fact element among ix:nonFraction/nonNumeric/fraction in its document.
    ord: i64,
    id: String,
}

#[derive(Serialize)]
struct DiagOut {
    code: String,
    severity: String,
    message: String,
    line: u32,
    uri: String,
}

#[derive(Serialize)]
struct RunOut {
    missing: Vec<String>,
    kind: String,
    facts: Vec<FactOut>,
    diagnostics: Vec<DiagOut>,
    dts_documents: usize,
    concepts: usize,
    millis: f64,
}

#[wasm_bindgen]
impl Session {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Session {
        let resolver = Arc::new(PageResolver::default());
        let engine = Engine::new(resolver.clone() as Arc<dyn Resolver>);
        Session { resolver, engine }
    }

    /// Add a document (the filing, or a fetched taxonomy file) under its absolute URI.
    pub fn add_document(&self, uri: &str, bytes: &[u8]) {
        self.resolver.inner.read().unwrap().add_document(uri, bytes.to_vec());
    }

    /// Mount a taxonomy package (zip); returns its entry points as JSON.
    pub fn add_package(&self, name: &str, bytes: &[u8]) -> Result<String, JsValue> {
        let entries = self.resolver.inner.write().unwrap().add_taxonomy_package(name, bytes).map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(serde_json::to_string(&entries).unwrap())
    }

    /// Load and validate. `entries` is a JSON array of URIs already added with `add_document`.
    pub fn run(&self, entries: &str) -> String {
        let t0 = now();
        let entries: Vec<String> = serde_json::from_str(entries).unwrap_or_default();
        self.resolver.missing.lock().unwrap().clear();
        self.engine.cache.forget_errors();
        let engine = &self.engine;
        let loaded = engine.load(&entries);
        let missing: Vec<String> = self.resolver.missing.lock().unwrap().iter().filter(|u| u.starts_with("http")).cloned().collect();
        if !missing.is_empty() {
            let out = RunOut { missing, kind: String::new(), facts: vec![], diagnostics: vec![], dts_documents: 0, concepts: 0, millis: now() - t0 };
            return serde_json::to_string(&out).unwrap();
        }
        let diags = engine.validate(&loaded, &ValidateOptions::default());
        let dts = &loaded.dts;
        let mut facts = Vec::new();
        for inst in &loaded.instances {
            // ordinal of ix fact elements per document
            let mut ords: HashMap<(u32, u32), i64> = HashMap::new();
            for (di, d) in inst.docs.iter().enumerate() {
                let mut k = 0i64;
                for n in d.elements() {
                    if (n.ns() == crossfoot_core::ns::IX11 || n.ns() == crossfoot_core::ns::IX10) && matches!(n.local(), "nonFraction" | "nonNumeric" | "fraction") {
                        ords.insert((di as u32, n.id.0), k);
                        k += 1;
                    }
                }
            }
            for f in &inst.facts {
                if f.kind != FactKind::Item {
                    continue;
                }
                let c = dts.concept(&f.concept);
                let ctx = inst.context_of(f);
                let period = ctx.map(|c| crossfoot_core::canonical::period_key(&c.period)).unwrap_or_default();
                let dims = ctx
                    .map(|c| {
                        c.dims
                            .iter()
                            .map(|d| match d {
                                DimValue::Explicit { dimension, member, .. } => (label(dts, dimension), label(dts, member)),
                                DimValue::Typed { dimension, canonical, .. } => (label(dts, dimension), canonical.clone()),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let (doc, ord) = f.node.map(|fr| (fr.doc, *ords.get(&(fr.doc, fr.node.0)).unwrap_or(&-1))).unwrap_or((0, -1));
                facts.push(FactOut {
                    concept: f.concept.clark(),
                    prefix: f.concept.local.to_string(),
                    label: label(dts, &f.concept),
                    period,
                    dims,
                    unit: inst.unit_of(f).map(|u| u.numerator.iter().map(|q| q.local.to_string()).collect::<Vec<_>>().join("*")).unwrap_or_default(),
                    value: f.value.clone().unwrap_or_default(),
                    display: f.inline.as_ref().map(|i| i.display.trim().to_string()).unwrap_or_default(),
                    decimals: match f.decimals {
                        Some(crossfoot_core::Decimals::Inf) => "INF".into(),
                        Some(crossfoot_core::Decimals::N(n)) => n.to_string(),
                        None => String::new(),
                    },
                    nil: f.is_nil,
                    numeric: c.map(|c| c.is_numeric).unwrap_or(false),
                    doc,
                    ord,
                    id: f.id.as_deref().unwrap_or("").to_string(),
                });
            }
        }
        let diagnostics = diags
            .iter()
            .map(|d| DiagOut {
                code: d.code.to_string(),
                severity: format!("{:?}", d.severity).to_lowercase(),
                message: d.message.clone(),
                line: d.location.as_ref().map(|l| l.line).unwrap_or(0),
                uri: d.location.as_ref().map(|l| l.uri.to_string()).unwrap_or_default(),
            })
            .collect();
        let out = RunOut {
            missing: vec![],
            kind: format!("{:?}", loaded.kind),
            facts,
            diagnostics,
            dts_documents: dts.documents.len(),
            concepts: dts.concepts.len(),
            millis: now() - t0,
        };
        serde_json::to_string(&out).unwrap()
    }
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

fn label(dts: &crossfoot_core::Dts, q: &crossfoot_core::QName) -> String {
    let _ = Endpoint::Concept(q.clone());
    dts.label(q, None, Some("en")).unwrap_or_else(|| q.local.to_string())
}

#[cfg(target_arch = "wasm32")]
fn now() -> f64 {
    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = Date)]
        fn now() -> f64;
    }
    now()
}

#[cfg(not(target_arch = "wasm32"))]
fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}
