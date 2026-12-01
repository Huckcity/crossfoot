//! crossfoot-dts: XBRL 2.1 DTS discovery (§3.2), the concept table, role/arcrole types,
//! linkbase loading, locator resolution and base-set networks with prohibition/override.
//!
//! Contract (frozen): `discover`, `DtsOptions`, `resolve_href`, `validate_dts`.

mod fx;
mod linkbase;
pub mod links;
pub mod schema_util;
pub mod validate;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crossfoot_core::resolve::{DocCache, LoadError};
use crossfoot_core::xml::{resolve_uri, Node};
use crossfoot_core::xsd::XS;
use crossfoot_core::{
    ns, Atom, Balance, Concept, ConceptKind, Diagnostic, Discovery, DocId, DocKind, Document, Dts,
    DtsDocument, PeriodType, QName, Resolver,
};
use rayon::prelude::*;

pub use linkbase::resolve_href;
pub use validate::validate_dts;

#[derive(Clone, Debug, Default)]
pub struct DtsOptions {
    /// Do not follow locators into documents outside the DTS (still resolves within).
    pub no_locator_discovery: bool,
    /// Schemas used for schema validation only (e.g. an instance's `xsi:schemaLocation`):
    /// added, with their imports, to `dts.schemas` but not to the DTS.
    pub extra_schemas: Vec<String>,
}

pub(crate) fn classify(doc: &Document) -> (DocKind, Option<Atom>) {
    match doc.document_element() {
        Some(r) if r.is(XS, "schema") => (
            DocKind::Schema,
            Some(Atom::from(r.att("targetNamespace").unwrap_or(""))),
        ),
        Some(r) if r.is(ns::LINK, "linkbase") => (DocKind::Linkbase, None),
        Some(r) if r.is(ns::XBRLI, "xbrl") => (DocKind::Instance, None),
        Some(r) if r.local() == "html" => (DocKind::Inline, None),
        _ => (DocKind::Other, None),
    }
}

/// The identity of a DTS document URL: `https://` and `http://` name the same taxonomy file,
/// and so do `xbrl.org` and `www.xbrl.org` (Arelle maps all four spellings of xbrl.org to one
/// cached file). Other schemes are kept as they are.
pub(crate) fn same_document_key(u: &str) -> String {
    let Some(rest) = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
    else {
        return u.to_string();
    };
    match rest.strip_prefix("xbrl.org/") {
        Some(r) => format!("http://www.xbrl.org/{}", r),
        None => format!("http://{}", rest),
    }
}

fn strip_frag(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

/// References a document makes to other documents.
fn references(doc: &Document, kind: DocKind) -> Vec<(String, Discovery)> {
    let mut out = Vec::new();
    let Some(root) = doc.document_element() else {
        return out;
    };
    let href = |n: Node<'_>| {
        n.attr(ns::XLINK, "href")
            .map(|h| resolve_uri(&n.base_uri(), h))
    };
    match kind {
        DocKind::Instance | DocKind::Inline => {
            for n in root.descendant_elements() {
                if n.ns() != ns::LINK {
                    continue;
                }
                let how = match n.local() {
                    "schemaRef" => Discovery::SchemaRef,
                    "linkbaseRef" => Discovery::LinkbaseRef,
                    "roleRef" => Discovery::RoleRef,
                    "arcroleRef" => Discovery::ArcroleRef,
                    _ => continue,
                };
                // instance-level refs only (not inside footnote links' locators)
                if let Some(h) = href(n) {
                    out.push((h, how));
                }
            }
        }
        DocKind::Schema => {
            for n in root.descendant_elements() {
                if n.ns() == XS {
                    let how = match n.local() {
                        "import" => Discovery::Import,
                        "include" => Discovery::Include,
                        "redefine" => Discovery::Redefine,
                        _ => continue,
                    };
                    if let Some(sl) = n.att("schemaLocation") {
                        out.push((resolve_uri(&n.base_uri(), sl), how));
                    }
                } else if n.ns() == ns::LINK {
                    match n.local() {
                        "linkbaseRef" => {
                            if let Some(h) = href(n) {
                                out.push((h, Discovery::LinkbaseRef));
                            }
                        }
                        "roleRef" | "arcroleRef" | "loc" => {
                            if let Some(h) = href(n) {
                                let how = match n.local() {
                                    "roleRef" => Discovery::RoleRef,
                                    "arcroleRef" => Discovery::ArcroleRef,
                                    _ => Discovery::Locator,
                                };
                                out.push((h, how));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        DocKind::Linkbase => {
            for n in root.descendant_elements() {
                let t = n.attr(ns::XLINK, "type");
                let how = if n.is(ns::LINK, "roleRef") {
                    Discovery::RoleRef
                } else if n.is(ns::LINK, "arcroleRef") {
                    Discovery::ArcroleRef
                } else if t == Some("locator") && n.is(ns::LINK, "loc") {
                    Discovery::Locator
                } else if t == Some("simple") && n.is(ns::LINK, "linkbaseRef") {
                    Discovery::LinkbaseRef
                } else {
                    continue;
                };
                if let Some(h) = href(n) {
                    out.push((h, how));
                }
            }
        }
        DocKind::Other => {}
    }
    out
}

/// Discover the DTS from entry documents (schemas, linkbases, instances or inline documents
/// already resolved to absolute URIs). Documents that fail to load produce diagnostics.
pub fn discover(
    entries: &[String],
    resolver: &dyn Resolver,
    cache: &DocCache,
    opts: &DtsOptions,
) -> (Dts, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let mut dts = Dts::empty();
    let mut seen: HashSet<String> = HashSet::new();
    let mut idents: HashMap<String, DocId> = HashMap::new();
    let mut queue: VecDeque<(String, Option<DocId>, Discovery)> = VecDeque::new();
    for e in entries {
        queue.push_back((e.clone(), None, Discovery::EntryPoint));
    }
    // breadth-first, one level at a time, parsing each level in parallel
    while !queue.is_empty() {
        let level: Vec<(String, Option<DocId>, Discovery)> = queue.drain(..).collect();
        let mut fresh: Vec<String> = Vec::new();
        for (u, _, _) in &level {
            let key = strip_frag(u).to_string();
            if !seen.contains(&key)
                && !fresh.contains(&key)
                && !dts.uri_index.contains_key(key.as_str())
            {
                fresh.push(key);
            }
        }
        let loaded: Vec<(String, Result<Arc<Document>, LoadError>)> = fresh
            .par_iter()
            .map(|u| (u.clone(), cache.get_or_parse(u, resolver)))
            .collect();
        let mut by_uri: HashMap<String, Result<Arc<Document>, LoadError>> =
            loaded.into_iter().collect();
        for (u, from, how) in level {
            let key = strip_frag(&u).to_string();
            if let Some(&id) = dts.uri_index.get(key.as_str()) {
                dts.documents[id.0 as usize].referenced_by.push((from, how));
                continue;
            }
            if seen.contains(&key) {
                continue;
            }
            seen.insert(key.clone());
            let Some(res) = by_uri.remove(&key) else {
                continue;
            };
            match res {
                Ok(doc) => {
                    let (kind, tns) = classify(&doc);
                    if how == Discovery::Locator && opts.no_locator_discovery {
                        continue;
                    }
                    // the http and https (and xbrl.org / www.xbrl.org) spellings of a
                    // taxonomy URL are one document: an ESEF extension that imports
                    // https://www.xbrl.org/dtr/type/2022-03-31/types.xsd beside the IFRS
                    // taxonomy's http:// import otherwise declares every type twice
                    let ident = same_document_key(&key);
                    if let Some(&id) = idents.get(&ident) {
                        dts.uri_index.insert(Atom::from(key.as_str()), id);
                        dts.documents[id.0 as usize].referenced_by.push((from, how));
                        continue;
                    }
                    let id = DocId(dts.documents.len() as u32);
                    idents.insert(ident, id);
                    dts.uri_index.insert(Atom::from(key.as_str()), id);
                    let refs = references(&doc, kind);
                    dts.documents.push(DtsDocument {
                        uri: Atom::from(key.as_str()),
                        doc,
                        kind,
                        target_namespace: tns,
                        referenced_by: vec![(from, how)],
                    });
                    for (r, h) in refs {
                        let rk = strip_frag(&r).to_string();
                        if rk.is_empty() || rk == key {
                            continue;
                        }
                        queue.push_back((r, Some(id), h));
                    }
                }
                Err(LoadError::Xml(e)) => {
                    diags.push(
                        Diagnostic::error(
                            "xmlSyntax",
                            format!("{} is not well-formed XML: {}", key, e.message),
                        )
                        .at_loc(Some(crossfoot_core::Location {
                            uri: Atom::from(key.as_str()),
                            line: e.line,
                            col: e.col,
                        })),
                    );
                }
                Err(LoadError::Resolve(e)) => {
                    let mut d = Diagnostic::error("IOerror", format!("cannot load {}: {}", key, e));
                    if let Some(f) = from {
                        d = d.at_loc(Some(crossfoot_core::Location {
                            uri: dts.documents[f.0 as usize].uri.clone(),
                            line: 0,
                            col: 0,
                        }));
                    }
                    diags.push(d);
                }
            }
        }
    }
    let extra = load_extra_schemas(&dts, &opts.extra_schemas, resolver, cache);
    build(&mut dts, &mut diags, extra);
    (dts, diags)
}

/// Validation-only schemas and the schemas they import/include, not already in the DTS.
fn load_extra_schemas(
    dts: &Dts,
    uris: &[String],
    resolver: &dyn Resolver,
    cache: &DocCache,
) -> Vec<Arc<Document>> {
    let mut out: Vec<Arc<Document>> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = uris.iter().map(|u| strip_frag(u).to_string()).collect();
    while let Some(u) = queue.pop_front() {
        if dts.uri_index.contains_key(u.as_str()) || !seen.insert(u.clone()) {
            continue;
        }
        let Ok(doc) = cache.get_or_parse(&u, resolver) else {
            continue;
        };
        if classify(&doc).0 != DocKind::Schema {
            continue;
        }
        for (r, how) in references(&doc, DocKind::Schema) {
            if matches!(
                how,
                Discovery::Import | Discovery::Include | Discovery::Redefine
            ) {
                queue.push_back(strip_frag(&r).to_string());
            }
        }
        out.push(doc);
    }
    out
}

/// Build schemas, concepts, role types and networks from the discovered documents.
fn build(dts: &mut Dts, diags: &mut Vec<Diagnostic>, extra: Vec<Arc<Document>>) {
    for d in &dts.documents {
        if d.kind == DocKind::Schema {
            for e in dts.schemas.add_schema(d.doc.clone()) {
                diags.push(xsd_diag(e));
            }
        }
    }
    for d in extra {
        let _ = dts.schemas.add_schema(d);
    }
    for e in dts.schemas.compile() {
        diags.push(xsd_diag(e));
    }
    build_concepts(dts);
    linkbase::build_role_types(dts);
    linkbase::build_linkbases(dts, diags);
}

pub(crate) fn xsd_diag(e: crossfoot_core::xsd::XsdError) -> Diagnostic {
    Diagnostic::error(&e.code, e.message).at_loc(e.uri.map(|u| crossfoot_core::Location {
        uri: u,
        line: e.line,
        col: e.col,
    }))
}

fn qn(ns_: &str, l: &str) -> QName {
    QName::new(ns_, l)
}

fn build_concepts(dts: &mut Dts) {
    let item = qn(ns::XBRLI, "item");
    let tuple = qn(ns::XBRLI, "tuple");
    let hypercube = qn(ns::XBRLDT, "hypercubeItem");
    let dimension = qn(ns::XBRLDT, "dimensionItem");
    let monetary = qn(ns::XBRLI, "monetaryItemType");
    let shares = qn(ns::XBRLI, "sharesItemType");
    let pure = qn(ns::XBRLI, "pureItemType");
    let fraction = qn(ns::XBRLI, "fractionItemType");
    let numeric_bases = [qn(XS, "decimal"), qn(XS, "float"), qn(XS, "double")];
    let mut concepts: Vec<Concept> = Vec::new();
    let set = &dts.schemas;
    for (name, decl) in &set.elements {
        let chain = set.substitution_chain(name);
        let kind = if chain.contains(&hypercube) {
            ConceptKind::Hypercube
        } else if chain.contains(&dimension) {
            ConceptKind::Dimension
        } else if chain.contains(&item) {
            ConceptKind::Item
        } else if chain.contains(&tuple) {
            ConceptKind::Tuple
        } else {
            ConceptKind::Other
        };
        let doc_uri = &set.docs[decl.doc].uri;
        let Some(&doc_id) = dts.uri_index.get(doc_uri) else {
            continue;
        };
        let attr = |ns_: &str, l: &str| {
            decl.attrs
                .iter()
                .find(|(q, _)| q.is(ns_, l))
                .map(|(_, v)| v.trim().to_string())
        };
        let period_type = match attr(ns::XBRLI, "periodType").as_deref() {
            Some("instant") => Some(PeriodType::Instant),
            Some("duration") => Some(PeriodType::Duration),
            _ => None,
        };
        let balance = match attr(ns::XBRLI, "balance").as_deref() {
            Some("debit") => Some(Balance::Debit),
            Some("credit") => Some(Balance::Credit),
            _ => None,
        };
        let ty = decl.type_name.clone();
        let derives = |b: &QName| ty.as_ref().map(|t| set.derives_from(t, b)).unwrap_or(false);
        let is_fraction = derives(&fraction);
        let is_numeric = !is_fraction
            && ty
                .as_ref()
                .map(|t| numeric_bases.iter().any(|b| set.derives_from(t, b)))
                .unwrap_or(false)
            || is_fraction;
        let is_text_block = ty
            .as_ref()
            .map(|t| {
                &*t.local == "textBlockItemType" || {
                    let mut cur = Some(t.clone());
                    let mut found = false;
                    let mut g = 0;
                    while let Some(c) = cur {
                        if &*c.local == "textBlockItemType" {
                            found = true;
                            break;
                        }
                        g += 1;
                        if g > 32 {
                            break;
                        }
                        cur = set.base_of(&c);
                    }
                    found
                }
            })
            .unwrap_or(false);
        let node = set.docs[decl.doc].node(decl.node);
        let typed_domain = attr(ns::XBRLDT, "typedDomainRef").map(|h| {
            let href = resolve_uri(&node.base_uri(), &h);
            QName::new("", &href) // resolved to the element QName in linkbase::resolve_typed_domains
        });
        concepts.push(Concept {
            qname: name.clone(),
            id: decl.id.clone(),
            doc: doc_id,
            node: decl.node,
            type_name: ty.clone(),
            substitution_group: decl.substitution_group.clone(),
            kind,
            period_type,
            balance,
            is_abstract: decl.is_abstract,
            nillable: decl.nillable,
            is_numeric,
            is_monetary: derives(&monetary),
            is_shares: derives(&shares),
            is_pure: derives(&pure),
            is_fraction,
            is_text_block,
            typed_domain,
            attrs: decl.attrs.clone(),
        });
    }
    // deterministic order: by document then position
    concepts.sort_by_key(|c| (c.doc, c.node));
    for c in concepts {
        if let Some(id) = &c.id {
            let uri = &dts.documents[c.doc.0 as usize].uri;
            dts.concept_by_href
                .insert(format!("{}#{}", uri, id), c.qname.clone());
        }
        dts.concepts.insert(c.qname.clone(), c);
    }
    // resolve typed domain refs to element QNames
    let mut fixes = Vec::new();
    for (q, c) in &dts.concepts {
        if let Some(td) = &c.typed_domain {
            let href = &td.local;
            let target = linkbase::resolve_href(dts, href).and_then(|(d, n)| {
                let node = dts.node(d, n);
                if node.is(XS, "element") {
                    let tns = dts.documents[d.0 as usize]
                        .target_namespace
                        .clone()
                        .unwrap_or_default();
                    node.att("name").map(|nm| QName::new(&tns, nm.trim()))
                } else {
                    None
                }
            });
            fixes.push((q.clone(), target));
        }
    }
    for (q, t) in fixes {
        dts.concepts.get_mut(&q).unwrap().typed_domain = t;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_https_and_xbrl_org_spellings_are_one_document() {
        let k = same_document_key("http://www.xbrl.org/dtr/type/2022-03-31/types.xsd");
        assert_eq!(
            same_document_key("https://www.xbrl.org/dtr/type/2022-03-31/types.xsd"),
            k
        );
        assert_eq!(
            same_document_key("https://xbrl.org/dtr/type/2022-03-31/types.xsd"),
            k
        );
        assert_eq!(
            same_document_key("http://xbrl.org/dtr/type/2022-03-31/types.xsd"),
            k
        );
        assert_eq!(
            same_document_key("https://www.esma.europa.eu/taxonomy/2022-03-24/esef_cor.xsd"),
            same_document_key("http://www.esma.europa.eu/taxonomy/2022-03-24/esef_cor.xsd")
        );
        assert_ne!(
            same_document_key("http://a.example/x.xsd"),
            same_document_key("http://b.example/x.xsd")
        );
        assert_eq!(same_document_key("file:///t/x.xsd"), "file:///t/x.xsd");
    }
}
