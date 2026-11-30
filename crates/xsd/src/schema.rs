//! Reading schema documents into components; compilation; element validation.

use std::sync::Arc;

use crossfoot_xml::{Atom, Document, Node, QName};

use crate::{
    AttributeDecl, ContentKind, Derivation, ElementDecl, SchemaSet, TypeDef, TypeKind, XsdError, XS,
};

pub(crate) fn anon_name(tns: &str, doc: usize, node: Node<'_>) -> QName {
    QName::new(tns, &format!("#anon-{}-{}", doc, node.id.0))
}

fn qattr(n: Node<'_>, name: &str) -> Option<QName> {
    n.att(name).and_then(|v| n.resolve_qname(v, true))
}

fn bool_attr(n: Node<'_>, name: &str) -> bool {
    matches!(n.att(name).map(|s| s.trim()), Some("true") | Some("1"))
}

/// Determine (kind, base, derivation, content) of a complexType/simpleType node.
pub(crate) fn type_shape(
    n: Node<'_>,
) -> (
    TypeKind,
    Option<QName>,
    Derivation,
    ContentKind,
    Vec<Node<'_>>,
) {
    let mut anon_bases = Vec::new();
    if n.local() == "simpleType" {
        for c in n.elements() {
            match c.local() {
                "restriction" => {
                    let base = qattr(c, "base");
                    if base.is_none() {
                        if let Some(st) = c.first_element_named(XS, "simpleType") {
                            anon_bases.push(st);
                        }
                    }
                    return (
                        TypeKind::Simple,
                        base,
                        Derivation::Restriction,
                        ContentKind::Simple,
                        anon_bases,
                    );
                }
                "list" => {
                    if let Some(st) = c.first_element_named(XS, "simpleType") {
                        anon_bases.push(st);
                    }
                    return (
                        TypeKind::Simple,
                        Some(QName::new(XS, "anySimpleType")),
                        Derivation::List,
                        ContentKind::Simple,
                        anon_bases,
                    );
                }
                "union" => {
                    for st in c.elements_named(XS, "simpleType") {
                        anon_bases.push(st);
                    }
                    return (
                        TypeKind::Simple,
                        Some(QName::new(XS, "anySimpleType")),
                        Derivation::Union,
                        ContentKind::Simple,
                        anon_bases,
                    );
                }
                _ => {}
            }
        }
        return (
            TypeKind::Simple,
            Some(QName::new(XS, "anySimpleType")),
            Derivation::Restriction,
            ContentKind::Simple,
            anon_bases,
        );
    }
    // complexType
    let mixed = bool_attr(n, "mixed");
    for c in n.elements() {
        match c.local() {
            "simpleContent" | "complexContent" => {
                let cmixed = c
                    .att("mixed")
                    .map(|v| v == "true" || v == "1")
                    .unwrap_or(mixed);
                for d in c.elements() {
                    let der = match d.local() {
                        "restriction" => Derivation::Restriction,
                        "extension" => Derivation::Extension,
                        _ => continue,
                    };
                    let content = if c.local() == "simpleContent" {
                        ContentKind::Simple
                    } else if cmixed {
                        ContentKind::Mixed
                    } else if der == Derivation::Extension
                        || d.elements()
                            .any(|x| matches!(x.local(), "sequence" | "choice" | "all" | "group"))
                    {
                        ContentKind::ElementOnly
                    } else {
                        ContentKind::Empty
                    };
                    return (
                        TypeKind::Complex,
                        qattr(d, "base"),
                        der,
                        content,
                        anon_bases,
                    );
                }
            }
            _ => {}
        }
    }
    let has_particle = n
        .elements()
        .any(|x| matches!(x.local(), "sequence" | "choice" | "all" | "group"));
    let content = if mixed {
        ContentKind::Mixed
    } else if has_particle {
        ContentKind::ElementOnly
    } else {
        ContentKind::Empty
    };
    (
        TypeKind::Complex,
        Some(QName::new(XS, "anyType")),
        Derivation::Restriction,
        content,
        anon_bases,
    )
}

fn register_type(
    set: &mut SchemaSet,
    tns: &str,
    di: usize,
    n: Node<'_>,
    name: QName,
    anonymous: bool,
    errs: &mut Vec<XsdError>,
) {
    let (kind, base, derivation, content, anon_bases) = type_shape(n);
    let mut base = base;
    // anonymous base simple types (restriction without @base, list/union item types)
    for (i, ab) in anon_bases.iter().enumerate() {
        let an = anon_name(tns, di, *ab);
        if i == 0 && base.is_none() {
            base = Some(an.clone());
        }
        register_type(set, tns, di, *ab, an, true, errs);
    }
    if !anonymous && set.types.contains_key(&name) {
        let existing = &set.types[&name];
        if existing.doc != di || existing.node != n.id {
            errs.push(
                XsdError::new(
                    "xmlSchema:duplicateType",
                    format!("type {} defined more than once", name),
                )
                .at(n),
            );
        }
        return;
    }
    let is_abstract = bool_attr(n, "abstract");
    set.types.insert(
        name.clone(),
        TypeDef {
            name,
            kind,
            base,
            derivation,
            content,
            is_abstract,
            anonymous,
            doc: di,
            node: n.id,
        },
    );
    // nested anonymous types inside complex content (local elements)
}

fn register_element(
    set: &mut SchemaSet,
    tns: &str,
    di: usize,
    n: Node<'_>,
    errs: &mut Vec<XsdError>,
) {
    let Some(local) = n.att("name") else {
        errs.push(XsdError::new("xmlSchema:syntax", "global element without a name").at(n));
        return;
    };
    let name = QName::new(tns, local.trim());
    let mut type_name = qattr(n, "type");
    if type_name.is_none() {
        if let Some(t) = n
            .elements()
            .find(|c| c.ns() == XS && matches!(c.local(), "complexType" | "simpleType"))
        {
            let an = anon_name(tns, di, t);
            register_type(set, tns, di, t, an.clone(), true, errs);
            type_name = Some(an);
        }
    }
    let substitution_group = qattr(n, "substitutionGroup");
    if type_name.is_none() {
        // inherits the head's type, resolved at compile time; leave None here
    }
    let attrs: Vec<(QName, Atom)> = n
        .attributes()
        .iter()
        .map(|a| (a.name.clone(), a.value.clone()))
        .collect();
    if let Some(prev) = set.elements.get(&name) {
        if prev.doc != di || prev.node != n.id {
            errs.push(
                XsdError::new(
                    "xmlSchema:duplicateElement",
                    format!("element {} declared more than once", name),
                )
                .at(n),
            );
        }
        return;
    }
    set.elements.insert(
        name.clone(),
        ElementDecl {
            name,
            type_name,
            substitution_group,
            is_abstract: bool_attr(n, "abstract"),
            nillable: bool_attr(n, "nillable"),
            id: n.attr_atom("", "id").cloned(),
            default: n.attr_atom("", "default").cloned(),
            fixed: n.attr_atom("", "fixed").cloned(),
            attrs,
            doc: di,
            node: n.id,
        },
    );
}

pub(crate) fn add_schema(set: &mut SchemaSet, doc: Arc<Document>) -> Vec<XsdError> {
    let mut errs = Vec::new();
    if set.docs.iter().any(|d| d.uri == doc.uri) {
        return errs;
    }
    let di = set.docs.len();
    set.docs.push(doc.clone());
    let Some(root) = doc.document_element() else {
        return errs;
    };
    if !root.is(XS, "schema") {
        errs.push(XsdError::new("xmlSchema:syntax", "document element is not xs:schema").at(root));
        return errs;
    }
    let tns = root.att("targetNamespace").unwrap_or("").to_string();
    set.namespaces
        .entry(Atom::from(tns.as_str()))
        .or_default()
        .push(di);
    register_components(set, di, root, &tns, &mut errs);
    errs
}

/// Register the top-level (and anonymous) components of schema document `di` under `tns`.
fn register_components(
    set: &mut SchemaSet,
    di: usize,
    root: Node<'_>,
    tns: &str,
    errs: &mut Vec<XsdError>,
) {
    let tns = tns.to_string();
    let errs = &mut *errs;
    // xs:redefine children behave as top-level components
    let mut tops: Vec<Node<'_>> = Vec::new();
    for c in root.elements() {
        if c.is(XS, "redefine") {
            tops.extend(c.elements());
        } else {
            tops.push(c);
        }
    }
    for c in tops {
        if c.ns() != XS {
            continue;
        }
        match c.local() {
            "element" => register_element(set, &tns, di, c, errs),
            "complexType" | "simpleType" => {
                if let Some(nm) = c.att("name") {
                    register_type(set, &tns, di, c, QName::new(&tns, nm.trim()), false, errs);
                } else {
                    errs.push(
                        XsdError::new("xmlSchema:syntax", "global type without a name").at(c),
                    );
                }
            }
            "attribute" => {
                if let Some(nm) = c.att("name") {
                    let name = QName::new(&tns, nm.trim());
                    let mut type_name = qattr(c, "type");
                    if type_name.is_none() {
                        if let Some(t) = c.first_element_named(XS, "simpleType") {
                            let an = anon_name(&tns, di, t);
                            register_type(set, &tns, di, t, an.clone(), true, errs);
                            type_name = Some(an);
                        }
                    }
                    set.attributes.entry(name.clone()).or_insert(AttributeDecl {
                        name,
                        type_name,
                        default: c.attr_atom("", "default").cloned(),
                        fixed: c.attr_atom("", "fixed").cloned(),
                        doc: di,
                        node: c.id,
                    });
                }
            }
            "group" => {
                if let Some(nm) = c.att("name") {
                    set.groups
                        .entry(QName::new(&tns, nm.trim()))
                        .or_insert((di, c.id));
                }
            }
            "attributeGroup" => {
                if let Some(nm) = c.att("name") {
                    set.attribute_groups
                        .entry(QName::new(&tns, nm.trim()))
                        .or_insert((di, c.id));
                }
            }
            _ => {}
        }
    }
    // every other anonymous type (local elements, local attributes, nested restrictions)
    let anon: Vec<Node<'_>> = root
        .descendant_elements()
        .filter(|n| {
            n.ns() == XS
                && matches!(n.local(), "complexType" | "simpleType")
                && n.att("name").is_none()
        })
        .collect();
    for n in anon {
        let an = anon_name(&tns, di, n);
        if !set.types.contains_key(&an) {
            register_type(set, &tns, di, n, an, true, errs);
        }
    }
}

/// Check that every QName reference in the schema documents resolves.
fn check_references(set: &SchemaSet, errs: &mut Vec<XsdError>) {
    let type_ok = |q: &QName| set.types.contains_key(q) || crate::is_builtin(q);
    for doc in &set.docs {
        let Some(root) = doc.document_element() else {
            continue;
        };
        if !root.is(XS, "schema") {
            continue;
        }
        for n in root.descendant_elements() {
            if n.ns() != XS {
                continue;
            }
            let mut check = |attr: &str, kind: &str, ok: &dyn Fn(&QName) -> bool| {
                let Some(v) = n.att(attr) else { return };
                for tok in if attr == "memberTypes" {
                    v.split_whitespace().collect::<Vec<_>>()
                } else {
                    vec![v.trim()]
                } {
                    let code = if kind == "type" {
                        "xmlSchema:typeNotFound"
                    } else {
                        "xmlSchema:refNotFound"
                    };
                    match n.resolve_qname(tok, true) {
                        Some(q) if ok(&q) => {}
                        Some(q) if &*q.ns == crossfoot_xml::XML_NS && kind == "attribute" => {}
                        Some(q) => errs.push(
                            XsdError::new(
                                code,
                                format!("{} {} of xs:{} not found", kind, q, n.local()),
                            )
                            .at(n),
                        ),
                        None => errs.push(
                            XsdError::new(
                                code,
                                format!(
                                    "{} reference '{}' of xs:{} has an undeclared prefix",
                                    kind,
                                    tok,
                                    n.local()
                                ),
                            )
                            .at(n),
                        ),
                    }
                }
            };
            match n.local() {
                "element" => {
                    check("type", "type", &type_ok);
                    check("ref", "element", &|q| set.elements.contains_key(q));
                    check("substitutionGroup", "element", &|q| {
                        set.elements.contains_key(q)
                    });
                }
                "attribute" => {
                    check("type", "type", &type_ok);
                    check("ref", "attribute", &|q| set.attributes.contains_key(q));
                }
                "restriction" | "extension" => check("base", "type", &type_ok),
                "list" => check("itemType", "type", &type_ok),
                "union" => check("memberTypes", "type", &type_ok),
                "group" => check("ref", "group", &|q| set.groups.contains_key(q)),
                "attributeGroup" => check("ref", "attributeGroup", &|q| {
                    set.attribute_groups.contains_key(q)
                }),
                _ => {}
            }
        }
    }
}

/// Chameleon includes: a no-namespace schema included by a schema with a target namespace
/// also contributes its components to that namespace.
fn register_chameleons(set: &mut SchemaSet) {
    let mut pairs: Vec<(usize, String)> = Vec::new();
    for doc in &set.docs {
        let Some(root) = doc.document_element() else {
            continue;
        };
        let tns = root.att("targetNamespace").unwrap_or("");
        if tns.is_empty() || !root.is(XS, "schema") {
            continue;
        }
        for inc in root.elements_named(XS, "include") {
            let Some(loc) = inc.att("schemaLocation") else {
                continue;
            };
            let uri = crossfoot_xml::resolve_uri(&inc.base_uri(), loc.trim());
            if let Some(ci) = set.docs.iter().position(|d| *d.uri == *uri) {
                let no_ns = set.docs[ci].document_element().is_some_and(|r| {
                    r.is(XS, "schema") && r.att("targetNamespace").is_none_or(str::is_empty)
                });
                if no_ns && !pairs.iter().any(|(c, t)| *c == ci && t == tns) {
                    pairs.push((ci, tns.to_string()));
                }
            }
        }
    }
    for (ci, tns) in pairs {
        let doc = set.docs[ci].clone();
        let Some(root) = doc.document_element() else {
            continue;
        };
        let mut ignored = Vec::new();
        register_components(set, ci, root, &tns, &mut ignored);
    }
}

pub(crate) fn compile(set: &mut SchemaSet) -> Vec<XsdError> {
    let mut errs = Vec::new();
    register_chameleons(set);
    // elements with no type inherit their substitution head's type
    let names: Vec<QName> = set.elements.keys().cloned().collect();
    for name in names {
        if set.elements[&name].type_name.is_some() {
            continue;
        }
        let mut cur = set.elements[&name].substitution_group.clone();
        let mut guard = 0;
        let mut found = None;
        while let Some(h) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            match set.elements.get(&h) {
                Some(e) => {
                    if e.type_name.is_some() {
                        found = e.type_name.clone();
                        break;
                    }
                    cur = e.substitution_group.clone();
                }
                None => break,
            }
        }
        if found.is_some() {
            set.elements.get_mut(&name).unwrap().type_name = found;
        }
    }
    // unresolved type/element/attribute/group references
    check_references(set, &mut errs);
    errs
}

pub(crate) fn validate_element(
    set: &SchemaSet,
    node: Node<'_>,
    decl: Option<&QName>,
) -> Vec<XsdError> {
    crate::content::validate_element(set, node, decl)
}
