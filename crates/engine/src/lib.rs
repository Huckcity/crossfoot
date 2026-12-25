//! crossfoot: the engine facade. Load XBRL instances, Inline XBRL document sets or taxonomy
//! entry points; validate them under the XBRL 2.1, Dimensions, Calculation, Inline XBRL and
//! Formula specifications and filing-rule packs; dump and convert the result.
//!
//! **Orchestrator-owned.** Components plug in through their frozen contracts.

use std::path::PathBuf;
use std::sync::Arc;

pub use crossfoot_core as core;
use crossfoot_core::resolve::DocCache;
use crossfoot_core::{canonical, Diagnostic, DocKind, Dts, Instance, Resolver, StdResolver};

pub use crossfoot_calc::CalcMode;

#[derive(Clone, Debug)]
pub struct ValidateOptions {
    pub xbrl21: bool,
    pub dimensions: bool,
    pub calc: Option<CalcMode>,
    pub inline: bool,
    pub formula: bool,
    /// Formula parameters supplied by the caller: (Clark name, datatype Clark name, lexical
    /// value). They override the parameters' `select` expressions.
    pub formula_parameters: Vec<(String, String, String)>,
    /// Table Linkbase: static checks, then table resolution against the instance.
    pub table: bool,
    /// Filing rule packs by name (`esef`, `uk`, `efm`).
    pub rules: Vec<String>,
}

impl Default for ValidateOptions {
    fn default() -> Self {
        ValidateOptions {
            xbrl21: true,
            dimensions: true,
            calc: Some(CalcMode::Xbrl21),
            inline: true,
            formula: false,
            formula_parameters: vec![],
            table: false,
            rules: vec![],
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum InputKind {
    Instance,
    Inline,
    Taxonomy,
    Unknown,
}

pub struct Loaded {
    pub kind: InputKind,
    pub dts: Dts,
    pub instances: Vec<Instance>,
    pub diags: Vec<Diagnostic>,
    /// Diagnostics from the inline loader, kept for inline validation.
    pub inline: Option<crossfoot_inline::InlineSet>,
    /// Entry URIs as given (report package or documents).
    pub entries: Vec<String>,
    /// The report package URI, when one was loaded.
    pub package: Option<String>,
    /// The separate reports of a plain zip (Companies House files a community interest
    /// company's accounts and its CIC34 report as two complete Inline XBRL documents in one
    /// zip). Each is validated on its own, over its own DTS; `instances` and `dts` above hold
    /// all of them together, for display and extraction. Empty for everything else.
    pub reports: Vec<Loaded>,
}

impl Loaded {
    /// Every finding made while loading, the separate reports' included.
    pub fn load_diags(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diags
            .iter()
            .chain(self.reports.iter().flat_map(|r| r.diags.iter()))
    }

    /// The document a report was read from, as the place to pin findings that name none.
    fn report_location(&self) -> Option<crossfoot_core::Location> {
        let root = self.instances.first()?.docs.first()?.document_element()?;
        Some(crossfoot_core::Location::of(root))
    }
}

pub struct Engine {
    pub resolver: Arc<dyn Resolver>,
    pub cache: Arc<DocCache>,
    /// Registered filing rule packs (Crossfoot Pro registers its packs here).
    pub rule_packs: Vec<Arc<dyn crossfoot_core::rules::RulePack>>,
    /// Which Inline XBRL target(s) `load` keeps.
    pub inline_target: InlineTarget,
}

/// The Inline XBRL target(s) to load, as Arelle's `--inlineTarget` option (inline document
/// set plugin). A document set can carry several targets with different taxonomies: Danish
/// ESEF reports carry a `DKGAAP` target for the Danish Business Authority, UKSEF reports a
/// `UKFRS` one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum InlineTarget {
    /// Every target, each validated over the DTS of its own references. This is what Arelle
    /// does with the inline document set or ESEF plugin loaded, and what filings.xbrl.org
    /// reports. (Plain Arelle without plugins loads the default target only.)
    #[default]
    All,
    /// Only the facts without a `target` attribute (Arelle's `(default)`).
    Default,
    /// Only the facts of this named target, over the DTS of that target's references.
    Named(String),
}

impl InlineTarget {
    /// Parse an Arelle-style target argument: `(default)` or a target name.
    pub fn parse(s: &str) -> InlineTarget {
        match s {
            "(default)" => InlineTarget::Default,
            n => InlineTarget::Named(n.to_string()),
        }
    }

    /// `None` keeps every target; `Some(t)` keeps only the instance whose target is `t`.
    fn only(&self) -> Option<Option<&str>> {
        match self {
            InlineTarget::All => None,
            InlineTarget::Default => Some(None),
            InlineTarget::Named(n) => Some(Some(n.as_str())),
        }
    }
}

fn target_label(t: Option<&str>) -> String {
    t.map(|t| t.to_string())
        .unwrap_or_else(|| "(default)".to_string())
}

/// A resolver with the standard schemas and optional extra cache directories.
pub fn default_resolver(cache_dirs: &[PathBuf]) -> StdResolver {
    // the standard schemas are built into crossfoot-core
    let mut r = StdResolver::new();
    for d in cache_dirs {
        r = r.with_cache_dir(d.clone());
    }
    r.allow_files = true;
    // xbrl.org serves the same documents as www.xbrl.org (Arelle applies the same mapping)
    r.add_remap("http://xbrl.org/", "http://www.xbrl.org/");
    r.add_remap("https://xbrl.org/", "https://www.xbrl.org/");
    r
}

impl Engine {
    pub fn new(resolver: Arc<dyn Resolver>) -> Engine {
        Engine {
            resolver,
            cache: Arc::new(DocCache::new()),
            rule_packs: Vec::new(),
            inline_target: InlineTarget::All,
        }
    }

    /// Load only the given Inline XBRL target(s) (default: every target).
    pub fn with_inline_target(mut self, target: InlineTarget) -> Engine {
        self.inline_target = target;
        self
    }

    /// Register rule pack providers.
    pub fn with_rule_packs(
        mut self,
        packs: Vec<Arc<dyn crossfoot_core::rules::RulePack>>,
    ) -> Engine {
        self.rule_packs = packs;
        self
    }

    /// Parse an entry document. A repeated attribute is reported as `xmlSyntax` but the first
    /// value is kept and loading goes on, as Arelle (libxml2 in recover mode) does, so the rest
    /// of the report is still checked.
    fn parse_entry(
        &self,
        uri: &str,
    ) -> Result<(Arc<crossfoot_core::Document>, Vec<Diagnostic>), Diagnostic> {
        let bytes = self
            .resolver
            .fetch(uri)
            .map_err(|e| Diagnostic::error("IOerror", format!("cannot load {}: {}", uri, e)))?;
        let syntax = |e: &crossfoot_core::xml::XmlError| {
            Diagnostic::error(
                "xmlSyntax",
                format!("{} is not well-formed XML: {}", uri, e.message),
            )
            .at_loc(Some(crossfoot_core::Location {
                uri: uri.into(),
                line: e.line,
                col: e.col,
            }))
        };
        let opts = crossfoot_core::xml::ParseOptions {
            recover: true,
            ..Default::default()
        };
        let doc = crossfoot_core::xml::parse(uri, &bytes, &opts).map_err(|e| syntax(&e))?;
        let diags = doc.recovered.iter().map(syntax).collect();
        Ok((Arc::new(doc), diags))
    }

    /// Load entry documents (absolute URIs or paths). Several inline documents form one set.
    /// Report packages and taxonomy packages (`.zip`, `.xbri`, `.xbr`) are mounted and their
    /// reports loaded.
    pub fn load(&self, entries: &[String]) -> Loaded {
        if entries.iter().any(|e| is_package(e)) {
            return self.load_packages(entries);
        }
        self.load_plain(entries)
    }

    fn load_packages(&self, entries: &[String]) -> Loaded {
        let mut overlay = crossfoot_core::resolve::Overlay::new(self.resolver.clone());
        let mut diags = Vec::new();
        let mut docs: Vec<String> = Vec::new();
        // documents of plain zips: each one is a separate report
        let mut separate: Vec<String> = Vec::new();
        // EDINET submissions: one document set per manifest instance
        let mut manifest_sets: Vec<Vec<String>> = Vec::new();
        for e in entries {
            if !is_package(e) {
                docs.push(e.clone());
                continue;
            }
            let bytes = match self.resolver.fetch(e) {
                Ok(b) => b,
                Err(err) => {
                    diags.push(Diagnostic::error(
                        "IOerror",
                        format!("cannot load {}: {}", e, err),
                    ));
                    continue;
                }
            };
            let before: std::collections::HashSet<String> =
                overlay.pkg.mem_uris().into_iter().collect();
            if let Err(err) = overlay.pkg.add_taxonomy_package(e, &bytes) {
                diags.push(Diagnostic::error(
                    "rpe:invalidArchiveFormat",
                    format!("{} is not a readable zip: {}", e, err),
                ));
                continue;
            }
            let added: Vec<String> = overlay
                .pkg
                .mem_uris()
                .into_iter()
                .filter(|u| !before.contains(u))
                .collect();
            // A package (it has META-INF) must use '/' as its path separator; zips written
            // by some Windows tools use '\' (Arelle: tpe:/rpe:invalidArchiveFormat)
            let has_meta = added.iter().any(|u| u.contains("/META-INF/"));
            if has_meta {
                let rp = added
                    .iter()
                    .any(|u| u.ends_with("META-INF/reportPackage.json"));
                let prefix = if rp { "rpe" } else { "tpe" };
                let names = crossfoot_core::resolve::zip_entry_names(&bytes);
                if names.iter().any(|n| n.contains('\\')) {
                    diags.push(Diagnostic::error(
                        &format!("{}:invalidArchiveFormat", prefix),
                        format!("{} uses '\\' as a file separator", e),
                    ));
                }
                // a package has a single top-level directory and nothing else at the top
                // (an ESEF filing carried the audit opinion PDF beside it)
                let mut top_dirs = std::collections::BTreeSet::new();
                let mut top_files = Vec::new();
                for n in &names {
                    let n = n.replace('\\', "/");
                    match n.split_once('/') {
                        Some((d, _)) => {
                            top_dirs.insert(d.to_string());
                        }
                        None => top_files.push(n),
                    }
                }
                if top_dirs.len() > 1 || !top_files.is_empty() {
                    diags.push(Diagnostic::error(
                        &format!("{}:invalidDirectoryStructure", prefix),
                        format!(
                            "{} must hold a single top-level directory and nothing else; it has {} top-level director{} and {} top-level file(s){}",
                            e,
                            top_dirs.len(),
                            if top_dirs.len() == 1 { "y" } else { "ies" },
                            top_files.len(),
                            top_files.first().map(|f| format!(" ({})", f)).unwrap_or_default()
                        ),
                    ));
                }
            }
            if let Some(tp) = added
                .iter()
                .find(|u| u.ends_with("/META-INF/taxonomyPackage.xml"))
            {
                diags.extend(self.check_package_metadata(&overlay, tp));
            }
            let reports = package_reports(&added);
            if !reports.is_empty() {
                docs.extend(reports);
            } else if added
                .iter()
                .any(|u| u.ends_with("META-INF/reportPackage.json"))
            {
                diags.push(Diagnostic::error(
                    "rpe:missingReportsDirectory",
                    format!("{} has no reports directory", e),
                ));
            } else if let Some(sets) = manifest_document_sets(&added, &overlay.pkg) {
                // EDINET submission (XBRL/PublicDoc, XBRL/AuditDoc with manifest_*.xml): each
                // manifest <instance> lists the inline documents of one document set.
                manifest_sets.extend(sets);
            } else {
                // A plain zip of filing documents (e.g. Companies House CIC accounts plus the
                // CIC34 report): every Inline XBRL / XBRL document in it, each a report of its
                // own unless they only make sense as one document set.
                let mut plain: Vec<String> = added
                    .iter()
                    .filter(|u| {
                        let l = u.to_ascii_lowercase();
                        !l.contains("/meta-inf/")
                            && [".html", ".xhtml", ".htm", ".xbrl"]
                                .iter()
                                .any(|x| l.ends_with(x))
                    })
                    .cloned()
                    .collect();
                plain.sort();
                if plain.is_empty() {
                    diags.push(Diagnostic::error(
                        "rpe:missingReportsDirectory",
                        format!("{} contains no reports", e),
                    ));
                }
                separate.extend(plain);
            }
        }
        let sub = Engine {
            resolver: Arc::new(overlay),
            cache: self.cache.clone(),
            rule_packs: self.rule_packs.clone(),
            inline_target: self.inline_target.clone(),
        };
        let mut loaded = if !manifest_sets.is_empty() {
            sub.load_sets(&manifest_sets)
        } else if separate.is_empty() {
            sub.load_plain(&docs)
        } else {
            let mut sets = sub.plain_zip_sets(&separate);
            if !docs.is_empty() {
                sets.push(docs);
            }
            if let [one] = sets.as_slice() {
                sub.load_plain(one)
            } else {
                let mut loaded = sub.load_sets(&sets);
                loaded.reports = sets.iter().map(|s| sub.load_plain(s)).collect();
                // the reports bring their own load findings (see `validate`)
                loaded.diags.clear();
                loaded
            }
        };
        let package = entries.iter().find(|e| is_package(e)).cloned();
        for r in &mut loaded.reports {
            r.package = package.clone();
        }
        diags.append(&mut loaded.diags);
        loaded.diags = diags;
        loaded.entries = entries.to_vec();
        loaded.package = package;
        loaded
    }

    /// How the documents of a plain zip group into reports. Each is a report of its own, as
    /// filed at Companies House, unless some Inline XBRL document has no taxonomy reference:
    /// it can't stand alone, so the inline documents are one report split over several files.
    /// Ids must be unique in such a set; when they collide the documents stay separate.
    fn plain_zip_sets(&self, uris: &[String]) -> Vec<Vec<String>> {
        let singles = || uris.iter().map(|u| vec![u.clone()]).collect();
        if uris.len() < 2 {
            return singles();
        }
        let (mut set, mut rest) = (Vec::new(), Vec::new());
        let mut ids = std::collections::HashSet::new();
        let (mut incomplete, mut collide) = (false, false);
        for u in uris {
            let doc = self.parse_entry(u).ok().map(|(d, _)| d);
            let Some(doc) = doc.filter(|d| crossfoot_inline::is_inline(d)) else {
                rest.push(vec![u.clone()]);
                continue;
            };
            let mut has_ref = false;
            for n in doc.elements() {
                has_ref |= n.ns() == crossfoot_core::ns::LINK && n.local() == "schemaRef";
                if n.ns() == crossfoot_core::ns::XBRLI && matches!(n.local(), "context" | "unit") {
                    collide |= !ids.insert(n.att("id").unwrap_or("").to_string());
                }
            }
            incomplete |= !has_ref;
            set.push(u.clone());
        }
        if set.len() < 2 || !incomplete || collide {
            return singles();
        }
        let mut sets = vec![set];
        sets.append(&mut rest);
        sets
    }

    /// Load several independent reports (each its own document set) over one DTS built from
    /// all of their references.
    fn load_sets(&self, doc_sets: &[Vec<String>]) -> Loaded {
        let mut diags = Vec::new();
        let mut instances = Vec::new();
        let mut sets: Vec<crossfoot_inline::InlineSet> = Vec::new();
        let mut refs: Vec<String> = Vec::new();
        let docs: Vec<String> = doc_sets.iter().flatten().cloned().collect();
        for d in doc_sets {
            let one = self.load_plain(d);
            diags.extend(
                one.diags
                    .into_iter()
                    .filter(|x| &*x.code != "xbrl.4.6:undeclaredElement"),
            );
            for inst in &one.instances {
                for r in inst.schema_refs.iter().chain(inst.linkbase_refs.iter()) {
                    if !refs.contains(&r.to_string()) {
                        refs.push(r.to_string());
                    }
                }
            }
            instances.extend(one.instances);
            if let Some(s) = one.inline {
                sets.push(s);
            }
        }
        let (dts, d2) =
            crossfoot_dts::discover(&refs, &*self.resolver, &self.cache, &Default::default());
        for d in d2 {
            if !diags
                .iter()
                .any(|x| x.code == d.code && x.message == d.message)
            {
                diags.push(d);
            }
        }
        let inline = if sets.is_empty() {
            None
        } else {
            let mut all = crossfoot_inline::InlineSet {
                instances: Vec::new(),
                diags: Vec::new(),
            };
            for s in sets {
                all.instances.extend(s.instances);
                all.diags.extend(s.diags);
            }
            Some(all)
        };
        Loaded {
            entries: docs,
            package: None,
            reports: Vec::new(),
            kind: InputKind::Inline,
            dts,
            instances,
            diags,
            inline,
        }
    }

    fn load_plain(&self, entries: &[String]) -> Loaded {
        let mut diags = Vec::new();
        let mut docs = Vec::new();
        for e in entries {
            match self.parse_entry(e) {
                Ok((d, recovered)) => {
                    docs.push(d);
                    diags.extend(recovered);
                }
                Err(d) => diags.push(d),
            }
        }
        if docs.is_empty() {
            return Loaded {
                entries: entries.to_vec(),
                package: None,
                reports: Vec::new(),
                kind: InputKind::Unknown,
                dts: Dts::empty(),
                instances: vec![],
                diags,
                inline: None,
            };
        }
        let inline_docs: Vec<_> = docs
            .iter()
            .filter(|d| crossfoot_inline::is_inline(d))
            .cloned()
            .collect();
        if !inline_docs.is_empty() {
            let mut set = crossfoot_inline::load_document_set(inline_docs.clone());
            if let Some(keep) = self.inline_target.only() {
                // As Arelle's --inlineTarget: only the selected target is loaded, and the DTS
                // comes from that target's own references.
                let present: Vec<String> = set
                    .instances
                    .iter()
                    .map(|i| target_label(target_of(i).as_deref()))
                    .collect();
                set.instances.retain(|i| target_of(i).as_deref() == keep);
                if set.instances.is_empty() {
                    // Arelle only warns (arelle:ixdsTargetNotDefined) and validates nothing;
                    // an error keeps a mistyped target from passing as a clean report.
                    diags.push(Diagnostic::error(
                        "crossfoot:inlineTargetNotDefined",
                        format!(
                            "inline target {} is not in this document set (its targets: {})",
                            target_label(keep),
                            present.join(", ")
                        ),
                    ));
                    return Loaded {
                        entries: entries.to_vec(),
                        package: None,
                        reports: Vec::new(),
                        kind: InputKind::Inline,
                        dts: Dts::empty(),
                        instances: vec![],
                        diags,
                        inline: Some(set),
                    };
                }
            }
            let mut refs: Vec<String> = Vec::new();
            // The DTS comes from the default target's references (what Arelle loads); other
            // targets fall back to theirs only when the default target has none.
            let source = set
                .instances
                .iter()
                .find(|i| !i.schema_refs.is_empty() || !i.linkbase_refs.is_empty());
            for inst in source.into_iter() {
                for r in inst.schema_refs.iter().chain(inst.linkbase_refs.iter()) {
                    if !refs.contains(&r.to_string()) {
                        refs.push(r.to_string());
                    }
                }
            }
            let (dts, d2) =
                crossfoot_dts::discover(&refs, &*self.resolver, &self.cache, &Default::default());
            diags.extend(d2);
            for d in &inline_docs {
                diags.extend(self.check_schema_hints(d, &dts, true));
            }
            diags.extend(set.diags.iter().cloned());
            let instances = set.instances.iter().map(clone_instance).collect();
            return Loaded {
                entries: entries.to_vec(),
                package: None,
                reports: Vec::new(),
                kind: InputKind::Inline,
                dts,
                instances,
                diags,
                inline: Some(set),
            };
        }
        let first = docs[0].clone();
        let kind = match first.document_element() {
            Some(r) if r.is(crossfoot_core::ns::XBRLI, "xbrl") => InputKind::Instance,
            Some(r)
                if r.is(crossfoot_core::xsd::XS, "schema")
                    || r.is(crossfoot_core::ns::LINK, "linkbase") =>
            {
                InputKind::Taxonomy
            }
            _ => InputKind::Unknown,
        };
        match kind {
            InputKind::Instance => {
                let mut refs: Vec<String> = Vec::new();
                if let Some(root) = first.document_element() {
                    for n in root.elements() {
                        if n.ns() == crossfoot_core::ns::LINK
                            && matches!(
                                n.local(),
                                "schemaRef" | "linkbaseRef" | "roleRef" | "arcroleRef"
                            )
                        {
                            if let Some(h) = n.attr(crossfoot_core::ns::XLINK, "href") {
                                refs.push(crossfoot_core::xml::resolve_uri(&n.base_uri(), h));
                            }
                        }
                    }
                }
                let mut extra = Vec::new();
                if let Some(root) = first.document_element() {
                    if let Some(sl) = root.attr(crossfoot_core::ns::XSI, "schemaLocation") {
                        let toks: Vec<&str> = sl.split_whitespace().collect();
                        for pair in toks.chunks(2) {
                            if pair.len() == 2 {
                                extra.push(crossfoot_core::xml::resolve_uri(
                                    &root.base_uri(),
                                    pair[1],
                                ));
                            }
                        }
                    }
                }
                let opts = crossfoot_dts::DtsOptions {
                    extra_schemas: extra,
                    ..Default::default()
                };
                let (dts, d2) = crossfoot_dts::discover(&refs, &*self.resolver, &self.cache, &opts);
                diags.extend(d2);
                diags.extend(self.check_schema_hints(&first, &dts, false));
                let (inst, d3) = crossfoot_instance::load_instance(first, &dts);
                diags.extend(d3);
                Loaded {
                    entries: entries.to_vec(),
                    package: None,
                    reports: Vec::new(),
                    kind,
                    dts,
                    instances: vec![inst],
                    diags,
                    inline: None,
                }
            }
            _ => {
                let (dts, d2) = crossfoot_dts::discover(
                    entries,
                    &*self.resolver,
                    &self.cache,
                    &Default::default(),
                );
                diags.extend(d2);
                let _ = DocKind::Schema;
                Loaded {
                    entries: entries.to_vec(),
                    package: None,
                    reports: Vec::new(),
                    kind,
                    dts,
                    instances: vec![],
                    diags,
                    inline: None,
                }
            }
        }
    }

    /// Run the selected validations with each Inline XBRL target over its own DTS, as
    /// Arelle does with its inline document set or ESEF plugin (it loads every target of a
    /// document set as a separate report; `Engine::inline_target` narrows this, as Arelle's
    /// `--inlineTarget` does). A target whose taxonomy cannot be loaded is therefore an
    /// error, as in Arelle's ESEF validation and filings.xbrl.org. `load`
    /// builds one DTS from the default target's references; a target whose references
    /// differ (UKSEF's `UKFRS` target points at the FRC taxonomy, KVK's
    /// `filing-information` target at the KVK "other" entry point) is validated here over a
    /// DTS discovered from its own references, with the report package mounted. Rule packs
    /// run once per target.
    pub fn validate_by_target(
        &self,
        mut loaded: Loaded,
        opts: &ValidateOptions,
    ) -> Vec<Diagnostic> {
        use crossfoot_core::InstanceSource;
        if !loaded.reports.is_empty() {
            let reports = std::mem::take(&mut loaded.reports);
            return validate_reports(loaded.diags, reports, |r| self.validate_by_target(r, opts));
        }
        let refs_of = |i: &Instance| -> Vec<String> {
            i.schema_refs
                .iter()
                .chain(i.linkbase_refs.iter())
                .map(|r| r.to_string())
                .collect()
        };
        let default_refs: Vec<String> = loaded
            .instances
            .iter()
            .find(|i| matches!(&i.source, InstanceSource::Inline { target: None, .. }))
            .or_else(|| {
                // a single named target selected: `load` built the DTS from its references
                if self.inline_target == InlineTarget::All {
                    None
                } else {
                    loaded.instances.iter().find(|i| !refs_of(i).is_empty())
                }
            })
            .map(&refs_of)
            .unwrap_or_default();
        let (mut own, mut rest) = (Vec::new(), Vec::new());
        for inst in std::mem::take(&mut loaded.instances) {
            let other = matches!(
                &inst.source,
                InstanceSource::Inline {
                    target: Some(_),
                    ..
                }
            ) && !refs_of(&inst).is_empty()
                && refs_of(&inst) != default_refs;
            if other {
                rest.push(inst);
            } else {
                own.push(inst);
            }
        }
        loaded.instances = own;
        let mut out = self.validate(&loaded, opts);
        if rest.is_empty() {
            return out;
        }
        let resolver: Arc<dyn Resolver> = match &loaded.package {
            Some(p) => {
                let mut pkg = StdResolver::new();
                pkg.allow_files = false;
                if let Ok(bytes) = self.resolver.fetch(p) {
                    let _ = pkg.add_taxonomy_package(p, &bytes);
                }
                Arc::new(PackageOverlay {
                    pkg,
                    base: self.resolver.clone(),
                })
            }
            None => self.resolver.clone(),
        };
        for inst in rest {
            let (dts, d) = crossfoot_dts::discover(
                &refs_of(&inst),
                &*resolver,
                &self.cache,
                &Default::default(),
            );
            let sub = Loaded {
                kind: loaded.kind,
                dts,
                instances: vec![inst],
                diags: d,
                inline: None,
                entries: loaded.entries.clone(),
                package: loaded.package.clone(),
                reports: Vec::new(),
            };
            out.extend(self.validate(&sub, opts));
        }
        out
    }

    /// A package's `META-INF/taxonomyPackage.xml` must be valid against the Taxonomy Packages
    /// 1.0 schema (`tpe:invalidMetaDataFile`; seen on an ESEF filing with an empty
    /// `publisherCountry`). Skipped when the schema cannot be loaded (offline, no cache).
    fn check_package_metadata(&self, resolver: &dyn Resolver, uri: &str) -> Vec<Diagnostic> {
        const TP_NS: &str = "http://xbrl.org/2016/taxonomy-package";
        const TP_XSD: &str = "http://www.xbrl.org/2016/taxonomy-package.xsd";
        let bad = |msg: String| vec![Diagnostic::error("tpe:invalidMetaDataFile", msg)];
        let doc = match resolver
            .fetch(uri)
            .ok()
            .map(|b| crossfoot_core::xml::parse(uri, &b, &Default::default()))
        {
            Some(Ok(d)) => d,
            Some(Err(e)) => return bad(format!("{} is not well-formed XML: {}", uri, e.message)),
            None => return vec![],
        };
        let Some(root) = doc.document_element() else {
            return vec![];
        };
        if root.ns() != TP_NS {
            // other (draft) taxonomy package namespaces are not checked
            return vec![];
        }
        let Ok(xsd) = self.cache.get_or_parse(TP_XSD, resolver) else {
            return vec![];
        };
        let mut set = crossfoot_core::xsd::SchemaSet::new();
        let _ = set.add_schema(xsd);
        for xml_xsd in [
            "http://www.w3.org/2001/03/xml.xsd",
            "http://www.w3.org/2001/xml.xsd",
        ] {
            if let Ok(d) = self.cache.get_or_parse(xml_xsd, resolver) {
                let _ = set.add_schema(d);
                break;
            }
        }
        if !set.compile().is_empty() {
            return vec![];
        }
        set.validate_element(root, None)
            .into_iter()
            .map(|e| {
                Diagnostic::error("tpe:invalidMetaDataFile", format!("{}: {}", uri, e.message))
                    .at_loc(Some(crossfoot_core::Location {
                        uri: uri.into(),
                        line: e.line,
                        col: e.col,
                    }))
            })
            .collect()
    }

    /// `xsi:schemaLocation` hints on an instance or inline document's root element must be
    /// loadable: Arelle loads every hinted schema and reports `IOerror` for one it cannot
    /// read (seen on Companies House filings hinting a local `xbrldi-2006.xsd` that is not
    /// filed). Only the hinted documents themselves are checked, not their imports. As in
    /// Arelle, hints for a namespace the DTS already has a schema for are not followed, nor
    /// is an inline document's hint for the XHTML namespace.
    fn check_schema_hints(
        &self,
        doc: &crossfoot_core::Document,
        dts: &Dts,
        inline: bool,
    ) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let Some(root) = doc.document_element() else {
            return out;
        };
        let Some(sl) = root.attr(crossfoot_core::ns::XSI, "schemaLocation") else {
            return out;
        };
        let toks: Vec<&str> = sl.split_whitespace().collect();
        for pair in toks.chunks(2) {
            if let [ns, loc] = pair {
                if (inline && *ns == "http://www.w3.org/1999/xhtml")
                    || dts
                        .documents
                        .iter()
                        .any(|d| d.target_namespace.as_deref() == Some(*ns))
                {
                    continue;
                }
                let uri = crossfoot_core::xml::resolve_uri(&root.base_uri(), loc);
                if let Err(e) = self.cache.get_or_parse(&uri, &*self.resolver) {
                    out.push(
                        Diagnostic::error(
                            "IOerror",
                            format!(
                                "cannot load schema {} named in xsi:schemaLocation: {}",
                                uri, e
                            ),
                        )
                        .at(root),
                    );
                }
            }
        }
        out
    }

    /// Run the selected validations over a loaded filing. Load diagnostics are included.
    pub fn validate(&self, loaded: &Loaded, opts: &ValidateOptions) -> Vec<Diagnostic> {
        if !loaded.reports.is_empty() {
            return validate_reports(loaded.diags.clone(), loaded.reports.iter().collect(), |r| {
                self.validate(r, opts)
            });
        }
        let mut out = loaded.diags.clone();
        let dts = &loaded.dts;
        if opts.xbrl21 {
            out.extend(crossfoot_dts::validate_dts(dts));
        }
        if opts.dimensions {
            out.extend(crossfoot_dimensions::validate_dts(dts));
        }
        if opts.xbrl21 {
            out.extend(crossfoot_instance::enumerations::validate_dts(dts));
        }
        if opts.formula {
            out.extend(crossfoot_formula::validate_linkbases(dts));
        }
        for inst in &loaded.instances {
            if !covered_by_dts(dts, inst) {
                out.push(Diagnostic::info(
                    "crossfoot:targetNotValidated",
                    format!(
                        "inline target {} references a taxonomy outside the loaded DTS (another \
                         target's, or one that could not be loaded); its facts are not \
                         validated or dumped",
                        target_of(inst).unwrap_or_default()
                    ),
                ));
                continue;
            }
            if opts.xbrl21 {
                out.extend(crossfoot_instance::validate(dts, inst));
            }
            if opts.dimensions {
                out.extend(crossfoot_dimensions::validate_instance(dts, inst));
            }
            if let Some(mode) = opts.calc {
                out.extend(crossfoot_calc::validate(dts, inst, mode));
            }
            if opts.formula {
                out.extend(
                    crossfoot_formula::run(
                        dts,
                        inst,
                        &crossfoot_formula::FormulaOptions::with_typed_parameters(
                            &opts.formula_parameters,
                        ),
                    )
                    .diags,
                );
            }
        }
        if opts.table {
            let statics = crossfoot_table::validate_linkbases(dts);
            let clean = !statics.iter().any(|d| d.is_error());
            out.extend(statics);
            if clean {
                out.extend(crossfoot_table::render(dts, loaded.instances.first(), None).1);
            }
        }
        if !opts.rules.is_empty() {
            let ctx = crossfoot_core::rules::RuleContext {
                dts,
                instances: &loaded.instances,
                entries: &loaded.entries,
                package: loaded.package.as_deref(),
            };
            for pack in &opts.rules {
                match self
                    .rule_packs
                    .iter()
                    .find(|p| p.names().contains(&pack.as_str()))
                {
                    Some(p) => out.extend(p.run(pack, &ctx)),
                    None => out.push(Diagnostic::error(
                        "crossfoot:rulePackUnavailable",
                        format!(
                            "rule pack '{}' is part of Crossfoot Pro and is not in this build",
                            pack
                        ),
                    )),
                }
            }
        }
        if opts.inline {
            if let Some(set) = &loaded.inline {
                out.extend(crossfoot_inline::validate(dts, set));
            }
        }
        out
    }

    /// Canonical dump (facts of every instance + error codes) for the end-to-end judge.
    pub fn dump(&self, loaded: &Loaded, diags: &[Diagnostic]) -> canonical::CanonDump {
        let mut facts = Vec::new();
        for inst in loaded
            .instances
            .iter()
            .filter(|i| covered_by_dts(&loaded.dts, i))
        {
            facts.extend(canonical::dump(&loaded.dts, inst));
        }
        facts.sort();
        let mut errors: Vec<String> = diags
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.code.to_string())
            .collect();
        errors.sort();
        canonical::CanonDump { facts, errors }
    }
}

fn is_package(uri: &str) -> bool {
    let l = uri.to_ascii_lowercase();
    l.ends_with(".zip") || l.ends_with(".xbri") || l.ends_with(".xbr")
}

/// Validate the separate reports of a zip one by one. A finding without a location is pinned
/// to its report's document, so every result names its file; a finding in a taxonomy file the
/// reports share is given once.
fn validate_reports<R: std::borrow::Borrow<Loaded>>(
    mut out: Vec<Diagnostic>,
    reports: Vec<R>,
    run: impl Fn(R) -> Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    let mut seen = std::collections::HashSet::new();
    for r in reports {
        let home = r.borrow().report_location();
        for mut d in run(r) {
            if d.location.is_none() {
                d.location = home.clone();
            }
            if seen.insert((d.code.clone(), d.location.clone(), d.message.clone())) {
                out.push(d);
            }
        }
    }
    out
}

/// EDINET submission zips: the inline document sets their `manifest_*.xml` files define (one
/// per `<instance>`, its `<ixbrl>` documents), or `None` when the zip has no manifest.
pub fn manifest_document_sets(
    uris: &[String],
    resolver: &dyn Resolver,
) -> Option<Vec<Vec<String>>> {
    let mut sets: Vec<Vec<String>> = Vec::new();
    for u in uris {
        let name = u.rsplit('/').next().unwrap_or("");
        if !(name.starts_with("manifest") && name.ends_with(".xml")) {
            continue;
        }
        let Ok(bytes) = resolver.fetch(u) else {
            continue;
        };
        let Ok(doc) = crossfoot_core::xml::parse(u, &bytes, &Default::default()) else {
            continue;
        };
        let Some(root) = doc.document_element() else {
            continue;
        };
        if root.local() != "manifest" {
            continue;
        }
        for inst in root
            .descendant_elements()
            .filter(|n| n.local() == "instance")
        {
            let set: Vec<String> = inst
                .elements()
                .filter(|n| n.local() == "ixbrl")
                .map(|n| n.string_value().trim().to_string())
                .filter(|f| !f.is_empty())
                .map(|f| crossfoot_core::xml::resolve_uri(&doc.uri, &f))
                .filter(|t| uris.contains(t))
                .collect();
            if !set.is_empty() {
                sets.push(set);
            }
        }
    }
    (!sets.is_empty()).then_some(sets)
}

/// The reports inside a report package: files directly under `reports/`, or the documents of
/// the single report in each `reports/<dir>/`. Inline XBRL (.html/.xhtml/.htm) and XBRL
/// (.xbrl/.xml) are recognized.
pub fn package_reports(uris: &[String]) -> Vec<String> {
    let is_report = |u: &str| {
        let l = u.to_ascii_lowercase();
        [".html", ".xhtml", ".htm", ".xbrl", ".xml"]
            .iter()
            .any(|x| l.ends_with(x))
            && !l.contains("/meta-inf/")
    };
    let mut out: Vec<String> = Vec::new();
    for u in uris {
        let Some(i) = u.find("/reports/") else {
            continue;
        };
        let rest = &u[i + 9..];
        if !is_report(u) {
            continue;
        }
        // reports/<file> or reports/<dir>/<file>
        if rest.matches('/').count() <= 1 {
            out.push(u.clone());
        }
    }
    // a package with an inline report ignores stray XML files in the same directory
    if out.iter().any(|u| {
        let l = u.to_ascii_lowercase();
        l.ends_with(".html") || l.ends_with(".xhtml") || l.ends_with(".htm")
    }) {
        out.retain(|u| {
            let l = u.to_ascii_lowercase();
            l.ends_with(".html") || l.ends_with(".xhtml") || l.ends_with(".htm")
        });
    }
    out.sort();
    out
}

/// Instances are moved into `Loaded.instances`; the inline set keeps its own copy for
/// inline validation. Cheap: documents are `Arc`s.
fn clone_instance(i: &Instance) -> Instance {
    Instance {
        uri: i.uri.clone(),
        source: i.source.clone(),
        docs: i.docs.clone(),
        schema_refs: i.schema_refs.clone(),
        linkbase_refs: i.linkbase_refs.clone(),
        role_refs: i.role_refs.clone(),
        arcrole_refs: i.arcrole_refs.clone(),
        contexts: i.contexts.clone(),
        units: i.units.clone(),
        facts: i.facts.clone(),
        top_level: i.top_level.clone(),
        footnotes: i.footnotes.clone(),
        footnote_rels: i.footnote_rels.clone(),
    }
}

fn target_of(inst: &Instance) -> Option<String> {
    match &inst.source {
        crossfoot_core::InstanceSource::Inline { target, .. } => {
            target.as_ref().map(|t| t.to_string())
        }
        _ => None,
    }
}

/// The DTS is discovered from the default target's references (what Arelle loads). An
/// instance of another ix target whose own references are not all in that DTS (a filing
/// carrying a second report against a different taxonomy, e.g. Danish ESEF filings with a
/// `DKGAAP` target) cannot be validated against it: Arelle ignores such targets, and so do
/// validation and the canonical dump.
pub fn covered_by_dts(dts: &Dts, inst: &Instance) -> bool {
    if target_of(inst).is_none() {
        return true;
    }
    inst.schema_refs
        .iter()
        .chain(inst.linkbase_refs.iter())
        .all(|r| dts.doc_by_uri(r.split('#').next().unwrap_or(r)).is_some())
}

pub fn path_or_uri(s: &str) -> String {
    if crossfoot_core::xml::has_scheme(s) {
        s.to_string()
    } else {
        crossfoot_core::resolve::path_to_uri(std::path::Path::new(s))
    }
}

pub use crossfoot_core::resolve::LoadError as EngineLoadError;

/// A report package mounted over a base resolver (package entries and catalog first).
struct PackageOverlay {
    pkg: StdResolver,
    base: Arc<dyn Resolver>,
}

impl Resolver for PackageOverlay {
    fn map_uri(&self, uri: &str) -> String {
        let m = self.pkg.map_uri(uri);
        if m != uri {
            m
        } else {
            self.base.map_uri(uri)
        }
    }
    fn fetch(&self, uri: &str) -> Result<Arc<[u8]>, crossfoot_core::resolve::ResolveError> {
        let m = self.pkg.map_uri(uri);
        self.pkg.fetch(&m).or_else(|_| self.base.fetch(uri))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("crossfoot-engine-{}-{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const IX: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:ix="http://www.xbrl.org/2013/inlineXBRL"
 xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:schemaLocation="http://xbrl.org/2006/xbrldi HINT">
<head><title>t</title></head><body><div style="display:none"><ix:header/></div></body></html>"#;

    fn hint_errors(dir: &std::path::Path, hint: &str) -> usize {
        let f = dir.join("report.html");
        std::fs::write(&f, IX.replace("HINT", hint)).unwrap();
        let engine = Engine::new(Arc::new(default_resolver(&[])));
        let loaded = engine.load(&[path_or_uri(&f.to_string_lossy())]);
        engine
            .validate(&loaded, &ValidateOptions::default())
            .iter()
            .filter(|d| &*d.code == "IOerror" && d.message.contains("xsi:schemaLocation"))
            .count()
    }

    #[test]
    fn target_with_its_own_taxonomy_is_not_validated_against_the_default_dts() {
        let d = tmpdir("targets");
        std::fs::write(
            d.join("a.xsd"),
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
 targetNamespace="http://a" elementFormDefault="qualified">
<xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
<xs:element name="X" id="a_X" type="xbrli:stringItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration"/>
</xs:schema>"#,
        )
        .unwrap();
        let f = d.join("report.html");
        std::fs::write(
            &f,
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:ix="http://www.xbrl.org/2013/inlineXBRL"
 xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
 xmlns:xbrli="http://www.xbrl.org/2003/instance" xmlns:a="http://a" xmlns:b="http://b">
<head><title>t</title></head><body><div style="display:none"><ix:header>
<ix:references><link:schemaRef xlink:type="simple" xlink:href="a.xsd"/></ix:references>
<ix:references target="OTHER"><link:schemaRef xlink:type="simple" xlink:href="missing-b.xsd"/></ix:references>
<ix:resources><xbrli:context id="c"><xbrli:entity><xbrli:identifier scheme="http://s">1</xbrli:identifier></xbrli:entity>
<xbrli:period><xbrli:startDate>2024-01-01</xbrli:startDate><xbrli:endDate>2024-12-31</xbrli:endDate></xbrli:period></xbrli:context></ix:resources>
</ix:header></div>
<ix:nonNumeric name="a:X" contextRef="c">x</ix:nonNumeric>
<ix:nonNumeric name="b:Y" contextRef="c" target="OTHER">y</ix:nonNumeric>
</body></html>"#,
        )
        .unwrap();
        let engine = Engine::new(Arc::new(default_resolver(&[])));
        let loaded = engine.load(&[path_or_uri(&f.to_string_lossy())]);
        assert_eq!(loaded.instances.len(), 2);
        let diags = engine.validate(&loaded, &ValidateOptions::default());
        assert!(
            !diags
                .iter()
                .any(|x| &*x.code == "xbrl.4.6:undeclaredElement"),
            "{:?}",
            diags
        );
        assert!(diags
            .iter()
            .any(|x| &*x.code == "crossfoot:targetNotValidated"));
        let dump = engine.dump(&loaded, &diags);
        assert_eq!(dump.facts.len(), 1);
        assert_eq!(dump.facts[0].c, "{http://a}X");
    }

    /// A document set with a default target (a.xsd, present) and a target OTHER whose
    /// schema b.xsd exists only when `with_b` (a Danish report's DKGAAP target points at a
    /// taxonomy URL that answers 404).
    fn two_targets(name: &str, with_b: bool) -> String {
        let d = tmpdir(name);
        let schema = |ns: &str, el: &str| {
            format!(
                r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
 targetNamespace="{ns}" elementFormDefault="qualified">
<xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
<xs:element name="{el}" id="x_{el}" type="xbrli:stringItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration"/>
</xs:schema>"#
            )
        };
        std::fs::write(d.join("a.xsd"), schema("http://a", "X")).unwrap();
        if with_b {
            std::fs::write(d.join("b.xsd"), schema("http://b", "Y")).unwrap();
        }
        let f = d.join("report.html");
        std::fs::write(
            &f,
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:ix="http://www.xbrl.org/2013/inlineXBRL"
 xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
 xmlns:xbrli="http://www.xbrl.org/2003/instance" xmlns:a="http://a" xmlns:b="http://b">
<head><title>t</title></head><body><div style="display:none"><ix:header>
<ix:references><link:schemaRef xlink:type="simple" xlink:href="a.xsd"/></ix:references>
<ix:references target="OTHER"><link:schemaRef xlink:type="simple" xlink:href="b.xsd"/></ix:references>
<ix:resources><xbrli:context id="c"><xbrli:entity><xbrli:identifier scheme="http://s">1</xbrli:identifier></xbrli:entity>
<xbrli:period><xbrli:startDate>2024-01-01</xbrli:startDate><xbrli:endDate>2024-12-31</xbrli:endDate></xbrli:period></xbrli:context></ix:resources>
</ix:header></div>
<ix:nonNumeric name="a:X" contextRef="c">x</ix:nonNumeric>
<ix:nonNumeric name="b:Y" contextRef="c" target="OTHER">y</ix:nonNumeric>
</body></html>"#,
        )
        .unwrap();
        path_or_uri(&f.to_string_lossy())
    }

    /// (error codes from validate_by_target, concepts of the dumped facts)
    fn run_target(entry: &str, target: InlineTarget) -> (Vec<String>, Vec<String>) {
        let engine = Engine::new(Arc::new(default_resolver(&[]))).with_inline_target(target);
        let loaded = engine.load(&[entry.to_string()]);
        let dumped = engine.dump(
            &loaded,
            &engine.validate(&loaded, &ValidateOptions::default()),
        );
        let diags = engine.validate_by_target(loaded, &ValidateOptions::default());
        let mut errors: Vec<String> = diags
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.code.to_string())
            .collect();
        errors.sort();
        (errors, dumped.facts.iter().map(|f| f.c.clone()).collect())
    }

    #[test]
    fn every_target_is_validated_by_default_so_an_unloadable_target_taxonomy_is_an_error() {
        // Arelle with its ESEF or inline document set plugin, and filings.xbrl.org, report the
        // missing DKGAAP taxonomy of a Danish ESEF report as errors.
        let e = two_targets("tgt-all", false);
        let (errors, facts) = run_target(&e, InlineTarget::All);
        assert_eq!(errors, ["IOerror"]);
        assert_eq!(facts, ["{http://a}X"]);
    }

    #[test]
    fn default_target_selection_skips_the_other_targets() {
        // Arelle --inlineTarget "(default)": the ESEF report alone, no errors
        let e = two_targets("tgt-default", false);
        let (errors, facts) = run_target(&e, InlineTarget::parse("(default)"));
        assert!(errors.is_empty(), "{:?}", errors);
        assert_eq!(facts, ["{http://a}X"]);
    }

    #[test]
    fn named_target_selection_loads_only_that_targets_taxonomy() {
        let missing = two_targets("tgt-named-missing", false);
        let (errors, facts) = run_target(&missing, InlineTarget::parse("OTHER"));
        assert_eq!(errors, ["IOerror"]);
        assert!(facts.is_empty(), "{:?}", facts);

        let present = two_targets("tgt-named-present", true);
        let engine = Engine::new(Arc::new(default_resolver(&[])))
            .with_inline_target(InlineTarget::parse("OTHER"));
        let loaded = engine.load(std::slice::from_ref(&present));
        assert!(loaded
            .dts
            .documents
            .iter()
            .all(|d| !d.uri.ends_with("/a.xsd")));
        let (errors, facts) = run_target(&present, InlineTarget::parse("OTHER"));
        assert!(errors.is_empty(), "{:?}", errors);
        assert_eq!(facts, ["{http://b}Y"]);
    }

    #[test]
    fn an_undefined_target_is_an_error_naming_the_targets_present() {
        let e = two_targets("tgt-undefined", true);
        let engine = Engine::new(Arc::new(default_resolver(&[])))
            .with_inline_target(InlineTarget::parse("DKGAAP"));
        let loaded = engine.load(&[e]);
        let d = engine.validate_by_target(loaded, &ValidateOptions::default());
        let e = d
            .iter()
            .find(|d| &*d.code == "crossfoot:inlineTargetNotDefined")
            .expect("error");
        assert!(e.is_error());
        assert!(e.message.contains("(default), OTHER"), "{}", e.message);
    }

    fn package_codes(sep: &str) -> Vec<String> {
        use std::io::Write;
        let d = tmpdir(&format!("pkg-sep-{}", sep.len()));
        let f = d.join("p.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, body) in [
            ("META-INF/taxonomyPackage.xml", "<taxonomyPackage xmlns=\"http://xbrl.org/2016/taxonomy-package\"/>"),
            ("reports/r.html", "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:ix=\"http://www.xbrl.org/2013/inlineXBRL\"><head><title>t</title></head><body><div style=\"display:none\"><ix:header/></div></body></html>"),
        ] {
            z.start_file(format!("p{}{}", sep, name.replace('/', sep)), o)
                .unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        let engine = Engine::new(Arc::new(default_resolver(&[])));
        let loaded = engine.load(&[path_or_uri(&f.to_string_lossy())]);
        engine
            .validate(&loaded, &ValidateOptions::default())
            .iter()
            .filter(|x| x.code.ends_with(":invalidArchiveFormat"))
            .map(|x| x.code.to_string())
            .collect()
    }

    #[test]
    fn invalid_taxonomy_package_metadata_is_reported() {
        use std::io::Write;
        // the Taxonomy Packages schema is one of the standard schemas built into the resolver
        let d = tmpdir("tp-meta");
        let codes = |country: &str| -> usize {
            let f = d.join(format!("p{}.zip", country.len()));
            let mut z = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            z.start_file("p/META-INF/taxonomyPackage.xml", o).unwrap();
            write!(z, "<taxonomyPackage xmlns=\"http://xbrl.org/2016/taxonomy-package\" xml:lang=\"en\"><identifier>http://example.com/p</identifier><name>p</name><publisherCountry>{}</publisherCountry></taxonomyPackage>", country).unwrap();
            z.start_file("p/reports/r.html", o).unwrap();
            z.write_all(b"<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:ix=\"http://www.xbrl.org/2013/inlineXBRL\"><head><title>t</title></head><body><div style=\"display:none\"><ix:header/></div></body></html>").unwrap();
            z.finish().unwrap();
            let engine = Engine::new(Arc::new(default_resolver(&[])));
            let loaded = engine.load(&[path_or_uri(&f.to_string_lossy())]);
            engine
                .validate(&loaded, &ValidateOptions::default())
                .iter()
                .filter(|x| &*x.code == "tpe:invalidMetaDataFile")
                .inspect(|x| eprintln!("{}", x.message))
                .count()
        };
        assert_eq!(codes(""), 1);
        assert_eq!(codes("GB"), 0);
    }

    #[test]
    fn package_with_a_top_level_file_has_an_invalid_directory_structure() {
        use std::io::Write;
        let d = tmpdir("pkg-top");
        let codes = |extra: bool| -> Vec<String> {
            let f = d.join(format!("p{}.zip", extra as u8));
            let mut z = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            z.start_file("p/META-INF/reportPackage.json", o).unwrap();
            z.write_all(
                br#"{"documentInfo":{"documentType":"https://xbrl.org/report-package/2023"}}"#,
            )
            .unwrap();
            z.start_file("p/reports/r.xhtml", o).unwrap();
            z.write_all(b"<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:ix=\"http://www.xbrl.org/2013/inlineXBRL\"><head><title>t</title></head><body><div style=\"display:none\"><ix:header/></div></body></html>").unwrap();
            if extra {
                z.start_file("audit opinion.pdf", o).unwrap();
                z.write_all(b"%PDF-1.4").unwrap();
            }
            z.finish().unwrap();
            let engine = Engine::new(Arc::new(default_resolver(&[])));
            let loaded = engine.load(&[path_or_uri(&f.to_string_lossy())]);
            engine
                .validate(&loaded, &ValidateOptions::default())
                .iter()
                .filter(|x| x.code.ends_with(":invalidDirectoryStructure"))
                .map(|x| x.code.to_string())
                .collect()
        };
        assert_eq!(codes(true), vec!["rpe:invalidDirectoryStructure"]);
        assert!(codes(false).is_empty());
    }

    #[test]
    fn backslash_separated_package_is_an_invalid_archive() {
        assert_eq!(package_codes("\\"), vec!["tpe:invalidArchiveFormat"]);
        assert!(package_codes("/").is_empty());
    }

    #[test]
    fn missing_schema_location_hint_is_an_io_error() {
        let d = tmpdir("hint-missing");
        assert_eq!(hint_errors(&d, "xbrldi-2006.xsd"), 1);
    }

    #[test]
    fn loadable_schema_location_hint_is_fine() {
        let d = tmpdir("hint-present");
        std::fs::write(
            d.join("xbrldi-2006.xsd"),
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="http://xbrl.org/2006/xbrldi"/>"#,
        )
        .unwrap();
        assert_eq!(hint_errors(&d, "xbrldi-2006.xsd"), 0);
    }

    /// One rule pack finding per call, naming the entries and facts it was given.
    struct Probe;
    impl crossfoot_core::rules::RulePack for Probe {
        fn names(&self) -> &[&'static str] {
            &["probe"]
        }
        fn run(&self, _: &str, ctx: &crossfoot_core::rules::RuleContext<'_>) -> Vec<Diagnostic> {
            let facts: usize = ctx.instances.iter().map(|i| i.facts.len()).sum();
            vec![Diagnostic::error(
                "probe",
                format!("{} instance(s), {} fact(s)", ctx.instances.len(), facts),
            )]
        }
    }

    /// A plain zip of inline documents `(name, has references, context id, contextRef)`.
    fn plain_zip(name: &str, docs: &[(&str, bool, &str, &str)]) -> (Loaded, Vec<String>) {
        use std::io::Write;
        let d = tmpdir(name);
        std::fs::write(
            d.join("a.xsd"),
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance" targetNamespace="http://a" elementFormDefault="qualified">
<xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
<xs:element name="X" id="a_X" type="xbrli:stringItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration"/>
</xs:schema>"#,
        )
        .unwrap();
        let xsd = path_or_uri(&d.join("a.xsd").to_string_lossy());
        let f = d.join("filing.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (file, refs, ctx, ctx_ref) in docs {
            let refs = if *refs {
                format!(
                    r#"<ix:references><link:schemaRef xlink:type="simple" xlink:href="{}"/></ix:references>"#,
                    xsd
                )
            } else {
                String::new()
            };
            z.start_file(*file, o).unwrap();
            write!(z, r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:ix="http://www.xbrl.org/2013/inlineXBRL"
 xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
 xmlns:xbrli="http://www.xbrl.org/2003/instance" xmlns:a="http://a">
<head><title>t</title></head><body><div style="display:none"><ix:header>{refs}
<ix:resources><xbrli:context id="{ctx}"><xbrli:entity><xbrli:identifier scheme="http://s">1</xbrli:identifier></xbrli:entity>
<xbrli:period><xbrli:startDate>2024-01-01</xbrli:startDate><xbrli:endDate>2024-12-31</xbrli:endDate></xbrli:period></xbrli:context></ix:resources>
</ix:header></div><ix:nonNumeric name="a:X" contextRef="{ctx_ref}">x</ix:nonNumeric></body></html>"#)
            .unwrap();
        }
        z.finish().unwrap();
        let engine =
            Engine::new(Arc::new(default_resolver(&[]))).with_rule_packs(vec![Arc::new(Probe)]);
        let opts = ValidateOptions {
            rules: vec!["probe".into()],
            ..Default::default()
        };
        let entry = [path_or_uri(&f.to_string_lossy())];
        let show = |ds: Vec<Diagnostic>| -> Vec<String> {
            ds.iter()
                .filter(|d| d.is_error())
                .map(|d| {
                    let at = d.location.as_ref().map(|l| l.uri.to_string());
                    let at = at.unwrap_or_default();
                    let at = at.rsplit('/').next().unwrap_or("").to_string();
                    format!("{} {} {}", at, d.code, d.message)
                })
                .collect()
        };
        let loaded = engine.load(&entry);
        let found = show(engine.validate(&loaded, &opts));
        assert_eq!(
            found,
            show(engine.validate_by_target(engine.load(&entry), &opts))
        );
        (loaded, found)
    }

    #[test]
    fn a_zip_of_complete_inline_documents_is_validated_report_by_report() {
        // Companies House CIC filings: accounts and CIC34 report, both declaring the same ids
        let (loaded, found) = plain_zip(
            "zip-two-reports",
            &[
                ("accounts/accounts.html", true, "c", "c"),
                ("cic34/cic34.html", true, "c", "nope"),
            ],
        );
        assert_eq!(loaded.reports.len(), 2);
        assert_eq!(loaded.instances.len(), 2);
        // each report meets the rules on its own, and every finding names its file
        assert!(found.contains(&"accounts.html probe 1 instance(s), 1 fact(s)".to_string()));
        assert!(found.contains(&"cic34.html probe 1 instance(s), 1 fact(s)".to_string()));
        assert!(found.len() > 2, "{:?}", found);
        assert!(
            found
                .iter()
                .filter(|f| !f.contains("probe"))
                .all(|f| f.starts_with("cic34.html ")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_zip_holding_one_report_split_over_files_is_one_document_set() {
        // the second file has no taxonomy reference and uses the first one's context
        let (loaded, found) = plain_zip(
            "zip-one-set",
            &[("a.html", true, "c", "c"), ("b.html", false, "d", "c")],
        );
        assert!(loaded.reports.is_empty());
        assert_eq!(found, [" probe 1 instance(s), 2 fact(s)"]);
    }

    #[test]
    fn a_zip_with_one_document_loads_like_the_document() {
        let (loaded, found) = plain_zip("zip-one-doc", &[("a.html", true, "c", "c")]);
        assert!(loaded.reports.is_empty());
        assert_eq!(found, [" probe 1 instance(s), 1 fact(s)"]);
    }
}
