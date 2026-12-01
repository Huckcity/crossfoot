//! Linkbases: extended links, locators, resources, arcs, base sets, prohibition and override.

use crate::fx::{FxHashMap as HashMap, FxIndexMap};

use crossfoot_core::xml::{resolve_uri, Node, NodeId};
use crossfoot_core::xsd::XS;
use crossfoot_core::{
    ns, ArcroleType, Atom, BaseSetKey, Decimal, Diagnostic, DocId, DocKind, Dts, Endpoint, QName,
    RelId, Relationship, Resource, ResourceId, RoleType,
};

/// Resolve an href (absolute URI with fragment) to a node in a DTS document. Supports
/// shorthand pointers (`#id`), `element(id)`, `element(/1/2)`, `element(id/3)` and
/// `xpointer(id('x'))`.
pub fn resolve_href(dts: &Dts, href: &str) -> Option<(DocId, NodeId)> {
    let (uri, frag) = match href.find('#') {
        Some(i) => (&href[..i], &href[i + 1..]),
        None => (href, ""),
    };
    let doc_id = dts.doc_by_uri(uri)?;
    let doc = &dts.documents[doc_id.0 as usize].doc;
    if frag.is_empty() {
        return doc.document_element().map(|n| (doc_id, n.id));
    }
    resolve_fragment(doc, frag).map(|n| (doc_id, n))
}

pub fn resolve_fragment(doc: &crossfoot_core::Document, frag: &str) -> Option<NodeId> {
    let decoded;
    let frag = if frag.contains('%') {
        decoded = percent_decode(frag.trim());
        decoded.as_str()
    } else {
        frag.trim()
    };
    // XPointer framework: possibly several schemes; first that resolves wins
    if frag.contains('(') {
        let mut rest = frag;
        while let Some(open) = rest.find('(') {
            let scheme = rest[..open].trim();
            // find the matching close paren
            let mut depth = 0;
            let mut close = None;
            for (i, c) in rest[open..].char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(open + i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let close = close?;
            let data = &rest[open + 1..close];
            let r = match scheme {
                "element" => element_scheme(doc, data),
                "xpointer" => {
                    let d = data.trim();
                    if let Some(inner) = d.strip_prefix("id(").and_then(|x| x.strip_suffix(')')) {
                        let id = inner.trim().trim_matches(|c| c == '\'' || c == '"');
                        doc.by_id(id).map(|n| n.id)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if r.is_some() {
                return r;
            }
            rest = &rest[close + 1..];
        }
        return None;
    }
    doc.by_id(frag).map(|n| n.id)
}

fn element_scheme(doc: &crossfoot_core::Document, data: &str) -> Option<NodeId> {
    let mut parts = data.split('/');
    let first = parts.next()?;
    let mut cur: Node<'_> = if first.is_empty() {
        doc.root()
    } else {
        doc.by_id(first)?
    };
    for p in parts {
        let idx: usize = p.trim().parse().ok()?;
        cur = cur.elements().nth(idx.checked_sub(1)?)?;
    }
    if cur.is_element() {
        Some(cur.id)
    } else {
        None
    }
}

pub(crate) fn build_role_types(dts: &mut Dts) {
    let mut roles: Vec<RoleType> = Vec::new();
    let mut arcroles: Vec<ArcroleType> = Vec::new();
    for (i, d) in dts.documents.iter().enumerate() {
        if d.kind != DocKind::Schema {
            continue;
        }
        let Some(root) = d.doc.document_element() else {
            continue;
        };
        for n in root.descendant_elements() {
            if n.ns() != ns::LINK {
                continue;
            }
            let used_on: Vec<QName> = n
                .elements_named(ns::LINK, "usedOn")
                .filter_map(|u| u.resolve_qname(&u.string_value(), true))
                .collect();
            let definition = n
                .first_element_named(ns::LINK, "definition")
                .map(|x| x.string_value());
            match n.local() {
                "roleType" => roles.push(RoleType {
                    uri: Atom::from(n.att("roleURI").unwrap_or("").trim()),
                    id: n.attr_atom("", "id").cloned(),
                    definition,
                    used_on,
                    doc: DocId(i as u32),
                    node: n.id,
                }),
                "arcroleType" => arcroles.push(ArcroleType {
                    uri: Atom::from(n.att("arcroleURI").unwrap_or("").trim()),
                    id: n.attr_atom("", "id").cloned(),
                    definition,
                    used_on,
                    cycles_allowed: Atom::from(n.att("cyclesAllowed").unwrap_or("").trim()),
                    doc: DocId(i as u32),
                    node: n.id,
                }),
                _ => {}
            }
        }
    }
    for r in roles {
        dts.role_types.entry(r.uri.clone()).or_default().push(r);
    }
    for r in arcroles {
        dts.arcrole_types.entry(r.uri.clone()).or_default().push(r);
    }
}

/// Equivalent-relationship groups of one base set: (from, to, non-exempt attributes) -> arcs.
type EquivGroups = FxIndexMap<(Endpoint, Endpoint, Vec<(QName, String)>), Vec<usize>>;

struct PendingArc {
    rel: Relationship,
    /// Non-exempt attributes, for equivalence.
    key_attrs: Vec<(QName, String)>,
}

/// Resolved document part of locator hrefs: base URI -> href document part -> document.
type HrefDocs = HashMap<String, HashMap<String, Option<DocId>>>;

/// Resolve a locator's href like `resolve_href(dts, &resolve_uri(&loc.base_uri(), href))`,
/// caching the document part per base URI (a large DTS has hundreds of thousands of
/// locators into a few hundred documents).
fn resolve_loc_href(
    dts: &Dts,
    cache: &mut HrefDocs,
    link_base: &str,
    loc: Node<'_>,
    href: &str,
) -> Option<(DocId, NodeId)> {
    let h = href.trim();
    let (doc_part, frag) = match h.find('#') {
        Some(i) => (&h[..i], &h[i + 1..]),
        None => (h, ""),
    };
    // the fast path must give exactly what full URI resolution gives: fragments that dot
    // segment removal could touch, queries and dot-ended paths take the slow path
    let plain = !frag.contains(['/', '.', '?'])
        && !doc_part.contains('?')
        && !doc_part.ends_with('.')
        && loc.attr(crossfoot_core::xml::XML_NS, "base").is_none();
    if !plain {
        return resolve_href(dts, &resolve_uri(&loc.base_uri(), h));
    }
    let doc = match cache.get(link_base).and_then(|m| m.get(doc_part)) {
        Some(d) => *d,
        None => {
            let d = dts.doc_by_uri(&resolve_uri(link_base, doc_part));
            cache
                .entry(link_base.to_string())
                .or_default()
                .insert(doc_part.to_string(), d);
            d
        }
    }?;
    let document = &dts.documents[doc.0 as usize].doc;
    if frag.is_empty() {
        return document.document_element().map(|n| (doc, n.id));
    }
    resolve_fragment(document, frag).map(|n| (doc, n))
}

fn decimal_attr(n: Node<'_>, name: &str) -> Option<Decimal> {
    n.att(name).and_then(|v| Decimal::parse_sci(v.trim()))
}

/// Normalize an attribute value for equivalence comparison (numeric values compare by value).
fn norm_attr_value(v: &str) -> String {
    let t = v.trim();
    if let Some(d) = Decimal::parse_sci(t) {
        return format!("n:{}", d.canonical());
    }
    t.to_string()
}

pub(crate) fn build_linkbases(dts: &mut Dts, diags: &mut Vec<Diagnostic>) {
    // map (doc,node) of every global element declaration to its concept
    let mut concept_at: HashMap<(DocId, NodeId), QName> = HashMap::default();
    for c in dts.concepts.values() {
        concept_at.insert((c.doc, c.node), c.qname.clone());
    }
    let mut resources: Vec<Resource> = Vec::new();
    let mut resource_at: HashMap<(DocId, NodeId), ResourceId> = HashMap::default();
    let mut pending: Vec<PendingArc> = Vec::new();
    let mut attr_types: HashMap<(QName, QName), Option<QName>> = HashMap::default();

    // gather all link:linkbase elements (standalone or embedded in schema appinfo)
    let mut linkbase_roots: Vec<(DocId, NodeId)> = Vec::new();
    for (i, d) in dts.documents.iter().enumerate() {
        match d.kind {
            DocKind::Linkbase => {
                if let Some(r) = d.doc.document_element() {
                    linkbase_roots.push((DocId(i as u32), r.id));
                }
            }
            DocKind::Schema => {
                if let Some(r) = d.doc.document_element() {
                    for n in r.descendant_elements() {
                        if n.is(ns::LINK, "linkbase") {
                            linkbase_roots.push((DocId(i as u32), n.id));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // first pass: resources (so arcs to resources in other links/documents resolve)
    for &(doc_id, root_id) in &linkbase_roots {
        let doc = dts.documents[doc_id.0 as usize].doc.clone();
        let root = doc.node(root_id);
        for link in root.elements() {
            if link.attr(ns::XLINK, "type") != Some("extended") {
                continue;
            }
            let link_role = Atom::from(link.attr(ns::XLINK, "role").unwrap_or("").trim());
            for r in link.elements() {
                if r.attr(ns::XLINK, "type") == Some("resource") {
                    let id = ResourceId(resources.len() as u32);
                    resource_at.insert((doc_id, r.id), id);
                    resources.push(Resource {
                        doc: doc_id,
                        node: r.id,
                        element: r.name().clone(),
                        role: r.attr_atom(ns::XLINK, "role").cloned(),
                        lang: r.lang().map(Atom::from),
                        xlabel: Atom::from(r.attr(ns::XLINK, "label").unwrap_or("")),
                        id: r.attr_atom("", "id").cloned(),
                        link_role: link_role.clone(),
                    });
                }
            }
        }
    }

    // second pass: locators + arcs
    let mut href_docs: HrefDocs = HashMap::default();
    for &(doc_id, root_id) in &linkbase_roots {
        let doc = dts.documents[doc_id.0 as usize].doc.clone();
        let root = doc.node(root_id);
        for link in root.elements() {
            if link.attr(ns::XLINK, "type") != Some("extended") {
                continue;
            }
            let link_role = Atom::from(link.attr(ns::XLINK, "role").unwrap_or("").trim());
            let link_name = link.name().clone();
            let link_base = link.base_uri();
            // label -> endpoints
            let mut labels: HashMap<&str, Vec<Endpoint>> = HashMap::default();
            for c in link.elements() {
                match c.attr(ns::XLINK, "type") {
                    Some("locator") => {
                        let Some(label) = c.attr(ns::XLINK, "label") else {
                            continue;
                        };
                        let Some(h) = c.attr(ns::XLINK, "href") else {
                            continue;
                        };
                        let ep = match resolve_loc_href(dts, &mut href_docs, &link_base, c, h) {
                            Some((d, n)) => {
                                if let Some(q) = concept_at.get(&(d, n)) {
                                    Endpoint::Concept(q.clone())
                                } else if let Some(rid) = resource_at.get(&(d, n)) {
                                    Endpoint::Resource(*rid)
                                } else {
                                    Endpoint::Element(d, n)
                                }
                            }
                            None => {
                                // only link:loc drives discovery; custom locators may point
                                // outside the DTS (XBRL 2.1 §3.2, conformance 230-02)
                                if !c.is(ns::LINK, "loc") {
                                    continue;
                                }
                                diags.push(
                                    Diagnostic::error(
                                        "xbrl.3.5.3.7.2:locatorHref",
                                        format!("locator href {} does not resolve", h),
                                    )
                                    .at(c),
                                );
                                continue;
                            }
                        };
                        labels.entry(label).or_default().push(ep);
                    }
                    Some("resource") => {
                        if let (Some(label), Some(rid)) =
                            (c.attr(ns::XLINK, "label"), resource_at.get(&(doc_id, c.id)))
                        {
                            labels
                                .entry(label)
                                .or_default()
                                .push(Endpoint::Resource(*rid));
                        }
                    }
                    _ => {}
                }
            }
            for arc in link.elements() {
                if arc.attr(ns::XLINK, "type") != Some("arc") {
                    continue;
                }
                let (Some(from), Some(to)) =
                    (arc.attr(ns::XLINK, "from"), arc.attr(ns::XLINK, "to"))
                else {
                    continue;
                };
                let arcrole = Atom::from(arc.attr(ns::XLINK, "arcrole").unwrap_or("").trim());
                let (Some(froms), Some(tos)) = (labels.get(from), labels.get(to)) else {
                    continue;
                };
                let order = decimal_attr(arc, "order").unwrap_or_else(|| Decimal::from_i64(1));
                let priority: i32 = arc
                    .att("priority")
                    .and_then(|p| p.trim().parse().ok())
                    .unwrap_or(0);
                let prohibited = arc
                    .att("use")
                    .map(|u| u.trim() == "prohibited")
                    .unwrap_or(false);
                let weight = decimal_attr(arc, "weight");
                let preferred_label = arc.attr_atom("", "preferredLabel").cloned();
                let mut key_attrs: Vec<(QName, String)> = Vec::new();
                for a in arc.attributes() {
                    if a.name.ns.as_ref() == ns::XLINK
                        || (a.name.ns.is_empty() && matches!(&*a.name.local, "use" | "priority"))
                        || (a.name.ns.as_ref() == "http://www.w3.org/2000/xmlns/")
                    {
                        continue;
                    }
                    let aq = QName::new(&a.name.ns, &a.name.local);
                    let ty = attr_types
                        .entry((arc.name().clone(), aq.clone()))
                        .or_insert_with(|| {
                            let et = dts
                                .schemas
                                .element(arc.name())
                                .and_then(|e| e.type_name.clone());
                            et.and_then(|t| crate::schema_util::attribute_info(dts, &t, &aq))
                                .and_then(|i| i.type_name)
                        })
                        .clone();
                    let v = match ty
                        .and_then(|t| dts.schemas.validate_simple(&t, &a.value, Some(arc)).ok())
                    {
                        Some(val) => crate::schema_util::value_key(&val)
                            .unwrap_or_else(|| format!("#nan#{}", a.value)),
                        None => norm_attr_value(&a.value),
                    };
                    key_attrs.push((aq, v));
                }
                if !key_attrs
                    .iter()
                    .any(|(q, _)| q.ns.is_empty() && &*q.local == "order")
                {
                    key_attrs.push((QName::new("", "order"), "n:1".into()));
                }
                key_attrs.sort_by(|a, b| a.0.cmp(&b.0));
                for f in froms {
                    for t in tos {
                        pending.push(PendingArc {
                            rel: Relationship {
                                arcrole: arcrole.clone(),
                                link_role: link_role.clone(),
                                link_name: link_name.clone(),
                                arc_name: arc.name().clone(),
                                from: f.clone(),
                                to: t.clone(),
                                order: order.clone(),
                                priority,
                                prohibited,
                                weight: weight.clone(),
                                preferred_label: preferred_label.clone(),
                                doc: doc_id,
                                node: arc.id,
                            },
                            key_attrs: key_attrs.clone(),
                        });
                    }
                }
            }
        }
    }

    // base sets, then equivalence groups with prohibition / override
    let mut arcs: Vec<Relationship> = Vec::with_capacity(pending.len());
    let mut groups: FxIndexMap<BaseSetKey, EquivGroups> = FxIndexMap::default();
    for p in pending {
        let idx = arcs.len();
        let key = BaseSetKey {
            arcrole: p.rel.arcrole.clone(),
            link_role: p.rel.link_role.clone(),
            link_name: p.rel.link_name.clone(),
            arc_name: p.rel.arc_name.clone(),
        };
        groups
            .entry(key)
            .or_default()
            .entry((p.rel.from.clone(), p.rel.to.clone(), p.key_attrs))
            .or_default()
            .push(idx);
        arcs.push(p.rel);
    }
    let mut networks: indexmap::IndexMap<BaseSetKey, Vec<RelId>> = indexmap::IndexMap::new();
    for (key, eq) in groups {
        let mut effective: Vec<usize> = Vec::new();
        for (_, members) in eq {
            let maxp = members.iter().map(|&i| arcs[i].priority).max().unwrap();
            let top: Vec<usize> = members
                .iter()
                .copied()
                .filter(|&i| arcs[i].priority == maxp)
                .collect();
            if top.iter().any(|&i| arcs[i].prohibited) {
                continue;
            }
            effective.push(top[0]);
        }
        effective.sort();
        if !effective.is_empty() {
            networks.insert(
                key,
                effective.into_iter().map(|i| RelId(i as u32)).collect(),
            );
        }
    }
    dts.resources = resources;
    dts.arcs = arcs;
    dts.networks = networks;
    let _ = XS;
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}
