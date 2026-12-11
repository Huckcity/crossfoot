//! Resolving URIs to bytes: local files, URI remapping, taxonomy packages (zip with
//! `META-INF/catalog.xml`), Arelle-compatible HTTP cache directories, in-memory documents
//! (browser/wasm) and an optional network fetcher supplied by the host (CLI/server).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use crate::xml::{self, Document, ParseOptions, XmlError};

#[derive(Clone, Debug)]
pub enum ResolveError {
    NotFound(String),
    Io(String),
    Blocked(String),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::NotFound(u) => write!(f, "not found: {}", u),
            ResolveError::Io(m) => write!(f, "I/O error: {}", m),
            ResolveError::Blocked(u) => write!(f, "network access disabled: {}", u),
        }
    }
}

pub trait Resolver: Send + Sync {
    /// Fetch the bytes for an absolute URI (after `map_uri`).
    fn fetch(&self, uri: &str) -> Result<Arc<[u8]>, ResolveError>;
    /// Apply catalog / remapping rules. Identity by default.
    fn map_uri(&self, uri: &str) -> String {
        uri.to_string()
    }
}

pub type Fetcher = dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync;

/// The standard resolver.
#[derive(Default)]
pub struct StdResolver {
    /// (prefix, replacement) applied in order, longest prefix first.
    remaps: Vec<(String, String)>,
    /// In-memory documents keyed by URI (taxonomy package entries, uploads).
    mem: RwLock<HashMap<String, Arc<[u8]>>>,
    /// Arelle-style cache roots: `<root>/http/host/path`, `<root>/https/host/path`.
    cache_dirs: Vec<PathBuf>,
    /// Optional network fetch (host-provided); results are written to the first cache dir.
    fetcher: Option<Box<Fetcher>>,
    /// Where fetched documents are written (Arelle layout). Defaults to no write-back.
    write_cache: Option<PathBuf>,
    pub allow_files: bool,
}

impl StdResolver {
    pub fn new() -> Self {
        StdResolver {
            allow_files: true,
            ..Default::default()
        }
    }
    pub fn with_cache_dir(mut self, p: impl Into<PathBuf>) -> Self {
        self.cache_dirs.push(p.into());
        self
    }
    pub fn with_fetcher(mut self, f: Box<Fetcher>) -> Self {
        self.fetcher = Some(f);
        self
    }
    /// Directory that downloaded documents are written to (also searched on lookup).
    pub fn with_write_cache(mut self, p: impl Into<PathBuf>) -> Self {
        let p = p.into();
        if !self.cache_dirs.contains(&p) {
            self.cache_dirs.push(p.clone());
        }
        self.write_cache = Some(p);
        self
    }
    pub fn add_remap(&mut self, prefix: &str, replacement: &str) {
        self.remaps
            .push((prefix.to_string(), replacement.to_string()));
        self.remaps.sort_by_key(|r| std::cmp::Reverse(r.0.len()));
    }
    pub fn add_document(&self, uri: &str, bytes: Vec<u8>) {
        self.mem
            .write()
            .unwrap()
            .insert(uri.to_string(), Arc::from(bytes));
    }
    /// Load a taxonomy package (zip). Entries are mounted under a synthetic `pkg:` base and
    /// the package catalog's rewriteURI rules are added as remaps. Returns the entry points
    /// declared in `taxonomyPackage.xml` (if any).
    pub fn add_taxonomy_package(
        &mut self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<String>, ResolveError> {
        let entries = read_zip_entries(bytes)?;
        let base = format!("pkg://{}/", name.replace(['/', '\\', ':'], "_"));
        let mut catalog: Option<(String, Vec<u8>)> = None;
        let mut tpx: Option<(String, Vec<u8>)> = None;
        for (name, buf) in entries {
            // '#' and '%' in member names would otherwise read as a fragment / escape
            let path = name
                .replace('\\', "/")
                .replace('%', "%25")
                .replace('#', "%23");
            if path.ends_with("META-INF/catalog.xml") {
                catalog = Some((path.clone(), buf.clone()));
            } else if path.ends_with("META-INF/taxonomyPackage.xml") {
                tpx = Some((path.clone(), buf.clone()));
            }
            self.mem
                .write()
                .unwrap()
                .insert(format!("{}{}", base, path), Arc::from(buf));
        }
        if let Some((cpath, cbytes)) = catalog {
            let curi = format!("{}{}", base, cpath);
            if let Ok(doc) = xml::parse(&curi, &cbytes, &ParseOptions::default()) {
                for n in doc.elements() {
                    if n.local() == "rewriteURI" {
                        if let (Some(s), Some(p)) =
                            (n.att("uriStartString"), n.att("rewritePrefix"))
                        {
                            let target = xml::resolve_uri(&n.base_uri(), p);
                            self.add_remap(s, &target);
                        }
                    }
                }
            }
        }
        let mut entries = Vec::new();
        if let Some((tpath, tbytes)) = tpx {
            let turi = format!("{}{}", base, tpath);
            if let Ok(doc) = xml::parse(&turi, &tbytes, &ParseOptions::default()) {
                for n in doc.elements() {
                    if n.local() == "entryPointDocument" {
                        if let Some(h) = n.att("href") {
                            entries.push(self.map_uri(&xml::resolve_uri(&n.base_uri(), h)));
                        }
                    }
                }
            }
        }
        Ok(entries)
    }

    /// URIs of every in-memory document (package entries and added documents).
    pub fn mem_uris(&self) -> Vec<String> {
        let mut v: Vec<String> = self.mem.read().unwrap().keys().cloned().collect();
        v.sort();
        v
    }

    fn cache_paths(&self, uri: &str) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let rest = if let Some(r) = uri.strip_prefix("http://") {
            r
        } else if let Some(r) = uri.strip_prefix("https://") {
            r
        } else {
            return out;
        };
        let rest = rest.split('#').next().unwrap_or(rest);
        for d in &self.cache_dirs {
            out.push(d.join("http").join(rest));
            out.push(d.join("https").join(rest));
        }
        out
    }
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let u = uri.split('#').next().unwrap_or(uri);
    if let Some(p) = u.strip_prefix("file://") {
        let p = percent_encoding::percent_decode_str(p)
            .decode_utf8_lossy()
            .to_string();
        return Some(PathBuf::from(file_uri_path(&p, cfg!(windows))));
    }
    if u.starts_with('/') {
        return Some(PathBuf::from(u));
    }
    if !xml::has_scheme(u) {
        return Some(PathBuf::from(u));
    }
    None
}

/// The local path for what follows `file://` in a URI. On Windows `/C:/x` is the drive path
/// `C:/x` and `host/share/x` is the UNC path `//host/share/x`.
fn file_uri_path(rest: &str, windows: bool) -> String {
    if windows {
        let b = rest.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
            return rest[1..].to_string();
        }
        if !rest.is_empty() && !rest.starts_with('/') {
            return format!("//{}", rest);
        }
    }
    rest.to_string()
}

pub fn path_to_uri(p: &Path) -> String {
    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    path_str_to_uri(&abs.to_string_lossy())
}

/// The `file://` URI for an absolute path. `canonicalize` on Windows returns verbatim paths
/// (`\\?\C:\x`, `\\?\UNC\host\share\x`); left in, the `?` would start the URI's query, and every
/// relative reference in the document would resolve against `file:////`.
fn path_str_to_uri(s: &str) -> String {
    let (s, unc) = if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        (r, true)
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        (r, false)
    } else if let Some(r) = s.strip_prefix(r"\\") {
        (r, true)
    } else {
        (s, false)
    };
    let s = s.replace('\\', "/");
    if unc || s.starts_with('/') {
        format!("file://{}", s)
    } else {
        format!("file:///{}", s)
    }
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/standard.rs"));
}

/// The standard XBRL schemas built into every Crossfoot build (xbrl.org, w3.org), looked up
/// by URI with either scheme.
pub fn standard_document(uri: &str) -> Option<&'static [u8]> {
    let key = uri.split('#').next().unwrap_or(uri);
    let rest = key.split_once("://").map(|(_, r)| r)?;
    embedded::STANDARD
        .iter()
        .find(|(u, _)| u.split_once("://").map(|(_, r)| r) == Some(rest))
        .map(|(_, b)| *b)
}

impl Resolver for StdResolver {
    fn map_uri(&self, uri: &str) -> String {
        for (p, r) in &self.remaps {
            if let Some(rest) = uri.strip_prefix(p.as_str()) {
                return format!("{}{}", r, rest);
            }
        }
        uri.to_string()
    }

    fn fetch(&self, uri: &str) -> Result<Arc<[u8]>, ResolveError> {
        let uri = self.map_uri(uri);
        let key = uri.split('#').next().unwrap_or(&uri).to_string();
        if let Some(b) = self.mem.read().unwrap().get(&key) {
            return Ok(b.clone());
        }
        if let Some(b) = standard_document(&key) {
            return Ok(Arc::from(b));
        }
        if self.allow_files {
            if let Some(p) = uri_to_path(&key) {
                return std::fs::read(&p)
                    .map(Arc::from)
                    .map_err(|_| ResolveError::NotFound(key.clone()));
            }
        }
        for p in self.cache_paths(&key) {
            if let Ok(b) = std::fs::read(&p) {
                return Ok(Arc::from(b));
            }
        }
        if let Some(f) = &self.fetcher {
            if let Some(b) = f(&key) {
                if let Some(dir) = &self.write_cache {
                    let rest = key.split_once("://").map(|(_, r)| r).unwrap_or(&key);
                    let path = dir
                        .join(if key.starts_with("https") {
                            "https"
                        } else {
                            "http"
                        })
                        .join(rest);
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(&path, &b);
                }
                return Ok(Arc::from(b));
            }
            return Err(ResolveError::NotFound(key));
        }
        if key.starts_with("http://") || key.starts_with("https://") {
            return Err(ResolveError::Blocked(key));
        }
        Err(ResolveError::NotFound(key))
    }
}

/// Shared cache of parsed documents, keyed by URI. Safe to share across threads; a server
/// keeps one for its taxonomies so each filing only parses its own files.
#[derive(Default)]
pub struct DocCache {
    docs: Mutex<HashMap<String, Result<Arc<Document>, XmlError>>>,
    /// URIs that must never be cached (instance documents).
    pub max_entries: usize,
}

impl DocCache {
    pub fn new() -> Self {
        DocCache {
            docs: Mutex::new(HashMap::new()),
            max_entries: 100_000,
        }
    }
    pub fn get_or_parse(
        &self,
        uri: &str,
        resolver: &dyn Resolver,
    ) -> Result<Arc<Document>, LoadError> {
        let key = resolver.map_uri(uri);
        let key = key.split('#').next().unwrap_or(&key).to_string();
        if let Some(r) = self.docs.lock().unwrap().get(&key) {
            return r.clone().map_err(LoadError::Xml);
        }
        let bytes = resolver.fetch(&key).map_err(LoadError::Resolve)?;
        let r = xml::parse(
            uri.split('#').next().unwrap_or(uri),
            &bytes,
            &ParseOptions::default(),
        )
        .map(Arc::new);
        let mut g = self.docs.lock().unwrap();
        if g.len() < self.max_entries {
            g.insert(key, r.clone());
        }
        r.map_err(LoadError::Xml)
    }
    pub fn len(&self) -> usize {
        self.docs.lock().unwrap().len()
    }
    /// Drop cached failures (e.g. documents that were missing and have since been supplied).
    pub fn forget_errors(&self) {
        self.docs.lock().unwrap().retain(|_, r| r.is_ok());
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Debug)]
pub enum LoadError {
    Resolve(ResolveError),
    Xml(XmlError),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Resolve(e) => write!(f, "{}", e),
            LoadError::Xml(e) => write!(f, "XML error at {}", e),
        }
    }
}

/// Resolver over an in-memory map only (wasm, tests).
#[derive(Default)]
pub struct MemResolver {
    pub docs: HashMap<String, Arc<[u8]>>,
}

impl Resolver for MemResolver {
    fn fetch(&self, uri: &str) -> Result<Arc<[u8]>, ResolveError> {
        let key = uri.split('#').next().unwrap_or(uri);
        self.docs
            .get(key)
            .cloned()
            .ok_or_else(|| ResolveError::NotFound(key.to_string()))
    }
}

/// A package overlay on top of another resolver: documents and catalog remaps from mounted
/// packages win; everything else goes to the base resolver.
pub struct Overlay {
    pub pkg: StdResolver,
    pub base: Arc<dyn Resolver>,
}

impl Overlay {
    pub fn new(base: Arc<dyn Resolver>) -> Overlay {
        let mut pkg = StdResolver::new();
        pkg.allow_files = false;
        Overlay { pkg, base }
    }
}

impl Resolver for Overlay {
    fn map_uri(&self, uri: &str) -> String {
        let m = self.pkg.map_uri(uri);
        if m != uri {
            m
        } else {
            self.base.map_uri(uri)
        }
    }
    fn fetch(&self, uri: &str) -> Result<Arc<[u8]>, ResolveError> {
        let m = self.pkg.map_uri(uri);
        if let Ok(b) = self.pkg.fetch(&m) {
            return Ok(b);
        }
        self.base.fetch(uri)
    }
}

/// The raw entry names of a zip's central directory (empty when it has none), as written by
/// the archiving tool: e.g. Windows tools that separate path segments with `\`.
pub fn zip_entry_names(bytes: &[u8]) -> Vec<String> {
    zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map(|z| z.file_names().map(|n| n.to_string()).collect())
        .unwrap_or_default()
}

/// Every file in a zip as (name, bytes). Falls back to reading local file headers in order
/// when the central directory is missing or unreadable (some filing tools write such zips).
pub fn read_zip_entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, ResolveError> {
    let mut out = Vec::new();
    if let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) {
        for i in 0..zip.len() {
            let mut f = zip
                .by_index(i)
                .map_err(|e| ResolveError::Io(e.to_string()))?;
            if f.is_dir() {
                continue;
            }
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)
                .map_err(|e| ResolveError::Io(e.to_string()))?;
            out.push((f.name().to_string(), buf));
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    let mut cur = std::io::Cursor::new(bytes);
    loop {
        match zip::read::read_zipfile_from_stream(&mut cur) {
            Ok(Some(mut f)) => {
                if f.is_dir() {
                    continue;
                }
                let name = f.name().to_string();
                let mut buf = Vec::new();
                f.read_to_end(&mut buf)
                    .map_err(|e| ResolveError::Io(e.to_string()))?;
                out.push((name, buf));
            }
            Ok(None) => break,
            Err(e) => {
                if out.is_empty() {
                    return Err(ResolveError::Io(e.to_string()));
                }
                break;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_verbatim_paths_become_file_uris() {
        let uri = path_str_to_uri(r"\\?\C:\Users\a\report.html");
        assert_eq!(uri, "file:///C:/Users/a/report.html");
        // a relative schemaRef resolves beside the report, not against `file:////`
        assert_eq!(xml::resolve_uri(&uri, "a.xsd"), "file:///C:/Users/a/a.xsd");
        assert_eq!(
            path_str_to_uri(r"\\?\UNC\host\share\r.html"),
            "file://host/share/r.html"
        );
        assert_eq!(
            path_str_to_uri(r"\\host\share\r.html"),
            "file://host/share/r.html"
        );
        assert_eq!(path_str_to_uri(r"C:\x\r.html"), "file:///C:/x/r.html");
        assert_eq!(path_str_to_uri("/tmp/r.html"), "file:///tmp/r.html");
    }

    #[test]
    fn file_uris_become_local_paths() {
        assert_eq!(file_uri_path("/C:/Users/a/a.xsd", true), "C:/Users/a/a.xsd");
        assert_eq!(
            file_uri_path("host/share/a.xsd", true),
            "//host/share/a.xsd"
        );
        assert_eq!(file_uri_path("/tmp/a.xsd", true), "/tmp/a.xsd");
        assert_eq!(file_uri_path("/tmp/a.xsd", false), "/tmp/a.xsd");
        assert_eq!(file_uri_path("/C:/x", false), "/C:/x");
    }
}
