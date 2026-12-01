//! Validation of an existing versioning report against its from/to DTSes.

use std::collections::{HashMap, HashSet};

use crossfoot_core::resolve::DocCache;
use crossfoot_core::xml::{resolve_uri, Node};
use crossfoot_core::{
    arcrole, ns, role, Concept, ConceptKind, Diagnostic, DocId, Document, Dts, Endpoint, NodeId,
    QName, RelId, Resolver, ResourceId,
};

use crate::{dts_entries, load_dts, vns, DtsSide};

/// XBRL 2.1 standard arcroles (usable without an arcroleType).
pub(crate) const STD_ARCROLES: &[&str] = &[
    arcrole::FACT_FOOTNOTE,
    arcrole::SUMMATION_ITEM,
    arcrole::PARENT_CHILD,
    arcrole::ESSENCE_ALIAS,
    arcrole::SIMILAR_TUPLES,
    arcrole::REQUIRES_ELEMENT,
    arcrole::GENERAL_SPECIAL,
    arcrole::CONCEPT_LABEL,
    arcrole::CONCEPT_REFERENCE,
];

const XL: &str = "http://www.xbrl.org/2003/XLink";
const GEN_LABEL_NS: &str = "http://xbrl.org/2008/label";
const GEN_REF_NS: &str = "http://xbrl.org/2008/reference";

/// Load the report at `report_uri`, its from/to DTSes, and validate it.
pub fn validate_report(
    report_uri: &str,
    resolver: &dyn Resolver,
    cache: &DocCache,
) -> Vec<Diagnostic> {
    let doc = match cache.get_or_parse(report_uri, resolver) {
        Ok(d) => d,
        Err(e) => {
            return vec![Diagnostic::error(
                "IOerror",
                format!("cannot load versioning report {}: {:?}", report_uri, e),
            )]
        }
    };
    validate_parsed_report(&doc, resolver, cache)
}

/// Validate a parsed versioning report, loading its from/to DTSes.
pub fn validate_parsed_report(
    doc: &Document,
    resolver: &dyn Resolver,
    cache: &DocCache,
) -> Vec<Diagnostic> {
    let Some(root) = doc.document_element() else {
        return vec![Diagnostic::error("vere:invalidReport", "empty document")];
    };
    let side = |name: &str| -> Option<DtsSide> {
        let el = root
            .elements()
            .find(|e| vns::is_base(e.ns()) && e.local() == name)?;
        let entries = dts_entries(el);
        if entries.is_empty() {
            return None;
        }
        Some(load_dts(&entries, resolver, cache))
    };
    let from = side("fromDTS");
    let to = side("toDTS");
    validate_report_doc(doc, from.as_ref(), to.as_ref(), resolver, cache)
}

/// Validate a parsed versioning report with already loaded DTSes.
pub fn validate_report_doc(
    doc: &Document,
    from: Option<&DtsSide>,
    to: Option<&DtsSide>,
    resolver: &dyn Resolver,
    cache: &DocCache,
) -> Vec<Diagnostic> {
    let mut v = V {
        diags: Vec::new(),
        from: from.map(SideIdx::new),
        to: to.map(SideIdx::new),
        ns_from_to: HashMap::new(),
        ns_to_from: HashMap::new(),
        equivalent: HashMap::new(),
        related: HashMap::new(),
    };
    let Some(root) = doc.document_element() else {
        return vec![Diagnostic::error("vere:invalidReport", "empty document")];
    };
    if !(vns::is_base(root.ns()) && root.local() == "report") {
        return vec![Diagnostic::error(
            "vere:invalidReport",
            format!(
                "root element {} is not a versioning report",
                root.name().clark()
            ),
        )
        .at(root)];
    }
    for (name, side) in [("fromDTS", from), ("toDTS", to)] {
        match side {
            None => v.err(
                "vere:invalidDTSIdentifier",
                root,
                format!("{} is missing or not loaded", name),
            ),
            Some(s) => {
                let codes: Vec<String> = s
                    .diags
                    .iter()
                    .filter(|d| d.is_error() && is_identifier_error(&d.code))
                    .take(3)
                    .map(|d| d.code.to_string())
                    .collect();
                if !codes.is_empty() {
                    v.err(
                        "vere:invalidDTSIdentifier",
                        root,
                        format!("{} cannot be loaded: {:?}", name, codes),
                    );
                }
            }
        }
    }
    v.check_report_refs(root, resolver, cache);
    // assignments
    let assignments: HashSet<&str> = root
        .descendant_elements()
        .filter(|e| vns::is_base(e.ns()) && e.local() == "assignment")
        .filter_map(|e| e.att("id").map(|s| s.trim()))
        .collect();
    for r in root.descendant_elements() {
        if vns::is_base(r.ns()) && r.local() == "assignmentRef" {
            let id = r.att("ref").unwrap_or("").trim();
            if !assignments.contains(id) {
                v.err(
                    "vere:invalidAssignmentRef",
                    r,
                    format!("assignmentRef {} does not reference an assignment", id),
                );
            }
        }
    }
    // first pass: namespace renames, role changes, concept equivalence/relatedness
    for action in root
        .elements()
        .filter(|e| vns::is_base(e.ns()) && e.local() == "action")
    {
        let mut dels = Vec::new();
        let mut adds = Vec::new();
        for e in action.descendant_elements() {
            if vns::is_base(e.ns()) && matches!(e.local(), "namespaceRename" | "roleChange") {
                v.base_event(e);
            } else if vns::is_concept_use(e.ns()) {
                let f = child_qname(e, "fromConcept");
                let t = child_qname(e, "toConcept");
                match e.local() {
                    "conceptRename" => {
                        if let (Some(f), Some(t)) = (f, t) {
                            v.equivalent.insert(f, t);
                        }
                    }
                    "conceptDelete" => dels.extend(f),
                    "conceptAdd" => adds.extend(t),
                    _ => {}
                }
            }
        }
        for d in &dels {
            for a in &adds {
                v.related.entry(d.clone()).or_default().insert(a.clone());
            }
        }
    }
    if v.from.is_some() && v.to.is_some() {
        for action in root
            .elements()
            .filter(|e| vns::is_base(e.ns()) && e.local() == "action")
        {
            for e in action.elements() {
                let n = e.ns();
                if vns::is_concept_use(n) {
                    v.concept_use_event(e);
                } else if vns::is_concept_details(n) {
                    v.concept_details_event(e);
                } else if n == vns::VERRELS {
                    v.relationship_set_event(e);
                } else if vns::is_aspects(n) {
                    v.aspects_event(e);
                }
            }
        }
    }
    v.diags
}

/// DTS errors that make the DTS identifier itself invalid: documents that cannot be loaded and
/// hrefs that do not resolve. (Content errors in the DTS are what the versioning tests vary,
/// e.g. custom locators, so they do not invalidate the report.)
fn is_identifier_error(code: &str) -> bool {
    let l = code.rsplit(':').next().unwrap_or(code);
    matches!(
        l,
        "IOerror"
            | "locatorHref"
            | "hrefIdNotFound"
            | "hrefFileNotFound"
            | "schemaRefHref"
            | "linkbaseRefHref"
            | "simpleLinkHref"
    )
}

/// A DTS with lookup indexes.
struct SideIdx<'a> {
    dts: &'a Dts,
    namespaces: HashSet<&'a str>,
    res_by_node: HashMap<(DocId, NodeId), ResourceId>,
    linkroles: HashSet<&'a str>,
    arcroles: HashSet<&'a str>,
    custom_locs: CustomLocs,
}

impl<'a> SideIdx<'a> {
    fn new(s: &'a DtsSide) -> SideIdx<'a> {
        let dts = &s.dts;
        let namespaces = dts
            .documents
            .iter()
            .filter(|d| d.kind == crossfoot_core::DocKind::Schema)
            .filter_map(|d| d.target_namespace.as_deref())
            .collect();
        let res_by_node = dts
            .resources
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.doc, r.node), ResourceId(i as u32)))
            .collect();
        let mut linkroles = HashSet::new();
        let mut arcroles = HashSet::new();
        for a in &dts.arcs {
            linkroles.insert(&*a.link_role);
            arcroles.insert(&*a.arcrole);
        }
        SideIdx {
            custom_locs: custom_locators(dts),
            dts,
            namespaces,
            res_by_node,
            linkroles,
            arcroles,
        }
    }
    fn is_element_in_group(&self, q: &QName, head: &str) -> bool {
        self.dts.schemas.elements.contains_key(q)
            && self
                .dts
                .schemas
                .substitution_chain(q)
                .iter()
                .any(|h| h.is(XL, head))
    }
    fn linkrole_ok(&self, lr: &str) -> Result<(), &'static str> {
        if lr != role::LINK && !self.dts.role_types.contains_key(lr) {
            return Err("is not defined");
        }
        if !self.linkroles.contains(lr) {
            return Err("is not used");
        }
        Ok(())
    }
    fn arcrole_ok(&self, ar: &str) -> Result<(), &'static str> {
        if !STD_ARCROLES.contains(&ar) && !self.dts.arcrole_types.contains_key(ar) {
            return Err("is not defined");
        }
        if !self.arcroles.contains(ar) {
            return Err("is not used");
        }
        Ok(())
    }
}

struct V<'a> {
    diags: Vec<Diagnostic>,
    ns_to_from: HashMap<String, String>,
    from: Option<SideIdx<'a>>,
    to: Option<SideIdx<'a>>,
    ns_from_to: HashMap<String, String>,
    equivalent: HashMap<QName, QName>,
    related: HashMap<QName, HashSet<QName>>,
}

fn child<'a>(e: Node<'a>, local: &str) -> Option<Node<'a>> {
    e.elements().find(|c| c.local() == local)
}

fn child_qname(e: Node<'_>, local: &str) -> Option<QName> {
    let c = child(e, local)?;
    let n = c.att("name")?;
    c.resolve_qname(n, true)
}

fn child_value(e: Node<'_>, local: &str) -> Option<String> {
    child(e, local)
        .and_then(|c| c.att("value"))
        .map(|s| s.trim().to_string())
}

/// Error-code prefix by event namespace (2010 CR names vs 2013 REC names).
fn concept_ref_code(event_ns: &str) -> &'static str {
    if event_ns.starts_with("http://xbrl.org/2010/") {
        "vercbe:invalidConceptReference"
    } else {
        "vercue:invalidConceptReference"
    }
}

fn details_code(event_ns: &str, local: &str) -> String {
    if event_ns == vns::VERCD {
        format!("vercde:{}", local)
    } else {
        format!("vercee:{}", local)
    }
}

#[derive(Copy, Clone, PartialEq)]
enum ResKind {
    Label,
    Reference,
}

impl<'a> V<'a> {
    fn err(&mut self, code: &str, at: Node<'_>, msg: String) {
        self.diags.push(Diagnostic::error(code, msg).at(at));
    }

    /// Concept of a side by name; names written with the other side's namespace are accepted
    /// through the report's namespace renames.
    fn lookup(&self, is_from: bool, q: &Option<QName>) -> Option<&'a Concept> {
        let side = if is_from {
            self.from.as_ref()?
        } else {
            self.to.as_ref()?
        };
        let q = q.as_ref()?;
        if let Some(c) = side.dts.concepts.get(q) {
            return Some(c);
        }
        let map = if is_from {
            &self.ns_to_from
        } else {
            &self.ns_from_to
        };
        let n = map.get(&*q.ns)?;
        side.dts.concepts.get(&QName::new(n, &q.local))
    }

    fn map_to(&self, q: &QName) -> QName {
        match self.ns_from_to.get(&*q.ns) {
            Some(n) => QName::new(n, &q.local),
            None => q.clone(),
        }
    }

    fn check_report_refs(&mut self, root: Node<'_>, resolver: &dyn Resolver, cache: &DocCache) {
        for r in root.elements() {
            if !(vns::is_base(r.ns()) && r.local() == "reportRef") {
                continue;
            }
            match r.attr(ns::XLINK, "type") {
                Some("simple") => {}
                other => self.err(
                    "vere:invalidXlinkType",
                    r,
                    format!("reportRef xlink:type {:?} must be \"simple\"", other),
                ),
            }
            match r.attr(ns::XLINK, "arcrole").map(str::trim) {
                None => self.err(
                    "vere:missingXlinkArcrole",
                    r,
                    "reportRef xlink:arcrole is missing".into(),
                ),
                Some(a) if a == vns::RELATED_REPORT_2010 || a == vns::RELATED_REPORT_2013 => {}
                Some(a) => self.err(
                    "vere:invalidXlinkArcrole",
                    r,
                    format!("reportRef xlink:arcrole {} is invalid", a),
                ),
            }
            let Some(href) = r.attr(ns::XLINK, "href") else {
                continue;
            };
            let uri = resolve_uri(&r.base_uri(), href.trim());
            // only XML documents can be versioning reports; others (notes) are not checked
            let Ok(rdoc) = cache.get_or_parse(&uri, resolver) else {
                continue;
            };
            if let Some(problem) = structural_problem(&rdoc) {
                self.err(
                    "vere:invalidReferencedVersioningReport",
                    r,
                    format!(
                        "related report {} is not a valid versioning report: {}",
                        uri, problem
                    ),
                );
            }
        }
    }

    fn base_event(&mut self, e: Node<'_>) {
        let f = child_value(e, "fromURI");
        let t = child_value(e, "toURI");
        let (Some(f), Some(t)) = (f, t) else {
            return;
        };
        if e.local() == "namespaceRename" {
            self.ns_from_to.insert(f.clone(), t.clone());
            self.ns_to_from.insert(t.clone(), f.clone());
            let bad_from = self
                .from
                .as_ref()
                .map(|s| !s.namespaces.contains(f.as_str()));
            let bad_to = self.to.as_ref().map(|s| !s.namespaces.contains(t.as_str()));
            if bad_from == Some(true) {
                self.err(
                    "vere:invalidNamespaceMapping",
                    e,
                    format!(
                        "namespaceRename fromURI {} does not reference a schema in fromDTS",
                        f
                    ),
                );
            }
            if bad_to == Some(true) {
                self.err(
                    "vere:invalidNamespaceMapping",
                    e,
                    format!(
                        "namespaceRename toURI {} does not reference a schema in toDTS",
                        t
                    ),
                );
            }
        } else {
            let bad_from = self
                .from
                .as_ref()
                .map(|s| !s.dts.role_types.contains_key(f.as_str()));
            let bad_to = self
                .to
                .as_ref()
                .map(|s| !s.dts.role_types.contains_key(t.as_str()));
            if bad_from == Some(true) {
                self.err(
                    "vere:invalidRoleChange",
                    e,
                    format!(
                        "roleChange fromURI {} does not reference a roleType in fromDTS",
                        f
                    ),
                );
            }
            if bad_to == Some(true) {
                self.err(
                    "vere:invalidRoleChange",
                    e,
                    format!(
                        "roleChange toURI {} does not reference a roleType in toDTS",
                        t
                    ),
                );
            }
        }
    }

    fn concept_use_event(&mut self, e: Node<'_>) {
        let name = e.local();
        if !matches!(name, "conceptRename" | "conceptAdd" | "conceptDelete") {
            return;
        }
        let code = concept_ref_code(e.ns());
        let fq = child_qname(e, "fromConcept");
        let tq = child_qname(e, "toConcept");
        if name != "conceptAdd" && self.lookup(true, &fq).is_none() {
            let m = format!(
                "{} fromConcept {:?} does not reference a concept in fromDTS",
                name,
                fq.map(|q| q.clark())
            );
            self.err(code, e, m);
        }
        if name != "conceptDelete" && self.lookup(false, &tq).is_none() {
            let m = format!(
                "{} toConcept {:?} does not reference a concept in toDTS",
                name,
                tq.map(|q| q.clark())
            );
            self.err(code, e, m);
        }
    }

    fn concept_details_event(&mut self, e: Node<'_>) {
        let name = e.local();
        let evns = e.ns();
        let fq = child_qname(e, "fromConcept");
        let tq = child_qname(e, "toConcept");
        let from = self.from.as_ref().unwrap();
        let to = self.to.as_ref().unwrap();
        let fc = self.lookup(true, &fq);
        let tc = self.lookup(false, &tq);
        let mut errs: Vec<(String, String)> = Vec::new();
        let code = concept_ref_code(evns).to_string();
        let has_from = !name.ends_with("Add") || child(e, "fromConcept").is_some();
        let has_to = !name.ends_with("Delete") || child(e, "toConcept").is_some();
        if has_from && fc.is_none() {
            errs.push((
                code.clone(),
                format!(
                    "{} fromConcept {:?} does not reference a concept in fromDTS",
                    name,
                    fq.as_ref().map(|q| q.clark())
                ),
            ));
        }
        if has_to && tc.is_none() {
            errs.push((
                code.clone(),
                format!(
                    "{} toConcept {:?} does not reference a concept in toDTS",
                    name,
                    tq.as_ref().map(|q| q.clark())
                ),
            ));
        }
        // correspondence
        if let (Some(fc), Some(tc)) = (fc, tc) {
            let mapped = self.map_to(&fc.qname);
            let ok = mapped == tc.qname
                || self.equivalent.get(&fc.qname) == Some(&tc.qname)
                || self
                    .related
                    .get(&fc.qname)
                    .map(|s| s.contains(&tc.qname))
                    .unwrap_or(false);
            if !ok {
                errs.push((
                    details_code(evns, "invalidConceptCorrespondence"),
                    format!(
                        "{} fromConcept {} and toConcept {} must be equivalent or related",
                        name,
                        fc.qname.clark(),
                        tc.qname.clark()
                    ),
                ));
            }
        }
        // custom attributes
        let attr_children: &[&str] = match name {
            "conceptAttributeDelete" => &["fromCustomAttribute"],
            "conceptAttributeAdd" => &["toCustomAttribute"],
            "conceptAttributeChange" | "attributeDefinitionChange" => {
                &["fromCustomAttribute", "toCustomAttribute"]
            }
            _ => &[],
        };
        for a in attr_children {
            if let Some(c) = child(e, a) {
                let nm = c.att("name").unwrap_or("").trim();
                let ns_ = match c.att("namespace") {
                    Some(n) => Some(n.trim().to_string()),
                    None => c
                        .resolve_qname(nm, false)
                        .map(|q| q.ns.to_string())
                        .filter(|n| !n.is_empty()),
                };
                let bad = match &ns_ {
                    None => true,
                    Some(n) => n.is_empty() || n == ns::XBRLI || n == ns::XSD,
                };
                if bad {
                    errs.push((
                        details_code(evns, "illegalCustomAttributeEvent"),
                        format!("{} {} {} has an invalid namespace {:?}", name, a, nm, ns_),
                    ));
                }
            }
        }
        // item / tuple identifiers
        if name == "tupleContentModelChange" {
            for c in [fc, tc].into_iter().flatten() {
                if c.kind != ConceptKind::Tuple {
                    errs.push((
                        details_code(evns, "invalidTupleConceptIdentifier"),
                        format!("{} concept {} is not a tuple", name, c.qname.clark()),
                    ));
                }
            }
        }
        if matches!(
            name,
            "conceptPeriodTypeChange" | "conceptPeriodtypeChange" | "conceptBalanceChange"
        ) {
            for c in [fc, tc].into_iter().flatten() {
                if c.kind == ConceptKind::Tuple {
                    errs.push((
                        details_code(evns, "invalidItemConceptIdentifier"),
                        format!("{} concept {} is not an item", name, c.qname.clark()),
                    ));
                }
            }
        }
        // resources
        let kind = if name.starts_with("conceptLabel") {
            Some(ResKind::Label)
        } else if name.starts_with("conceptReference") {
            Some(ResKind::Reference)
        } else {
            None
        };
        if let Some(kind) = kind {
            let mut elems = Vec::new();
            for (side, concept, child_name) in [(from, fc, "fromResource"), (to, tc, "toResource")]
            {
                let Some(rc) = child(e, child_name) else {
                    continue;
                };
                let value = rc.att("value").unwrap_or("").trim();
                let Some(concept) = concept else {
                    // the concept is already reported; the identifier must still be a resource
                    let href = resolve_uri(&rc.base_uri(), value);
                    let is_res = crossfoot_dts::resolve_href(side.dts, &href)
                        .map(|dn| side.res_by_node.contains_key(&dn))
                        .unwrap_or(false);
                    if !is_res {
                        errs.push((
                            details_code(evns, "invalidResourceIdentifier"),
                            format!(
                                "{} {} {} is not a resource in its DTS",
                                name, child_name, value
                            ),
                        ));
                    }
                    continue;
                };
                match check_resource(side, concept, &resolve_uri(&rc.base_uri(), value), kind) {
                    Ok(el) => elems.push(el),
                    Err((local, m)) => errs.push((
                        details_code(evns, local),
                        format!("{} {} {}: {}", name, child_name, value, m),
                    )),
                }
            }
            if elems.len() == 2 && elems[0] != elems[1] {
                let local = if kind == ResKind::Label {
                    "invalidConceptLabelIdentifier"
                } else {
                    "invalidConceptReferenceIdentifier"
                };
                errs.push((
                    details_code(evns, local),
                    format!(
                        "{}: from resource is {} but to resource is {}",
                        name,
                        elems[0].clark(),
                        elems[1].clark()
                    ),
                ));
            }
        }
        for (c, m) in errs {
            self.err(&c, e, m);
        }
    }

    fn relationship_set_event(&mut self, e: Node<'_>) {
        if !matches!(
            e.local(),
            "relationshipSetModelChange" | "relationshipSetModelAdd" | "relationshipSetModelDelete"
        ) {
            return;
        }
        let mut errs: Vec<(&'static str, String)> = Vec::new();
        for rs_side in e.elements() {
            let is_from = match rs_side.local() {
                "fromRelationshipSet" => true,
                "toRelationshipSet" => false,
                _ => continue,
            };
            let side = if is_from {
                self.from.as_ref().unwrap()
            } else {
                self.to.as_ref().unwrap()
            };
            for rs in rs_side
                .elements()
                .filter(|c| c.local() == "relationshipSet")
            {
                let mut valid = true;
                let link = rs.att("link").and_then(|l| rs.resolve_qname(l, false));
                let arc = rs.att("arc").and_then(|l| rs.resolve_qname(l, false));
                let linkrole = rs.att("linkrole").map(str::trim);
                let arcrole_ = rs.att("arcrole").map(str::trim);
                if let Some(l) = rs.att("link") {
                    if !link
                        .as_ref()
                        .map(|q| side.is_element_in_group(q, "extended"))
                        .unwrap_or(false)
                    {
                        errs.push((
                            "verrelse:invalidLinkElementReferenceEvent",
                            format!("link {} is not an extended link element in its DTS", l),
                        ));
                        valid = false;
                    }
                }
                if let Some(a) = rs.att("arc") {
                    if !arc
                        .as_ref()
                        .map(|q| side.is_element_in_group(q, "arc"))
                        .unwrap_or(false)
                    {
                        errs.push((
                            "verrelse:invalidArcElementReferenceEvent",
                            format!("arc {} is not an arc element in its DTS", a),
                        ));
                        valid = false;
                    }
                }
                if let Some(lr) = linkrole {
                    if let Err(m) = side.linkrole_ok(lr) {
                        errs.push((
                            "verrelse:invalidLinkrole",
                            format!("linkrole {} {} in its DTS", lr, m),
                        ));
                        valid = false;
                    }
                }
                if let Some(ar) = arcrole_ {
                    if let Err(m) = side.arcrole_ok(ar) {
                        errs.push((
                            "verrelse:invalidArcrole",
                            format!("arcrole {} {} in its DTS", ar, m),
                        ));
                        valid = false;
                    }
                }
                for r in rs.elements().filter(|c| c.local() == "relationships") {
                    let fq = r.att("fromName").and_then(|n| r.resolve_qname(n, true));
                    let tq = r.att("toName").and_then(|n| r.resolve_qname(n, true));
                    let mut ok = true;
                    let fcon = self.lookup(is_from, &fq);
                    let tcon = self.lookup(is_from, &tq);
                    if fcon.is_none() {
                        errs.push((
                            "verrelse:invalidConceptReferenceEvent",
                            format!(
                                "relationships fromName {:?} is not a concept in its DTS",
                                r.att("fromName")
                            ),
                        ));
                        ok = false;
                    }
                    if r.att("toName").is_some() && tcon.is_none() {
                        errs.push((
                            "verrelse:invalidConceptReferenceEvent",
                            format!(
                                "relationships toName {:?} is not a concept in its DTS",
                                r.att("toName")
                            ),
                        ));
                        ok = false;
                    }
                    if !(ok && valid) {
                        continue;
                    }
                    let tq2 = tcon.map(|c| c.qname.clone());
                    let n = matching_relationships(
                        side.dts,
                        rs,
                        r,
                        &fcon.unwrap().qname,
                        tq2.as_ref(),
                        link.as_ref(),
                        arc.as_ref(),
                        linkrole,
                        arcrole_,
                    );
                    if n == 0 || (n > 1 && tq2.is_some()) {
                        errs.push((
                            "verrelse:invalidRelationshipReference",
                            format!(
                                "{} relationship(s) found from {:?} to {:?}",
                                n,
                                r.att("fromName"),
                                r.att("toName")
                            ),
                        ));
                    }
                }
            }
        }
        for (c, m) in errs {
            self.err(c, e, m);
        }
    }

    fn aspects_event(&mut self, e: Node<'_>) {
        if !matches!(
            e.local(),
            "aspectModelChange" | "aspectModelAdd" | "aspectModelDelete"
        ) {
            return;
        }
        let is_dim2013 = e.ns() == vns::VERDIM;
        let mut errs: Vec<(String, String)> = Vec::new();
        for aspects in e.elements() {
            let is_from = match aspects.local() {
                "fromAspects" => true,
                "toAspects" => false,
                _ => continue,
            };
            let side = if is_from {
                self.from.as_ref().unwrap()
            } else {
                self.to.as_ref().unwrap()
            };
            let item_ok = |n: Node<'_>| -> bool {
                let q = n.att("name").and_then(|x| n.resolve_qname(x, true));
                matches!(self.lookup(is_from, &q), Some(k) if k.kind == ConceptKind::Item)
            };
            let mut seen_dims: HashSet<QName> = HashSet::new();
            for a in aspects.elements() {
                let q = a.att("name").and_then(|n| a.resolve_qname(n, true));
                match a.local() {
                    "concept" => {
                        check_item(item_ok(a), a, &mut errs);
                        check_network(side, a, is_dim2013, &mut errs);
                    }
                    "concepts" => {
                        for c in a.elements().filter(|c| c.local() == "concept") {
                            check_item(item_ok(c), c, &mut errs);
                            check_network(side, c, is_dim2013, &mut errs);
                        }
                    }
                    "explicitDimension" | "typedDimension" => {
                        let typed = a.local() == "typedDimension";
                        match self.lookup(is_from, &q) {
                            None => errs.push((
                                "vercbe:invalidConceptReference".into(),
                                format!(
                                    "dimension {:?} is not a concept in its DTS",
                                    a.att("name")
                                ),
                            )),
                            Some(c) => {
                                let is_typed = c
                                    .attrs
                                    .iter()
                                    .any(|(k, _)| k.is(ns::XBRLDT, "typedDomainRef"));
                                if c.kind != ConceptKind::Dimension || is_typed != typed {
                                    let local = if typed {
                                        "invalidTypedDimensionIdentifier"
                                    } else {
                                        "invalidExplicitDimensionIdentifier"
                                    };
                                    errs.push((
                                        format!("verdime:{}", local),
                                        format!(
                                            "{} is not a {} dimension",
                                            c.qname.clark(),
                                            if typed { "typed" } else { "explicit" }
                                        ),
                                    ));
                                }
                                if !seen_dims.insert(c.qname.clone()) {
                                    let local = if typed {
                                        "duplicateTypedDimensionAspect"
                                    } else {
                                        "duplicateExplicitDimensionAspect"
                                    };
                                    errs.push((
                                        format!("verdime:{}", local),
                                        format!("dimension {} is duplicated", c.qname.clark()),
                                    ));
                                }
                            }
                        }
                        for m in a.elements().filter(|c| c.local() == "member") {
                            let mq = m.att("name").and_then(|n| m.resolve_qname(n, true));
                            if self.lookup(is_from, &mq).is_none() {
                                errs.push((
                                    "vercbe:invalidConceptReference".into(),
                                    format!(
                                        "member {:?} is not a concept in its DTS",
                                        m.att("name")
                                    ),
                                ));
                            }
                            check_network(side, m, is_dim2013, &mut errs);
                        }
                    }
                    _ => {}
                }
            }
        }
        for (c, m) in errs {
            self.err(&c, e, m);
        }
    }
}

fn check_item(ok: bool, c: Node<'_>, errs: &mut Vec<(String, String)>) {
    match ok {
        true => {}
        false => errs.push((
            "vercbe:invalidConceptReference".into(),
            format!("concept {:?} is not an item in its DTS", c.att("name")),
        )),
    }
}

/// Network attributes of an aspect concept/member: 2010 attributes on the element, or a 2013
/// `verdim:network` / `verdim:drsNetwork` child.
fn check_network(
    side: &SideIdx<'_>,
    el: Node<'_>,
    dim2013: bool,
    errs: &mut Vec<(String, String)>,
) {
    let holder = el
        .elements()
        .find(|c| matches!(c.local(), "network" | "drsNetwork"))
        .unwrap_or(el);
    let get = |n: &str| holder.att(n).map(str::trim);
    let linkrole = get("linkrole").or_else(|| get("linkRole"));
    let arcrole_ = get("arcrole").or_else(|| get("arcRole"));
    let link = get("link");
    let arc = get("arc");
    let axis = get("axis");
    if linkrole.is_none() && arcrole_.is_none() && link.is_none() && arc.is_none() && axis.is_none()
    {
        return;
    }
    let (c_uri, c_arc, c_link, c_miss_ar, c_miss_lr) = if dim2013 {
        (
            "verdime:invalidURI",
            "verdime:invalidArcElement",
            "verdime:invalidLinkElement",
            "verdime:missingAxisArcroleAttribute",
            "verdime:missingAxisLinkroleAttribute",
        )
    } else {
        (
            "veriae:badUri",
            "veriae:badArcElement",
            "veriae:badLinkElement",
            "veriae:missingAxisArcroleAttribute",
            "veriae:missingAxisLinkroleAttribute",
        )
    };
    match arcrole_ {
        None => errs.push((c_miss_ar.into(), "network arcrole is missing".into())),
        Some(ar) => {
            if let Err(m) = side.arcrole_ok(ar) {
                errs.push((c_uri.into(), format!("arcrole {} {} in its DTS", ar, m)));
            }
        }
    }
    match linkrole {
        None => errs.push((c_miss_lr.into(), "network linkrole is missing".into())),
        Some(lr) => {
            if let Err(m) = side.linkrole_ok(lr) {
                errs.push((c_uri.into(), format!("linkrole {} {} in its DTS", lr, m)));
            }
        }
    }
    if let Some(l) = link {
        let q = holder.resolve_qname(l, false);
        if !q
            .as_ref()
            .map(|q| side.is_element_in_group(q, "extended"))
            .unwrap_or(false)
        {
            errs.push((
                c_link.into(),
                format!("link {} is not an extended link element", l),
            ));
        }
    }
    if let Some(a) = arc {
        let q = holder.resolve_qname(a, false);
        if !q
            .as_ref()
            .map(|q| side.is_element_in_group(q, "arc"))
            .unwrap_or(false)
        {
            errs.push((c_arc.into(), format!("arc {} is not an arc element", a)));
        }
    }
}

/// Effective relationships matching a `verrels:relationships` element.
#[allow(clippy::too_many_arguments)]
fn matching_relationships(
    dts: &Dts,
    _rs: Node<'_>,
    r: Node<'_>,
    from: &QName,
    to: Option<&QName>,
    link: Option<&QName>,
    arc: Option<&QName>,
    linkrole: Option<&str>,
    arcrole_: Option<&str>,
) -> usize {
    let filters: Vec<(&str, &str)> = r
        .attributes()
        .iter()
        .filter(|a| {
            a.name.ns.is_empty() && !matches!(&*a.name.local, "fromName" | "toName" | "axis")
        })
        .map(|a| (&*a.name.local, &*a.value))
        .collect();
    let fe = Endpoint::Concept(from.clone());
    let te = to.map(|t| Endpoint::Concept(t.clone()));
    let mut n = 0;
    for (k, rels) in &dts.networks {
        if arcrole_.map(|a| *k.arcrole != *a).unwrap_or(false)
            || linkrole.map(|l| *k.link_role != *l).unwrap_or(false)
            || link.map(|l| k.link_name != *l).unwrap_or(false)
            || arc.map(|a| k.arc_name != *a).unwrap_or(false)
        {
            continue;
        }
        for id in rels {
            let rel = dts.rel(*id);
            if rel.from != fe {
                continue;
            }
            if let Some(te) = &te {
                if &rel.to != te {
                    continue;
                }
            }
            let arc_node = dts.arc_node(*id);
            let all = filters.iter().all(|(name, val)| {
                arc_node
                    .attributes()
                    .iter()
                    .find(|a| &*a.name.local == *name)
                    .map(|a| values_equal(&a.value, val))
                    .unwrap_or(false)
            });
            if all {
                n += 1;
            }
        }
    }
    n
}

fn values_equal(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a == b {
        return true;
    }
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Check a label/reference resource identifier for a concept; returns the resource element
/// name, or (error local name, message).
fn check_resource(
    side: &SideIdx<'_>,
    concept: &Concept,
    href: &str,
    kind: ResKind,
) -> Result<QName, (&'static str, String)> {
    let dts = side.dts;
    let ident = match kind {
        ResKind::Label => "invalidConceptLabelIdentifier",
        ResKind::Reference => "invalidConceptReferenceIdentifier",
    };
    let Some((d, n)) = crossfoot_dts::resolve_href(dts, href) else {
        return Err((
            "invalidResourceIdentifier",
            "does not resolve to an element in its DTS".into(),
        ));
    };
    let Some(&rid) = side.res_by_node.get(&(d, n)) else {
        let node = dts.node(d, n);
        if node.is(ns::XSD, "element") && dts.concepts.values().any(|c| c.doc == d && c.node == n) {
            return Err((
                "invalidConceptResourceIdentifier",
                "identifies a concept, not a resource of the concept".into(),
            ));
        }
        return Err((
            "invalidResourceIdentifier",
            "is not a resource in its DTS".into(),
        ));
    };
    let res = dts.resource(rid);
    let el = res.element.clone();
    let (std_res, gen_res) = match kind {
        ResKind::Label => (
            QName::new(ns::LINK, "label"),
            QName::new(GEN_LABEL_NS, "label"),
        ),
        ResKind::Reference => (
            QName::new(ns::LINK, "reference"),
            QName::new(GEN_REF_NS, "reference"),
        ),
    };
    if el != std_res && el != gen_res {
        return Err((
            ident,
            format!(
                "{} is not a {}",
                el.clark(),
                if kind == ResKind::Label {
                    "label"
                } else {
                    "reference"
                }
            ),
        ));
    }
    let arcroles: [&str; 2] = match kind {
        ResKind::Label => [arcrole::CONCEPT_LABEL, arcrole::ELEMENT_LABEL],
        ResKind::Reference => [arcrole::CONCEPT_REFERENCE, arcrole::ELEMENT_REFERENCE],
    };
    let target = Endpoint::Resource(rid);
    let ce = Endpoint::Concept(concept.qname.clone());
    // any effective relationship from the concept to the resource (the arcrole itself may be
    // what changed); its locator must be a real locator (link:loc)
    for rels in dts.networks.values() {
        for &id in rels {
            let r = dts.rel(id);
            if r.to != target || r.from != ce {
                continue;
            }
            if !from_locator_is_loc(dts, &side.custom_locs, id) {
                return Err((ident, "is reached through a custom locator element".into()));
            }
            let ok = if &*r.arcrole == arcroles[0] {
                el == std_res && r.link_name.ns.as_ref() == ns::LINK
            } else if &*r.arcrole == arcroles[1] {
                el == gen_res
            } else {
                true
            };
            return if ok {
                Ok(el)
            } else {
                Err((
                    ident,
                    "has unexpected link, arc or resource elements".into(),
                ))
            };
        }
    }
    let other = arcroles.iter().any(|ar| {
        dts.relationships(ar, None)
            .any(|(_, r)| r.to == target && matches!(r.from, Endpoint::Concept(_)))
    });
    if other {
        Err((
            "invalidConceptResourceIdentifier",
            format!("is not a resource of {}", concept.qname.clark()),
        ))
    } else {
        Err((
            ident,
            format!(
                "has no effective relationship from {}",
                concept.qname.clark()
            ),
        ))
    }
}

/// The arc's `xlink:from` locator(s) are `link:loc` elements.
/// Locators that are not `link:loc` (custom locator elements), as (document, extended link
/// element, xlink:label).
pub(crate) type CustomLocs = HashSet<(DocId, NodeId, String)>;

pub(crate) fn custom_locators(dts: &Dts) -> CustomLocs {
    let mut out = HashSet::new();
    for (i, d) in dts.documents.iter().enumerate() {
        if d.kind != crossfoot_core::DocKind::Linkbase && d.kind != crossfoot_core::DocKind::Schema
        {
            continue;
        }
        let Some(root) = d.doc.document_element() else {
            continue;
        };
        for n in root.descendant_elements() {
            if n.attr(ns::XLINK, "type") == Some("locator") && !n.is(ns::LINK, "loc") {
                if let (Some(l), Some(p)) = (n.attr(ns::XLINK, "label"), n.parent_element()) {
                    out.insert((DocId(i as u32), p.id, l.to_string()));
                }
            }
        }
    }
    out
}

/// The arc's `xlink:from` locator(s) are `link:loc` elements.
pub(crate) fn from_locator_is_loc(dts: &Dts, custom: &CustomLocs, id: RelId) -> bool {
    if custom.is_empty() {
        return true;
    }
    let arc = dts.arc_node(id);
    let Some(from) = arc.attr(ns::XLINK, "from") else {
        return true;
    };
    let Some(link) = arc.parent_element() else {
        return true;
    };
    !custom.contains(&(dts.rel(id).doc, link.id, from.to_string()))
}

/// Minimal content-model check of a (related) versioning report.
fn structural_problem(doc: &Document) -> Option<String> {
    let root = doc.document_element()?;
    if !(vns::is_base(root.ns()) && root.local() == "report") {
        return Some(format!(
            "root element {} is not ver:report",
            root.name().clark()
        ));
    }
    let mut have_from = false;
    let mut have_to = false;
    for c in root.elements() {
        if c.ns() == ns::LINK && c.local() == "linkbaseRef" {
            continue;
        }
        if !vns::is_base(c.ns()) {
            return Some(format!("unexpected element {}", c.name().clark()));
        }
        match c.local() {
            "fromDTS" => have_from = true,
            "toDTS" => have_to = true,
            "reportRef" | "assignment" | "action" | "documentation" => {}
            other => return Some(format!("unexpected element ver:{}", other)),
        }
    }
    if !have_from || !have_to {
        return Some("fromDTS or toDTS is missing".into());
    }
    None
}
