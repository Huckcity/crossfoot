//! Taxonomy constraints (`xbrldte:*`).

use crate::fx::{FxMap, FxSet};

use crossfoot_core::xml::resolve_uri;
use crossfoot_core::xsd::XS;
use crossfoot_core::{ns, ConceptKind, Diagnostic, DocKind, Dts, Node, RelId};

use crate::build::{xs_bool, Concepts};
use crate::index::{Index, Kind};

fn qn(dts: &Dts, c: Option<u32>) -> String {
    match c {
        Some(i) => dts
            .concepts
            .get_index(i as usize)
            .map(|(q, _)| q.lexical())
            .unwrap_or_default(),
        None => "(not a concept)".into(),
    }
}

fn at_rel(dts: &Dts, d: Diagnostic, rel: u32) -> Diagnostic {
    d.at(dts.arc_node(RelId(rel)))
}

pub fn validate(dts: &Dts, ix: &Index, cs: &Concepts) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    check_concepts(dts, cs, &mut out);
    check_arc_attributes(dts, &mut out);
    check_relationships(dts, ix, cs, &mut out);
    out
}

fn check_concepts(dts: &Dts, cs: &Concepts, out: &mut Vec<Diagnostic>) {
    for (i, c) in dts.concepts.values().enumerate() {
        let node = dts.concept_node(c);
        match c.kind {
            ConceptKind::Hypercube if !c.is_abstract => out.push(
                Diagnostic::error(
                    "xbrldte:HypercubeElementIsNotAbstractError",
                    format!("hypercube {} must be abstract", c.qname.lexical()),
                )
                .at(node),
            ),
            ConceptKind::Dimension if !c.is_abstract => out.push(
                Diagnostic::error(
                    "xbrldte:DimensionElementIsNotAbstractError",
                    format!("dimension {} must be abstract", c.qname.lexical()),
                )
                .at(node),
            ),
            _ => {}
        }
        if !cs.is_typed(i as u32) {
            continue;
        }
        if c.kind != ConceptKind::Dimension {
            out.push(
                Diagnostic::error(
                    "xbrldte:TypedDomainRefError",
                    format!(
                        "{} has xbrldt:typedDomainRef but is not a dimension",
                        c.qname.lexical()
                    ),
                )
                .at(node),
            );
            continue;
        }
        let raw = c
            .attrs
            .iter()
            .find(|(q, _)| q.is(ns::XBRLDT, "typedDomainRef"))
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default();
        let href = resolve_uri(&node.base_uri(), &raw);
        let (uri, frag) = match href.find('#') {
            Some(p) => (&href[..p], &href[p + 1..]),
            None => (href.as_str(), ""),
        };
        if frag.is_empty() {
            out.push(
                Diagnostic::error(
                    "xbrldte:TypedDimensionURIError",
                    format!(
                        "typedDomainRef {} of {} has no fragment identifier",
                        raw,
                        c.qname.lexical()
                    ),
                )
                .at(node),
            );
            continue;
        }
        let target = dts
            .doc_by_uri(uri)
            .filter(|d| dts.doc(*d).kind == DocKind::Schema)
            .and_then(|d| {
                let doc = &dts.doc(d).doc;
                resolve_fragment(doc, frag).map(|n| (d, n))
            });
        let Some((d, n)) = target else {
            out.push(
                Diagnostic::error(
                    "xbrldte:OutOfDTSSchemaError",
                    format!(
                        "typedDomainRef {} of {} does not resolve to an element in the DTS",
                        raw,
                        c.qname.lexical()
                    ),
                )
                .at(node),
            );
            continue;
        };
        let el = dts.node(d, n);
        let global = el.is(XS, "element")
            && el
                .parent_element()
                .map(|p| p.is(XS, "schema"))
                .unwrap_or(false);
        let is_abstract = xs_bool(el.att("abstract")).unwrap_or(false);
        if !global || is_abstract || el.att("name").is_none() {
            out.push(
                Diagnostic::error(
                    "xbrldte:TypedDimensionError",
                    format!("typedDomainRef {} of {} must identify a non-abstract global element declaration", raw, c.qname.lexical()),
                )
                .at(node),
            );
        }
    }
}

fn resolve_fragment(doc: &crossfoot_core::Document, frag: &str) -> Option<crossfoot_core::NodeId> {
    let frag = frag.trim();
    if let Some(inner) = frag
        .strip_prefix("element(")
        .and_then(|x| x.strip_suffix(')'))
    {
        let mut parts = inner.split('/');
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
        return Some(cur.id);
    }
    if let Some(inner) = frag
        .strip_prefix("xpointer(id(")
        .and_then(|x| x.strip_suffix("))"))
    {
        let id = inner.trim().trim_matches(|c| c == '\'' || c == '"');
        return doc.by_id(id).map(|n| n.id);
    }
    doc.by_id(frag).map(|n| n.id)
}

/// A lenient `xs:anyURI` check in the spirit of Arelle's URI-reference pattern.
fn valid_any_uri(v: &str) -> bool {
    let v = v.trim();
    if v.matches('#').count() > 1 {
        return false;
    }
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if matches!(
            c,
            b' ' | b'<' | b'>' | b'"' | b'{' | b'}' | b'|' | b'\\' | b'^' | b'`'
        ) || c < 0x20
        {
            return false;
        }
        if c == b'%'
            && (i + 2 >= b.len() || !b[i + 1].is_ascii_hexdigit() || !b[i + 2].is_ascii_hexdigit())
        {
            return false;
        }
        i += 1;
    }
    true
}

/// Schema validity of the `xbrldt:*` attributes on arcs (`sche:XmlSchemaError`).
fn check_arc_attributes(dts: &Dts, out: &mut Vec<Diagnostic>) {
    // relationships of one arc element are consecutive in `dts.arcs`
    let mut prev = None;
    for r in &dts.arcs {
        if prev == Some((r.doc, r.node)) {
            continue;
        }
        prev = Some((r.doc, r.node));
        let n = dts.node(r.doc, r.node);
        for a in n.attributes() {
            if &*a.name.ns != ns::XBRLDT {
                continue;
            }
            let v = a.value.trim();
            let ok = match &*a.name.local {
                "contextElement" => matches!(v, "segment" | "scenario"),
                "closed" | "usable" => xs_bool(Some(v)).is_some(),
                "targetRole" => valid_any_uri(v),
                _ => true,
            };
            if !ok {
                out.push(
                    Diagnostic::error(
                        "sche:XmlSchemaError",
                        format!(
                            "attribute xbrldt:{} has an invalid value '{}'",
                            a.name.local, a.value
                        ),
                    )
                    .at(n),
                );
            }
        }
    }
}

/// roleRef URIs declared in a linkbase element.
fn linkbase_role_refs(lb: Option<Node<'_>>) -> FxSet<String> {
    match lb {
        Some(lb) => lb
            .elements_named(ns::LINK, "roleRef")
            .filter_map(|r| r.att("roleURI"))
            .map(|s| s.trim().to_string())
            .collect(),
        None => FxSet::default(),
    }
}

fn is_standard_role(r: &str) -> bool {
    // the only standard extended link role (XBRL 2.1 §3.5.3.3)
    r == crossfoot_core::role::LINK
}

fn check_relationships(dts: &Dts, ix: &Index, cs: &Concepts, out: &mut Vec<Diagnostic>) {
    // targetRole must be declared by a roleRef in the containing linkbase (definition arcs
    // only, every arc including prohibited/overridden ones).
    let mut prev = None;
    let mut refs_by_link: FxMap<(u32, crossfoot_core::NodeId), FxSet<String>> = FxMap::default();
    for r in &dts.arcs {
        if prev == Some((r.doc, r.node)) || !r.arc_name.is(ns::LINK, "definitionArc") {
            continue;
        }
        prev = Some((r.doc, r.node));
        let n = dts.node(r.doc, r.node);
        let Some(tr) = n.attr(ns::XBRLDT, "targetRole") else {
            continue;
        };
        let tr = tr.trim();
        if is_standard_role(tr) || !valid_any_uri(tr) {
            continue;
        }
        // arc → extended link → linkbase
        let lb = n
            .parent_element()
            .and_then(|l| l.parent_element())
            .filter(|l| l.is(ns::LINK, "linkbase"));
        let key = (r.doc.0, lb.map(|l| l.id).unwrap_or(n.id));
        let refs = refs_by_link
            .entry(key)
            .or_insert_with(|| linkbase_role_refs(lb));
        if !refs.contains(tr) {
            out.push(
                Diagnostic::error(
                    "xbrldte:TargetRoleNotResolvedError",
                    format!("targetRole {} has no roleRef in its linkbase", tr),
                )
                .at(n),
            );
        }
    }

    let mut defaults: FxMap<u32, u32> = FxMap::default();
    let mut cycle_done: FxSet<(u32, u32)> = FxSet::default();
    let mut poly_done: FxSet<(u32, u32, u32, u32)> = FxSet::default();
    let mut reach_cache: FxMap<(u32, u32), FxSet<u32>> = FxMap::default();
    let mut pri_cache: FxMap<(u32, u32), FxSet<u32>> = FxMap::default();
    for a in &ix.arcs {
        let (f, t) = (a.from, a.to);
        match a.kind {
            Kind::HypercubeDimension => {
                if !cs.is_hypercube(f) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:HypercubeDimensionSourceError",
                            format!(
                                "hypercube-dimension source {} is not a hypercube",
                                qn(dts, f)
                            ),
                        ),
                        a.rel,
                    ));
                }
                if !cs.is_dimension(t) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:HypercubeDimensionTargetError",
                            format!(
                                "hypercube-dimension target {} is not a dimension",
                                qn(dts, t)
                            ),
                        ),
                        a.rel,
                    ));
                }
            }
            Kind::All | Kind::NotAll => {
                if !cs.is_primary(f) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:HasHypercubeSourceError",
                            format!("has-hypercube source {} is not a primary item", qn(dts, f)),
                        ),
                        a.rel,
                    ));
                }
                if !cs.is_hypercube(t) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:HasHypercubeTargetError",
                            format!("has-hypercube target {} is not a hypercube", qn(dts, t)),
                        ),
                        a.rel,
                    ));
                }
                let n = dts.arc_node(RelId(a.rel));
                if n.attr(ns::XBRLDT, "contextElement").is_none() {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:HasHypercubeMissingContextElementAttributeError",
                            format!(
                                "has-hypercube from {} to {} has no xbrldt:contextElement",
                                qn(dts, f),
                                qn(dts, t)
                            ),
                        ),
                        a.rel,
                    ));
                }
                let (Some(pri), Some(hc)) = (f, t) else {
                    continue;
                };
                let dim_elr = a.consecutive();
                for (dim, dom_elr) in ix.hypercube_dims(hc, dim_elr) {
                    // a directed cycle depends on the domain only (the hypercube cannot be a
                    // domain member without other errors)
                    if cycle_done.insert((dim, dom_elr))
                        && ix.domain_cycle(hc, dim, dom_elr).is_some()
                    {
                        out.push(at_rel(
                            dts,
                            Diagnostic::error(
                                "xbrldte:DRSDirectedCycleError",
                                format!(
                                    "directed cycle in the domain of dimension {} of hypercube {}",
                                    qn(dts, Some(dim)),
                                    qn(dts, Some(hc))
                                ),
                            ),
                            a.rel,
                        ));
                    }
                    if poly_done.insert((pri, a.elr, dim, dom_elr)) {
                        let reach = reach_cache
                            .entry((dim, dom_elr))
                            .or_insert_with(|| ix.domain_reach(dim, dom_elr).usable);
                        if reach.is_empty() {
                            continue;
                        }
                        let items = pri_cache
                            .entry((pri, a.elr))
                            .or_insert_with(|| ix.drs_primary_items(pri, a.elr));
                        let hit = if items.len() <= reach.len() {
                            items.iter().find(|p| reach.contains(p)).copied()
                        } else {
                            reach.iter().find(|p| items.contains(p)).copied()
                        };
                        if let Some(p) = hit {
                            out.push(at_rel(
                                dts,
                                Diagnostic::error(
                                    "xbrldte:PrimaryItemPolymorphismError",
                                    format!("primary item {} is also a member of the domain of dimension {}", qn(dts, Some(p)), qn(dts, Some(dim))),
                                ),
                                a.rel,
                            ));
                        }
                    }
                }
            }
            Kind::DimensionDomain => {
                if !cs.is_dimension(f) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DimensionDomainSourceError",
                            format!("dimension-domain source {} is not a dimension", qn(dts, f)),
                        ),
                        a.rel,
                    ));
                } else if f.map(|f| cs.is_typed(f)).unwrap_or(false) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DimensionDomainSourceError",
                            format!(
                                "dimension-domain source {} is a typed dimension",
                                qn(dts, f)
                            ),
                        ),
                        a.rel,
                    ));
                }
                if !cs.is_primary(t) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DimensionDomainTargetError",
                            format!(
                                "dimension-domain target {} is not a domain member",
                                qn(dts, t)
                            ),
                        ),
                        a.rel,
                    ));
                }
            }
            Kind::DimensionDefault => {
                if !cs.is_dimension(f) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DimensionDefaultSourceError",
                            format!("dimension-default source {} is not a dimension", qn(dts, f)),
                        ),
                        a.rel,
                    ));
                } else if f.map(|f| cs.is_typed(f)).unwrap_or(false) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DimensionDefaultSourceError",
                            format!(
                                "dimension-default source {} is a typed dimension",
                                qn(dts, f)
                            ),
                        ),
                        a.rel,
                    ));
                }
                if !cs.is_primary(t) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DimensionDefaultTargetError",
                            format!(
                                "dimension-default target {} is not a domain member",
                                qn(dts, t)
                            ),
                        ),
                        a.rel,
                    ));
                }
                if let (Some(d), Some(m)) = (f, t) {
                    match defaults.get(&d) {
                        Some(&prev) if prev != m => out.push(at_rel(
                            dts,
                            Diagnostic::error(
                                "xbrldte:TooManyDefaultMembersError",
                                format!(
                                    "dimension {} has defaults {} and {}",
                                    qn(dts, Some(d)),
                                    qn(dts, Some(prev)),
                                    qn(dts, Some(m))
                                ),
                            ),
                            a.rel,
                        )),
                        Some(_) => {}
                        None => {
                            defaults.insert(d, m);
                        }
                    }
                }
            }
            Kind::DomainMember => {
                if !cs.is_primary(f) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DomainMemberSourceError",
                            format!("domain-member source {} is not a domain member", qn(dts, f)),
                        ),
                        a.rel,
                    ));
                }
                if !cs.is_primary(t) {
                    out.push(at_rel(
                        dts,
                        Diagnostic::error(
                            "xbrldte:DomainMemberTargetError",
                            format!("domain-member target {} is not a domain member", qn(dts, t)),
                        ),
                        a.rel,
                    ));
                }
            }
        }
    }
}
