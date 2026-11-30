//! XBRL 2.1 taxonomy validation (§5): schema, linkbase, role/arcrole and relationship
//! constraints. Owned by the XBRL 2.1 workstream.

use std::collections::{HashMap, HashSet};

use crossfoot_core::xml::{is_ncname, resolve_uri, Node};
use crossfoot_core::xsd::XS;
use crossfoot_core::{
    arcrole, ns, Balance, BaseSetKey, Concept, ConceptKind, Diagnostic, Discovery, DocKind, Dts,
    Endpoint, QName, RelId,
};

use crate::links::{is_absolute_uri, Container, LinkChecker, STANDARD_EXT_LINKS};

/// XBRL item types every item type must derive from (§5.1.1.3).
const BASE_XBRLI_TYPES: &[&str] = &[
    "decimalItemType",
    "floatItemType",
    "doubleItemType",
    "integerItemType",
    "nonPositiveIntegerItemType",
    "negativeIntegerItemType",
    "longItemType",
    "intItemType",
    "shortItemType",
    "byteItemType",
    "nonNegativeIntegerItemType",
    "unsignedLongItemType",
    "unsignedIntItemType",
    "unsignedShortItemType",
    "unsignedByteItemType",
    "positiveIntegerItemType",
    "monetaryItemType",
    "sharesItemType",
    "pureItemType",
    "fractionItemType",
    "stringItemType",
    "booleanItemType",
    "hexBinaryItemType",
    "base64BinaryItemType",
    "anyURIItemType",
    "QNameItemType",
    "durationItemType",
    "dateTimeItemType",
    "timeItemType",
    "dateItemType",
    "gYearMonthItemType",
    "gYearItemType",
    "gMonthDayItemType",
    "gDayItemType",
    "gMonthItemType",
    "normalizedStringItemType",
    "tokenItemType",
    "languageItemType",
    "NameItemType",
    "NCNameItemType",
];

/// Namespaces whose concepts and schemas are defined by XBRL International specifications.
pub(crate) fn is_standard_namespace(n: &str) -> bool {
    matches!(
        n,
        ns::XBRLI
            | ns::LINK
            | ns::XL
            | ns::XLINK
            | ns::XBRLDT
            | ns::XBRLDI
            | ns::GENERIC
            | ns::GEN_LABEL
            | ns::GEN_REFERENCE
            | XS
            | "http://www.w3.org/XML/1998/namespace"
    )
}

/// Documents published by XBRL International (standard schemas, DTR, LRR): not re-validated.
pub(crate) fn is_standard_uri(u: &str) -> bool {
    let u = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
        .unwrap_or("");
    u.starts_with("www.xbrl.org/") || u.starts_with("xbrl.org/") || u.starts_with("www.w3.org/")
}

fn err(code: &str, msg: impl Into<String>, n: Node<'_>) -> Diagnostic {
    Diagnostic::error(code, msg).at(n)
}

/// Validate the DTS itself (taxonomy schemas and linkbases) under XBRL 2.1.
pub fn validate_dts(dts: &Dts) -> Vec<Diagnostic> {
    let mut lc = LinkChecker::new(dts);
    for d in &dts.documents {
        let Some(root) = d.doc.document_element() else {
            continue;
        };
        match d.kind {
            DocKind::Schema => {
                if is_standard_uri(&d.uri)
                    || d.target_namespace
                        .as_deref()
                        .map(is_standard_namespace)
                        .unwrap_or(false)
                {
                    continue;
                }
                check_schema_doc(&mut lc, root);
                check_unique_ids(dts, &mut lc.diags, root);
            }
            DocKind::Linkbase => {
                if is_standard_uri(&d.uri) {
                    continue;
                }
                lc.check_container(root, Container::Linkbase);
                check_unique_ids(dts, &mut lc.diags, root);
            }
            DocKind::Other
                if d.referenced_by.iter().any(|(_, how)| {
                    matches!(
                        how,
                        Discovery::EntryPoint | Discovery::SchemaRef | Discovery::LinkbaseRef
                    )
                }) =>
            {
                let nested = root.descendant_elements().find(|n| {
                    n.is(ns::XBRLI, "xbrl") || n.is(XS, "schema") || n.is(ns::LINK, "linkbase")
                });
                let code = match nested {
                    Some(n) if n.is(ns::XBRLI, "xbrl") => "xbrl.4:xbrlRootElement",
                    Some(n) if n.is(XS, "schema") => "xbrl.5.1:schemaRootElement",
                    Some(_) => "xbrl.5.2:linkbaseRootElement",
                    None => "xbrl.4:notXbrlDocument",
                };
                lc.diags.push(err(
                    code,
                    format!(
                        "{} is not an XBRL instance, schema or linkbase document",
                        d.uri
                    ),
                    root,
                ));
            }
            _ => {}
        }
    }
    let mut diags = lc.diags;
    check_concepts(dts, &mut diags);
    check_role_type_equality(dts, &mut diags);
    check_networks(dts, &mut diags);
    diags
}

/// Per-element document checks: `id` uniqueness (XML 1.0 §3.3.1, ID type) and lax schema
/// validation of attributes with global declarations and of appinfo content.
fn check_unique_ids(dts: &Dts, diags: &mut Vec<Diagnostic>, root: Node<'_>) {
    let mut seen: HashSet<&str> = HashSet::new();
    for n in std::iter::once(root).chain(root.descendant_elements()) {
        if let Some(id) = n.att("id") {
            if !seen.insert(id.trim()) {
                diags.push(err(
                    "xmlSchema:duplicateId",
                    format!("id {} is not unique in the document", id),
                    n,
                ));
            }
        }
        for (code, msg) in crate::schema_util::lax_attribute_errors(dts, n) {
            diags.push(err(&code, msg, n));
        }
        if n.parent_element()
            .map(|p| p.is(XS, "appinfo"))
            .unwrap_or(false)
            && n.ns() != ns::LINK
            && n.ns() != XS
        {
            if let Some((code, msg)) = crate::schema_util::lax_element_error(dts, n) {
                diags.push(err(&code, msg, n));
            }
        }
    }
}

/// Illegal regular-expression escapes in xs:pattern (XML Schema Part 2 Appendix F).
fn illegal_pattern_escape(p: &str) -> Option<String> {
    let b: Vec<char> = p.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '\\' {
            if i + 1 >= b.len() {
                return Some("\\".into());
            }
            let c = b[i + 1];
            if !"nrt\\|.^?*+{}()[]pPsSiIcCdDwW-".contains(c) {
                return Some(format!("\\{}", c));
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    None
}

fn check_schema_doc(lc: &mut LinkChecker<'_>, root: Node<'_>) {
    if root
        .att("targetNamespace")
        .map(|t| t.is_empty())
        .unwrap_or(false)
    {
        lc.diags.push(err(
            "xbrl.5.1:emptyTargetNamespace",
            "schema has an empty targetNamespace",
            root,
        ));
    }
    let mut local_roles: HashSet<String> = HashSet::new();
    let mut local_arcroles: HashSet<String> = HashSet::new();
    for n in root.descendant_elements() {
        if n.ns() == XS {
            match n.local() {
                "redefine" => lc.diags.push(err(
                    "xbrl.5.6.1:Redefine",
                    "xs:redefine is not allowed in XBRL taxonomy schemas",
                    n,
                )),
                "pattern" => {
                    if let Some(v) = n.att("value") {
                        if let Some(e) = illegal_pattern_escape(v) {
                            lc.diags.push(err(
                                "xmlSchema:patternEscapeDisallowed",
                                format!("pattern contains disallowed escape {}", e),
                                n,
                            ));
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if n.ns() != ns::LINK {
            continue;
        }
        match n.local() {
            "roleType" | "arcroleType" => {
                let is_role = n.local() == "roleType";
                let (sect, uri_attr) = if is_role {
                    ("xbrl.5.1.3", "roleURI")
                } else {
                    ("xbrl.5.1.4", "arcroleURI")
                };
                let in_appinfo = n
                    .parent_element()
                    .map(|p| p.is(XS, "appinfo"))
                    .unwrap_or(false);
                if !in_appinfo {
                    lc.diags.push(err(
                        &format!("{}:{}Appinfo", sect, n.local()),
                        format!("{} is not a child of xs:appinfo", n.local()),
                        n,
                    ));
                    continue;
                }
                if let Some(id) = n.att("id") {
                    if !is_ncname(id.trim()) {
                        lc.diags.push(err(
                            "xmlSchema:valueError",
                            format!("{} id {} is not an NCName", n.local(), id),
                            n,
                        ));
                    }
                }
                let uri = n.att(uri_attr).map(str::trim);
                match uri {
                    None | Some("") => {
                        lc.diags.push(err(
                            &format!("{}:{}Missing", sect, uri_attr),
                            format!("{} has a missing or empty {}", n.local(), uri_attr),
                            n,
                        ));
                    }
                    Some(u) => {
                        if !is_role && (!is_absolute_uri(u) || u.contains(char::is_whitespace)) {
                            lc.diags.push(err(
                                &format!("{}:{}Missing", sect, uri_attr),
                                format!("{} {} {} is not an absolute URI", n.local(), uri_attr, u),
                                n,
                            ));
                        }
                        let set = if is_role {
                            &mut local_roles
                        } else {
                            &mut local_arcroles
                        };
                        if !set.insert(u.to_string()) {
                            lc.diags.push(err(
                                &format!("{}:{}Duplicate", sect, n.local()),
                                format!("duplicate {} {}", n.local(), u),
                                n,
                            ));
                        }
                    }
                }
                if !is_role {
                    match n.att("cyclesAllowed").map(str::trim) {
                        Some("any") | Some("undirected") | Some("none") => {}
                        v => lc.diags.push(err(
                            "xbrl.5.1.4:arcroleTypeCyclesAllowed",
                            format!(
                                "arcroleType has invalid cyclesAllowed {:?}",
                                v.unwrap_or("")
                            ),
                            n,
                        )),
                    }
                }
                let mut used: Vec<QName> = Vec::new();
                for u in n.elements_named(ns::LINK, "usedOn") {
                    match u.resolve_qname(&u.string_value(), true) {
                        Some(q) => {
                            if used.contains(&q) {
                                lc.diags.push(err(
                                    &format!("{}:{}s-inequality", sect, n.local()),
                                    format!("{} usedOn {} is duplicated", n.local(), q.lexical()),
                                    u,
                                ));
                            } else {
                                used.push(q);
                            }
                        }
                        None => lc.diags.push(err(
                            "xmlSchema:valueError",
                            format!("usedOn {} is not a valid QName", u.string_value().trim()),
                            u,
                        )),
                    }
                }
            }
            "linkbaseRef" => lc.check_linkbase_ref(n),
            "linkbase" => {
                let ok = n
                    .parent_element()
                    .map(|p| p.is(XS, "appinfo"))
                    .unwrap_or(false);
                if !ok {
                    lc.diags.push(err(
                        "xbrl.5.2:linkbaseRootElement",
                        "linkbase must be a document element or a child of xs:appinfo",
                        n,
                    ));
                }
                lc.check_container(n, Container::Linkbase);
            }
            _ => {}
        }
    }
}

/// Walk an item type's base chain to an XBRL item type.
fn derives_from_xbrli_item_type(dts: &Dts, ty: &QName) -> bool {
    let mut cur = Some(ty.clone());
    let mut guard = 0;
    while let Some(t) = cur {
        if &*t.ns == ns::XBRLI && BASE_XBRLI_TYPES.contains(&&*t.local) {
            return true;
        }
        guard += 1;
        if guard > 64 {
            return false;
        }
        cur = dts.schemas.base_of(&t);
    }
    false
}

fn concept_attr<'c>(c: &'c Concept, ns_: &str, local: &str) -> Option<&'c str> {
    c.attrs
        .iter()
        .find(|(q, _)| q.is(ns_, local))
        .map(|(_, v)| v.trim())
}

fn check_concepts(dts: &Dts, diags: &mut Vec<Diagnostic>) {
    let monetary = QName::new(ns::XBRLI, "monetaryItemType");
    for c in dts.concepts.values() {
        if is_standard_namespace(&c.qname.ns) || is_standard_uri(&dts.doc(c.doc).uri) {
            continue;
        }
        let node = dts.concept_node(c);
        match c.kind {
            ConceptKind::Item | ConceptKind::Hypercube | ConceptKind::Dimension => {
                match concept_attr(c, ns::XBRLI, "periodType") {
                    Some("instant") | Some("duration") => {}
                    _ => diags.push(err(
                        "xbrl.5.1.1.1:itemPeriodType",
                        format!(
                            "item {} must have a valid xbrli:periodType",
                            c.qname.lexical()
                        ),
                        node,
                    )),
                }
                if let Some(b) = concept_attr(c, ns::XBRLI, "balance") {
                    let is_monetary = c
                        .type_name
                        .as_ref()
                        .map(|t| dts.schemas.derives_from(t, &monetary))
                        .unwrap_or(false);
                    if !matches!(b, "debit" | "credit") {
                        diags.push(err(
                            "xbrl.5.1.1.2:itemBalance",
                            format!("item {} has an invalid balance {}", c.qname.lexical(), b),
                            node,
                        ));
                    } else if !is_monetary {
                        diags.push(err(
                            "xbrl.5.1.1.2:itemBalance",
                            format!(
                                "item {} is not monetary and may not have a balance",
                                c.qname.lexical()
                            ),
                            node,
                        ));
                    }
                }
                let ok = c
                    .type_name
                    .as_ref()
                    .map(|t| derives_from_xbrli_item_type(dts, t))
                    .unwrap_or(false);
                if !ok {
                    diags.push(err(
                        "xbrl.5.1.1.3:itemType",
                        format!(
                            "item {} type {} is not derived from an XBRL item type",
                            c.qname.lexical(),
                            c.type_name
                                .as_ref()
                                .map(|t| t.lexical())
                                .unwrap_or_else(|| "xs:anyType".into())
                        ),
                        node,
                    ));
                }
            }
            ConceptKind::Tuple => {
                if concept_attr(c, ns::XBRLI, "periodType").is_some() {
                    diags.push(err(
                        "xbrl.4.9:tuplePeriodType",
                        format!("tuple {} must not have xbrli:periodType", c.qname.lexical()),
                        node,
                    ));
                }
                if concept_attr(c, ns::XBRLI, "balance").is_some() {
                    diags.push(err(
                        "xbrl.4.9:tupleBalance",
                        format!("tuple {} must not have xbrli:balance", c.qname.lexical()),
                        node,
                    ));
                }
                check_tuple_type(dts, c, node, diags);
            }
            ConceptKind::Other => {}
        }
    }
}

/// The xs:complexType / xs:simpleType node of a concept's type (named or anonymous).
fn type_node<'d>(dts: &'d Dts, c: &Concept) -> Option<Node<'d>> {
    let t = c.type_name.as_ref()?;
    let td = dts.schemas.type_def(t)?;
    if td.doc == usize::MAX {
        return None;
    }
    Some(dts.schemas.doc(td.doc).node(td.node))
}

fn check_tuple_type(dts: &Dts, c: &Concept, node: Node<'_>, diags: &mut Vec<Diagnostic>) {
    let Some(tn) = type_node(dts, c) else { return };
    if !tn.is(XS, "complexType") {
        return;
    }
    let xbrl_ns = [ns::XBRLI, ns::LINK, ns::XLINK, ns::XL];
    if tn.att("mixed").map(str::trim) == Some("true") || tn.att("mixed").map(str::trim) == Some("1")
    {
        diags.push(err(
            "xbrl.4.9:tupleMixedContent",
            format!("tuple {} must not have mixed content", c.qname.lexical()),
            node,
        ));
    }
    // walk the type's own content (not nested element declarations' types)
    let mut stack: Vec<Node<'_>> = tn.elements().collect();
    while let Some(n) = stack.pop() {
        if n.ns() != XS {
            continue;
        }
        match n.local() {
            "simpleContent" => diags.push(err(
                "xbrl.4.9:tupleSimpleContent",
                format!("tuple {} must not have simple content", c.qname.lexical()),
                node,
            )),
            "complexContent" => {
                if matches!(n.att("mixed").map(str::trim), Some("true") | Some("1")) {
                    diags.push(err(
                        "xbrl.4.9:tupleMixedContent",
                        format!("tuple {} must not have mixed content", c.qname.lexical()),
                        node,
                    ));
                }
                stack.extend(n.elements());
            }
            "element" => {
                match n.att("ref").and_then(|r| n.resolve_qname(r, true)) {
                    Some(r) => {
                        // chameleon includes may leave the declaration in no namespace
                        let rc = dts.concept(&r).or_else(|| dts.concept(&QName::new("", &r.local)));
                        let ok = r.is(ns::XBRLI, "item")
                            || r.is(ns::XBRLI, "tuple")
                            || match rc {
                                Some(rc) => matches!(rc.kind, ConceptKind::Item | ConceptKind::Tuple | ConceptKind::Hypercube | ConceptKind::Dimension),
                                None => dts.schemas.element(&r).is_none(),
                            };
                        if !ok {
                            diags.push(err("xbrl.4.9:tupleElementItemOrTuple", format!("tuple {} content element {} is not an item or tuple", c.qname.lexical(), r.lexical()), n));
                        }
                    }
                    None => diags.push(err("xbrl.4.9:tupleElementUndefined", format!("tuple {} declares a local element; tuple content must reference global items or tuples", c.qname.lexical()), n)),
                }
            }
            "attribute" => {
                let q = n.att("ref").and_then(|r| n.resolve_qname(r, true));
                if let Some(q) = q {
                    if xbrl_ns.contains(&&*q.ns) {
                        diags.push(err(
                            "xbrl.4.9:tupleAttribute",
                            format!(
                                "tuple {} must not have attribute {}",
                                c.qname.lexical(),
                                q.lexical()
                            ),
                            n,
                        ));
                    }
                }
            }
            "sequence" | "choice" | "all" | "restriction" | "extension" => {
                stack.extend(n.elements())
            }
            "attributeGroup" => {
                if let Some(q) = n.att("ref").and_then(|r| n.resolve_qname(r, true)) {
                    if let Some(&(d, gn)) = dts.schemas.attribute_groups.get(&q) {
                        stack.extend(dts.schemas.doc(d).node(gn).elements());
                    }
                }
            }
            "group" => {
                if let Some(q) = n.att("ref").and_then(|r| n.resolve_qname(r, true)) {
                    if let Some(&(d, gn)) = dts.schemas.groups.get(&q) {
                        stack.extend(dts.schemas.doc(d).node(gn).elements());
                    }
                }
            }
            _ => {}
        }
    }
}

fn check_role_type_equality(dts: &Dts, diags: &mut Vec<Diagnostic>) {
    for (uri, list) in &dts.role_types {
        if list.len() < 2 {
            continue;
        }
        let key = |r: &crossfoot_core::RoleType| {
            let mut u: Vec<String> = r.used_on.iter().map(|q| q.clark()).collect();
            u.sort();
            (
                r.definition
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                u,
            )
        };
        let k0 = key(&list[0]);
        for r in &list[1..] {
            if key(r) != k0 {
                diags.push(err(
                    "xbrl.5.1.3:roleTypes-inequality",
                    format!(
                        "roleType {} is declared more than once with different definitions",
                        uri
                    ),
                    dts.node(r.doc, r.node),
                ));
                break;
            }
        }
    }
    for (uri, list) in &dts.arcrole_types {
        if list.len() < 2 {
            continue;
        }
        let key = |r: &crossfoot_core::ArcroleType| {
            let mut u: Vec<String> = r.used_on.iter().map(|q| q.clark()).collect();
            u.sort();
            (
                r.definition
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                u,
                r.cycles_allowed.to_string(),
            )
        };
        let k0 = key(&list[0]);
        for r in &list[1..] {
            if key(r) != k0 {
                diags.push(err(
                    "xbrl.5.1.4:arcroleTypes-inequality",
                    format!(
                        "arcroleType {} is declared more than once with different definitions",
                        uri
                    ),
                    dts.node(r.doc, r.node),
                ));
                break;
            }
        }
    }
}

/// cyclesAllowed and the error code for a base set's arcrole.
fn cycles_allowed<'d>(dts: &'d Dts, arcrole_uri: &str) -> (&'d str, &'static str) {
    match arcrole_uri {
        arcrole::PARENT_CHILD => ("undirected", "xbrl.5.2.4.2"),
        arcrole::GENERAL_SPECIAL | arcrole::ESSENCE_ALIAS => ("undirected", "xbrl.5.2.6.2.1"),
        arcrole::SUMMATION_ITEM
        | arcrole::SIMILAR_TUPLES
        | arcrole::REQUIRES_ELEMENT
        | arcrole::CONCEPT_LABEL
        | arcrole::CONCEPT_REFERENCE
        | arcrole::FACT_FOOTNOTE => ("any", ""),
        _ => match dts.arcrole_types.get(arcrole_uri).and_then(|v| v.first()) {
            Some(t) => (&*t.cycles_allowed, "xbrl.5.1.4.3:cycles"),
            None => ("any", ""),
        },
    }
}

/// Directed cycle in the network: returns a node on the cycle.
fn find_directed_cycle(adj: &[Vec<usize>]) -> Option<usize> {
    let n = adj.len();
    let mut color = vec![0u8; n];
    for s in 0..n {
        if color[s] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(s, 0)];
        color[s] = 1;
        while let Some(&mut (v, ref mut i)) = stack.last_mut() {
            if *i < adj[v].len() {
                let w = adj[v][*i];
                *i += 1;
                match color[w] {
                    0 => {
                        color[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => return Some(w),
                    _ => {}
                }
            } else {
                color[v] = 2;
                stack.pop();
            }
        }
    }
    None
}

fn uf_find(p: &mut [usize], mut x: usize) -> usize {
    while p[x] != x {
        p[x] = p[p[x]];
        x = p[x];
    }
    x
}

fn check_networks(dts: &Dts, diags: &mut Vec<Diagnostic>) {
    let gen_arc = QName::new(ns::GENERIC, "arc");
    // concept -> roles it has labels for (any language, any link role)
    let mut label_roles: HashMap<&QName, HashSet<&str>> = HashMap::new();
    for ar in [arcrole::CONCEPT_LABEL, arcrole::ELEMENT_LABEL] {
        for (_, r) in dts.relationships(ar, None) {
            if let (Endpoint::Concept(q), Endpoint::Resource(rid)) = (&r.from, &r.to) {
                let res = dts.resource(*rid);
                label_roles
                    .entry(q)
                    .or_default()
                    .insert(res.role.as_deref().unwrap_or(crossfoot_core::role::LABEL));
            }
        }
    }
    for (key, rels) in &dts.networks {
        let BaseSetKey {
            arcrole: ar,
            link_role,
            link_name,
            arc_name,
        } = key;
        let (allowed, code) = cycles_allowed(dts, ar);
        let std_link =
            &*link_name.ns == ns::LINK && STANDARD_EXT_LINKS.contains(&&*link_name.local);
        let std_arc = &*arc_name.ns == ns::LINK
            && matches!(
                &*arc_name.local,
                "definitionArc"
                    | "calculationArc"
                    | "presentationArc"
                    | "labelArc"
                    | "referenceArc"
                    | "footnoteArc"
            );
        if allowed != "any" && ((std_link && std_arc) || arc_name == &gen_arc) {
            let code = if arc_name == &gen_arc && code == "xbrl.5.1.4.3:cycles" {
                "xbrlgene:violatedCyclesConstraint"
            } else {
                code
            };
            let mut idx: HashMap<&Endpoint, usize> = HashMap::new();
            let mut edges: Vec<(usize, usize, RelId)> = Vec::new();
            for &rid in rels {
                let r = dts.rel(rid);
                let n = idx.len();
                let a = *idx.entry(&r.from).or_insert(n);
                let n = idx.len();
                let b = *idx.entry(&r.to).or_insert(n);
                edges.push((a, b, rid));
            }
            let mut found: Option<(RelId, &str)> = None;
            if allowed == "none" {
                let mut p: Vec<usize> = (0..idx.len()).collect();
                for &(a, b, rid) in &edges {
                    let (ra, rb) = (uf_find(&mut p, a), uf_find(&mut p, b));
                    if ra == rb {
                        found = Some((rid, "undirected"));
                        break;
                    }
                    p[ra] = rb;
                }
            } else {
                let mut adj = vec![Vec::new(); idx.len()];
                for &(a, b, _) in &edges {
                    adj[a].push(b);
                }
                if let Some(v) = find_directed_cycle(&adj) {
                    let rid = edges
                        .iter()
                        .find(|e| e.1 == v)
                        .map(|e| e.2)
                        .unwrap_or(rels[0]);
                    found = Some((rid, "directed"));
                }
            }
            if let Some((rid, kind)) = found {
                let code = if code.is_empty() {
                    "xbrl.5.1.4.3:cycles"
                } else {
                    code
                };
                diags.push(err(
                    code,
                    format!(
                        "relationships have a {} cycle in arcrole {} link role {}",
                        kind, ar, link_role
                    ),
                    dts.arc_node(rid),
                ));
            }
        }
        match &**ar {
            arcrole::SUMMATION_ITEM | "https://xbrl.org/2023/arcrole/summation-item" => {
                for &rid in rels {
                    let r = dts.rel(rid);
                    let (Endpoint::Concept(f), Endpoint::Concept(t)) = (&r.from, &r.to) else {
                        continue;
                    };
                    let (Some(fc), Some(tc)) = (dts.concept(f), dts.concept(t)) else {
                        continue;
                    };
                    let node = dts.arc_node(rid);
                    if let Some(w) = &r.weight {
                        if w.is_zero() {
                            diags.push(err(
                                "xbrl.5.2.5.2.1:zeroWeight",
                                format!(
                                    "calculation relationship from {} to {} has zero weight",
                                    f.lexical(),
                                    t.lexical()
                                ),
                                node,
                            ));
                        }
                        if let (Some(fb), Some(tb)) = (fc.balance, tc.balance) {
                            if !w.is_zero() {
                                let neg = w.is_negative();
                                if (fb == tb && neg) || (fb != tb && !neg) {
                                    let code = if neg {
                                        "xbrl.5.1.1.2:balanceCalcWeightIllegalNegative"
                                    } else {
                                        "xbrl.5.1.1.2:balanceCalcWeightIllegalPositive"
                                    };
                                    diags.push(err(
                                        code,
                                        format!("calculation relationship from {} ({}) to {} ({}) has illegal weight {}", f.lexical(), bal(fb), t.lexical(), bal(tb), w),
                                        node,
                                    ));
                                }
                            }
                        }
                    }
                    if !fc.is_numeric || !tc.is_numeric {
                        diags.push(err("xbrl.5.2.5.2:nonNumericCalc", format!("calculation relationship from {} to {} involves a non-numeric concept", f.lexical(), t.lexical()), node));
                    }
                }
            }
            arcrole::PARENT_CHILD => {
                for &rid in rels {
                    let r = dts.rel(rid);
                    let Some(pl) = &r.preferred_label else {
                        continue;
                    };
                    let (Endpoint::Concept(f), Endpoint::Concept(t)) = (&r.from, &r.to) else {
                        continue;
                    };
                    let _ = f;
                    let has = label_roles
                        .get(t)
                        .map(|s| s.contains(pl.trim()))
                        .unwrap_or(false);
                    if !has {
                        diags.push(err("xbrl.5.2.4.2.1:preferredLabelMissing", format!("presentation relationship to {} has preferredLabel {} but the concept has no such label", t.lexical(), pl), dts.arc_node(rid)));
                    }
                }
            }
            arcrole::ESSENCE_ALIAS => {
                for &rid in rels {
                    let r = dts.rel(rid);
                    let (Endpoint::Concept(f), Endpoint::Concept(t)) = (&r.from, &r.to) else {
                        continue;
                    };
                    let (Some(fc), Some(tc)) = (dts.concept(f), dts.concept(t)) else {
                        continue;
                    };
                    if fc.type_name != tc.type_name || fc.period_type != tc.period_type {
                        diags.push(err("xbrl.5.2.6.2.2:essenceAliasTypes", format!("essence-alias relationship from {} to {} has different types or period types", f.lexical(), t.lexical()), dts.arc_node(rid)));
                    }
                    if let (Some(a), Some(b)) = (fc.balance, tc.balance) {
                        if a != b {
                            diags.push(err("xbrl.5.2.6.2.2:essenceAliasBalance", format!("essence-alias relationship from {} to {} has different balances", f.lexical(), t.lexical()), dts.arc_node(rid)));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn bal(b: Balance) -> &'static str {
    match b {
        Balance::Debit => "debit",
        Balance::Credit => "credit",
    }
}

#[allow(dead_code)]
fn base_uri_of(n: Node<'_>, h: &str) -> String {
    resolve_uri(&n.base_uri(), h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_escapes() {
        assert_eq!(illegal_pattern_escape(r"\d+\.\d*"), None);
        assert_eq!(illegal_pattern_escape(r"a\@b").as_deref(), Some(r"\@"));
        assert_eq!(illegal_pattern_escape(r"\\@"), None);
    }

    #[test]
    fn directed_cycles() {
        assert!(find_directed_cycle(&[vec![1], vec![2], vec![0]]).is_some());
        assert!(find_directed_cycle(&[vec![1, 2], vec![2], vec![]]).is_none());
    }
}
