//! Crossfoot in the browser. A `Session` holds the documents the page has supplied (the
//! filing, uploaded taxonomy packages, taxonomy files fetched from the mirror). `run` loads
//! and validates; when documents are missing it returns their URIs so the page can fetch
//! them and call `run` again.

pub mod api;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock};

use crossfoot::{Engine, ValidateOptions};
use crossfoot_core::resolve::{ResolveError, Resolver};
use crossfoot_core::{DimValue, Endpoint, FactKind};
use serde::Serialize;
use wasm_bindgen::prelude::*;

/// Page-supplied documents and packages (via an inner `StdResolver` with no file or
/// network access), the embedded standard schemas, and a record of what was missing.
struct PageResolver {
    inner: RwLock<crossfoot_core::StdResolver>,
    missing: Mutex<BTreeSet<String>>,
    /// URIs the page could not fetch: reported as not found (the engine's own diagnostics
    /// then say so) instead of as missing.
    unavailable: RwLock<BTreeSet<String>>,
}

impl Default for PageResolver {
    fn default() -> Self {
        let mut r = crossfoot_core::StdResolver::new();
        r.allow_files = false;
        PageResolver {
            inner: RwLock::new(r),
            missing: Mutex::new(BTreeSet::new()),
            unavailable: RwLock::new(BTreeSet::new()),
        }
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
        }
        if !self.unavailable.read().unwrap().contains(key) {
            self.missing.lock().unwrap().insert(key.to_string());
        }
        Err(ResolveError::NotFound(key.to_string()))
    }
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
    /// Index into `RunOut::documents` (the report document the fact is in).
    doc: u32,
    /// Ordinal of the ix fact element among ix:nonFraction/nonNumeric/fraction in its document.
    ord: i64,
    id: String,
    /// Context id and unit id as written in the report.
    context: String,
    unit_id: String,
    /// Indices into `RunOut::diagnostics` of the diagnostics located at this fact.
    diags: Vec<usize>,
}

#[derive(Serialize)]
struct DiagOut {
    code: String,
    severity: String,
    message: String,
    line: u32,
    uri: String,
    col: u32,
    /// Indices into `RunOut::facts` of the facts this diagnostic points at (its location or related locations).
    facts: Vec<usize>,
    /// Index into `RunOut::documents` when the location is in a report document, else -1.
    doc: i64,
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
    /// Report documents (XHTML for inline, the instance for XML), in `doc` order.
    documents: Vec<String>,
    contexts: usize,
    units: usize,
    footnotes: usize,
    /// DTS document URIs (taxonomy files actually loaded).
    dts: Vec<String>,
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
        self.resolver
            .inner
            .read()
            .unwrap()
            .add_document(uri, bytes.to_vec());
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

    /// Mark a URI the page could not fetch (the mirror refused it or the publisher has no such
    /// file); `run` then validates without it instead of listing it as missing.
    pub fn mark_unavailable(&self, uri: &str) {
        self.resolver
            .unavailable
            .write()
            .unwrap()
            .insert(uri.to_string());
    }

    /// Bytes of a document the page supplied, or of a file inside a supplied package
    /// (`pkg://<name>/<path>` as reported in `documents`), so the page can show the report.
    pub fn document_bytes(&self, uri: &str) -> Option<Vec<u8>> {
        let inner = self.resolver.inner.read().unwrap();
        if let Ok(b) = inner.fetch(uri) {
            return Some(b.to_vec());
        }
        let rest = uri.strip_prefix("pkg://")?;
        let (name, path) = rest.split_once('/')?;
        for u in inner.mem_uris() {
            if u.replace(['/', '\\', ':'], "_") != name {
                continue;
            }
            let bytes = inner.fetch(&u).ok()?;
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes[..])).ok()?;
            let mut f = zip.by_name(path).ok()?;
            let mut out = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut out).ok()?;
            return Some(out);
        }
        None
    }

    /// Load and validate. `entries` is a JSON array of URIs already added with `add_document`.
    pub fn run(&self, entries: &str) -> String {
        let t0 = now();
        let entries: Vec<String> = serde_json::from_str(entries).unwrap_or_default();
        self.resolver.missing.lock().unwrap().clear();
        self.engine.cache.forget_errors();
        let engine = &self.engine;
        let loaded = engine.load(&entries);
        let missing: Vec<String> = self
            .resolver
            .missing
            .lock()
            .unwrap()
            .iter()
            .filter(|u| u.starts_with("http"))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let out = RunOut {
                missing,
                kind: String::new(),
                facts: vec![],
                diagnostics: vec![],
                dts_documents: 0,
                concepts: 0,
                millis: now() - t0,
                documents: vec![],
                contexts: 0,
                units: 0,
                footnotes: 0,
                dts: vec![],
            };
            return serde_json::to_string(&out).unwrap();
        }
        let diags = engine.validate(&loaded, &ValidateOptions::default());
        let dts = &loaded.dts;
        let mut facts = Vec::new();
        // report documents (by URI), shared by every target instance
        let mut documents: Vec<String> = Vec::new();
        // location (uri, line, col) of each fact element → fact indices
        let mut at: HashMap<(String, u32, u32), Vec<usize>> = HashMap::new();
        let (mut contexts, mut units, mut footnotes) = (0usize, 0usize, 0usize);
        for inst in &loaded.instances {
            contexts += inst.contexts.len();
            units += inst.units.len();
            footnotes += inst.footnotes.len();
            let mut doc_index: Vec<u32> = Vec::new();
            for d in &inst.docs {
                let is_report = loaded.inline.is_none()
                    || d.document_element()
                        .map(|r| r.local() == "html")
                        .unwrap_or(false);
                let u = d.uri.to_string();
                let i = match documents.iter().position(|x| *x == u) {
                    Some(i) => i,
                    None if is_report => {
                        documents.push(u);
                        documents.len() - 1
                    }
                    None => usize::MAX,
                };
                doc_index.push(i as u32);
            }
            // ordinal of ix fact elements per document
            let mut ords: HashMap<(u32, u32), i64> = HashMap::new();
            for (di, d) in inst.docs.iter().enumerate() {
                let mut k = 0i64;
                for n in d.elements() {
                    if (n.ns() == crossfoot_core::ns::IX11 || n.ns() == crossfoot_core::ns::IX10)
                        && matches!(n.local(), "nonFraction" | "nonNumeric" | "fraction")
                    {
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
                let period = ctx
                    .map(|c| crossfoot_core::canonical::period_key(&c.period))
                    .unwrap_or_default();
                let dims = ctx
                    .map(|c| {
                        c.dims
                            .iter()
                            .map(|d| match d {
                                DimValue::Explicit {
                                    dimension, member, ..
                                } => (label(dts, dimension), label(dts, member)),
                                DimValue::Typed {
                                    dimension,
                                    canonical,
                                    ..
                                } => (label(dts, dimension), canonical.clone()),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let (doc, ord) = f
                    .node
                    .map(|fr| {
                        (
                            *doc_index.get(fr.doc as usize).unwrap_or(&0),
                            *ords.get(&(fr.doc, fr.node.0)).unwrap_or(&-1),
                        )
                    })
                    .unwrap_or((0, -1));
                if let Some(fr) = f.node {
                    if let Some(d) = inst.docs.get(fr.doc as usize) {
                        let n = d.node(fr.node);
                        let (line, col) = n.line_col();
                        at.entry((d.uri.to_string(), line, col))
                            .or_default()
                            .push(facts.len());
                    }
                }
                facts.push(FactOut {
                    concept: f.concept.clark(),
                    prefix: f.concept.local.to_string(),
                    label: label(dts, &f.concept),
                    period,
                    dims,
                    unit: inst.unit_of(f).map(unit_text).unwrap_or_default(),
                    value: f.value.clone().unwrap_or_default(),
                    display: f
                        .inline
                        .as_ref()
                        .map(|i| i.display.trim().to_string())
                        .unwrap_or_default(),
                    decimals: match f.decimals {
                        Some(crossfoot_core::Decimals::Inf) => "INF".into(),
                        Some(crossfoot_core::Decimals::N(n)) => n.to_string(),
                        None => String::new(),
                    },
                    nil: f.is_nil,
                    numeric: c.map(|c| c.is_numeric).unwrap_or(false),
                    doc: if doc == u32::MAX { 0 } else { doc },
                    ord,
                    id: f.id.as_deref().unwrap_or("").to_string(),
                    context: f.context.as_deref().unwrap_or("").to_string(),
                    unit_id: f.unit.as_deref().unwrap_or("").to_string(),
                    diags: vec![],
                });
            }
        }
        let mut diagnostics: Vec<DiagOut> = Vec::with_capacity(diags.len());
        for (di, d) in diags.iter().enumerate() {
            let mut hit: Vec<usize> = Vec::new();
            for l in d.location.iter().chain(d.related.iter()) {
                if let Some(v) = at.get(&(l.uri.to_string(), l.line, l.col)) {
                    for &i in v {
                        if !hit.contains(&i) {
                            hit.push(i);
                        }
                    }
                }
            }
            for &i in &hit {
                facts[i].diags.push(di);
            }
            let uri = d
                .location
                .as_ref()
                .map(|l| l.uri.to_string())
                .unwrap_or_default();
            diagnostics.push(DiagOut {
                code: d.code.to_string(),
                severity: format!("{:?}", d.severity).to_lowercase(),
                message: d.message.clone(),
                line: d.location.as_ref().map(|l| l.line).unwrap_or(0),
                col: d.location.as_ref().map(|l| l.col).unwrap_or(0),
                doc: documents
                    .iter()
                    .position(|x| *x == uri)
                    .map(|i| i as i64)
                    .unwrap_or(-1),
                uri,
                facts: hit,
            });
        }
        let out = RunOut {
            missing: vec![],
            kind: format!("{:?}", loaded.kind),
            facts,
            diagnostics,
            dts_documents: dts.documents.len(),
            concepts: dts.concepts.len(),
            millis: now() - t0,
            documents,
            contexts,
            units,
            footnotes,
            dts: dts.documents.iter().map(|d| d.uri.to_string()).collect(),
        };
        serde_json::to_string(&out).unwrap()
    }
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

fn unit_text(u: &crossfoot_core::Unit) -> String {
    let side = |v: &[crossfoot_core::QName]| {
        v.iter()
            .map(|q| q.local.to_string())
            .collect::<Vec<_>>()
            .join("*")
    };
    if u.denominator.is_empty() {
        side(&u.numerator)
    } else {
        format!("{}/{}", side(&u.numerator), side(&u.denominator))
    }
}

fn label(dts: &crossfoot_core::Dts, q: &crossfoot_core::QName) -> String {
    let _ = Endpoint::Concept(q.clone());
    dts.label(q, None, Some("en"))
        .unwrap_or_else(|| q.local.to_string())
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
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

// ---------------------------------------------------------------------------------------
// Taxonomy browser (versioning/taxonomy workstream)
// ---------------------------------------------------------------------------------------

#[wasm_bindgen]
impl Session {
    /// Load a taxonomy (JSON array of entry URIs) and return the URIs still missing (JSON
    /// array). Fetch them with `add_document` and call again until it returns `[]`, then
    /// `open_taxonomy`.
    pub fn taxonomy_missing(&self, entries: &str) -> String {
        let entries: Vec<String> = serde_json::from_str(entries).unwrap_or_default();
        self.resolver.missing.lock().unwrap().clear();
        self.engine.cache.forget_errors();
        let _ = self.engine.load(&entries);
        let missing: Vec<String> = self
            .resolver
            .missing
            .lock()
            .unwrap()
            .iter()
            .filter(|u| u.starts_with("http"))
            .cloned()
            .collect();
        serde_json::to_string(&missing).unwrap()
    }

    /// Load a taxonomy (JSON array of entry URIs) into a browser for search, concept details
    /// and trees.
    pub fn open_taxonomy(&self, entries: &str) -> TaxonomyBrowser {
        let entries: Vec<String> = serde_json::from_str(entries).unwrap_or_default();
        let loaded = self.engine.load(&entries);
        TaxonomyBrowser::new(loaded.dts)
    }
}

/// A loaded, indexed taxonomy. All methods return JSON.
#[wasm_bindgen]
pub struct TaxonomyBrowser {
    // `tax` borrows `*dts`; it is dropped first (see Drop)
    tax: Option<crossfoot_taxonomy::Taxonomy<'static>>,
    dts: *mut crossfoot_core::Dts,
}

impl TaxonomyBrowser {
    fn new(dts: crossfoot_core::Dts) -> TaxonomyBrowser {
        let dts = Box::into_raw(Box::new(dts));
        // SAFETY: the Dts lives on the heap until Drop, which drops `tax` before freeing it
        let r: &'static crossfoot_core::Dts = unsafe { &*dts };
        TaxonomyBrowser {
            tax: Some(crossfoot_taxonomy::Taxonomy::new(r)),
            dts,
        }
    }
    fn t(&self) -> &crossfoot_taxonomy::Taxonomy<'static> {
        self.tax.as_ref().unwrap()
    }
}

impl Drop for TaxonomyBrowser {
    fn drop(&mut self) {
        self.tax = None;
        // SAFETY: created by Box::into_raw in `new`, freed once here
        unsafe { drop(Box::from_raw(self.dts)) };
    }
}

fn opt_lang(lang: &str) -> Option<&str> {
    (!lang.is_empty()).then_some(lang)
}

#[wasm_bindgen]
impl TaxonomyBrowser {
    /// Number of concepts in the DTS.
    pub fn concept_count(&self) -> usize {
        self.t().dts.concepts.len()
    }

    /// Ranked concept search (name, labels in any language, references, documentation).
    pub fn search(&self, query: &str, limit: usize, lang: &str) -> String {
        serde_json::to_string(&self.t().search(query, limit, opt_lang(lang))).unwrap()
    }

    /// Everything about one concept (`prefix:name`, `{ns}name` or `name`); `null` if unknown.
    pub fn concept(&self, name: &str, lang: &str) -> String {
        let t = self.t();
        let d = t
            .resolve_name(name)
            .and_then(|q| t.concept(&q, opt_lang(lang)));
        serde_json::to_string(&d).unwrap()
    }

    /// Link roles with relationship counts per network kind.
    pub fn roles(&self) -> String {
        serde_json::to_string(&self.t().roles()).unwrap()
    }

    /// `presentation`, `calculation` or `definition` tree of a role (URI, suffix or definition
    /// text); `null` when the role or kind is unknown.
    pub fn tree(&self, kind: &str, role: &str, lang: &str) -> String {
        let t = self.t();
        let tree = crossfoot_taxonomy::TreeKind::parse(kind)
            .and_then(|k| t.find_role(role).map(|r| t.tree(k, &r, opt_lang(lang))));
        serde_json::to_string(&tree).unwrap()
    }
}
