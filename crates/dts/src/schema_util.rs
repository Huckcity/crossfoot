//! Small schema lookups the instance rules need: attribute declarations reachable from a
//! complex type (for typed s-equality and fixed/default `decimals`/`precision`).

use crossfoot_core::xml::Node;
use crossfoot_core::xsd::{Value, XS};
use crossfoot_core::{Atom, Dts, QName};

/// `xml:lang` lexical space (RFC 3066 pattern used by the XML namespace schema), or "".
pub fn is_language(v: &str) -> bool {
    if v.is_empty() {
        return true;
    }
    let mut parts = v.split('-');
    let first = parts.next().unwrap_or("");
    if first.is_empty() || first.len() > 8 || !first.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|p| !p.is_empty() && p.len() <= 8 && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

const XSI_NS: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// Lax validation of an element's qualified attributes that have global declarations
/// (plus `xml:lang` / `xml:space`). Returns (code, message) per problem.
pub fn lax_attribute_errors(dts: &Dts, n: Node<'_>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for a in n.attributes() {
        let ans = &*a.name.ns;
        if ans.is_empty() || ans == XSI_NS || ans == XLINK_NS {
            continue;
        }
        if ans == XML_NS {
            match &*a.name.local {
                "lang" if !is_language(a.value.trim()) => out.push((
                    "xmlSchema:valueError".to_string(),
                    format!("xml:lang {:?} is not a valid language", &*a.value),
                )),
                "space" if !matches!(&*a.value, "default" | "preserve") => out.push((
                    "xmlSchema:valueError".to_string(),
                    format!("xml:space {:?} must be default or preserve", &*a.value),
                )),
                _ => {}
            }
            continue;
        }
        let q = QName::new(ans, &a.name.local);
        let Some(t) = dts.schemas.attribute(&q).and_then(|d| d.type_name.clone()) else {
            continue;
        };
        if let Err(e) = dts.schemas.validate_simple(&t, &a.value, Some(n)) {
            out.push((
                e.code,
                format!(
                    "attribute {} value {:?} is not valid for {}: {}",
                    a.name.lexical(),
                    &*a.value,
                    t.lexical(),
                    e.message
                ),
            ));
        }
    }
    out
}

/// Lax validation of an element with a global declaration of simple content.
pub fn lax_element_error(dts: &Dts, n: Node<'_>) -> Option<(String, String)> {
    let decl = dts.schemas.element(n.name())?;
    let t = decl.type_name.as_ref()?;
    if n.elements().next().is_some() {
        return None;
    }
    if let Some(td) = dts.schemas.type_def(t) {
        if td.kind == crossfoot_core::xsd::TypeKind::Complex
            && td.content != crossfoot_core::xsd::ContentKind::Simple
        {
            return None;
        }
    }
    let mut text = n.string_value();
    if text.is_empty() {
        if let Some(dv) = decl.default.as_ref().or(decl.fixed.as_ref()) {
            text = dv.to_string();
        }
    }
    match dts.schemas.validate_simple(t, &text, Some(n)) {
        Ok(_) => None,
        Err(e) => Some((
            e.code,
            format!(
                "element {} value {:?} is not valid for {}: {}",
                n.name().lexical(),
                text.trim(),
                t.lexical(),
                e.message
            ),
        )),
    }
}

/// What a type declares about one attribute.
#[derive(Clone, Debug, Default)]
pub struct AttrInfo {
    pub type_name: Option<QName>,
    pub default: Option<Atom>,
    pub fixed: Option<Atom>,
}

fn attr_info_from_decl(n: Node<'_>) -> AttrInfo {
    AttrInfo {
        type_name: n.att("type").and_then(|t| n.resolve_qname(t, true)),
        default: n.attr_atom("", "default").cloned(),
        fixed: n.attr_atom("", "fixed").cloned(),
    }
}

/// Search one type definition node (not its bases) for an attribute declaration.
fn search_type_node(dts: &Dts, tn: Node<'_>, attr: &QName, depth: usize) -> Option<AttrInfo> {
    if depth > 16 {
        return None;
    }
    let mut stack: Vec<Node<'_>> = tn.elements().collect();
    while let Some(n) = stack.pop() {
        if n.ns() != XS {
            continue;
        }
        match n.local() {
            "attribute" => {
                if let Some(name) = n.att("name") {
                    // local attribute: unqualified unless form="qualified"
                    let qualified = n.att("form").map(str::trim) == Some("qualified")
                        || (n.att("form").is_none()
                            && n.ancestors()
                                .find(|a| a.is(XS, "schema"))
                                .and_then(|s| s.att("attributeFormDefault"))
                                .map(str::trim)
                                == Some("qualified"));
                    let tns = if qualified {
                        n.ancestors()
                            .find(|a| a.is(XS, "schema"))
                            .and_then(|s| s.att("targetNamespace"))
                            .unwrap_or("")
                    } else {
                        ""
                    };
                    if name.trim() == &*attr.local && tns == &*attr.ns {
                        let mut info = attr_info_from_decl(n);
                        if info.type_name.is_none() {
                            // anonymous simple type: no named type to validate against
                            info.type_name = None;
                        }
                        return Some(info);
                    }
                } else if let Some(r) = n.att("ref").and_then(|r| n.resolve_qname(r, true)) {
                    if &r == attr {
                        let mut info = attr_info_from_decl(n);
                        if let Some(g) = dts.schemas.attribute(&r) {
                            info.type_name = g.type_name.clone();
                            if info.default.is_none() {
                                info.default = g.default.clone();
                            }
                            if info.fixed.is_none() {
                                info.fixed = g.fixed.clone();
                            }
                        }
                        return Some(info);
                    }
                }
            }
            "attributeGroup" => {
                if let Some(q) = n.att("ref").and_then(|r| n.resolve_qname(r, true)) {
                    if let Some(&(d, gn)) = dts.schemas.attribute_groups.get(&q) {
                        if let Some(i) =
                            search_type_node(dts, dts.schemas.doc(d).node(gn), attr, depth + 1)
                        {
                            return Some(i);
                        }
                    }
                }
            }
            "simpleContent" | "complexContent" | "restriction" | "extension" => {
                stack.extend(n.elements())
            }
            _ => {}
        }
    }
    None
}

/// Attribute declaration for `attr` on elements of type `ty` (searching the derivation chain).
pub fn attribute_info(dts: &Dts, ty: &QName, attr: &QName) -> Option<AttrInfo> {
    let mut cur = Some(ty.clone());
    let mut guard = 0;
    while let Some(t) = cur {
        guard += 1;
        if guard > 32 {
            break;
        }
        if let Some(td) = dts.schemas.type_def(&t) {
            if td.doc != usize::MAX {
                let tn = dts.schemas.doc(td.doc).node(td.node);
                if let Some(i) = search_type_node(dts, tn, attr, 0) {
                    return Some(i);
                }
            }
        }
        cur = dts.schemas.base_of(&t);
    }
    if !attr.ns.is_empty() {
        if let Some(g) = dts.schemas.attribute(attr) {
            return Some(AttrInfo {
                type_name: g.type_name.clone(),
                default: g.default.clone(),
                fixed: g.fixed.clone(),
            });
        }
    }
    None
}

/// A comparable key for a typed value; `None` when the value is NaN (never equal).
pub fn value_key(v: &Value) -> Option<String> {
    Some(match v {
        Value::String(s) => format!("s:{}", s),
        Value::Boolean(b) => format!("b:{}", b),
        Value::Decimal(d) => format!("n:{}", d.canonical()),
        Value::Float(f) | Value::Double(f) => {
            if f.is_nan() {
                return None;
            }
            if *f == 0.0 {
                "f:0".to_string()
            } else if f.is_infinite() {
                format!("f:{}INF", if *f < 0.0 { "-" } else { "" })
            } else {
                match crossfoot_core::Decimal::from_f64(*f) {
                    Some(d) => format!("n:{}", d.canonical()),
                    None => format!("f:{:e}", f),
                }
            }
        }
        Value::DateTime(s) => format!("t:{}", s),
        Value::Duration(s) => format!("u:{}", s),
        Value::QName(q) => format!("q:{}", q.clark()),
        Value::AnyUri(s) => format!("a:{}", s),
        Value::Binary(b) => format!("x:{:?}", b),
        Value::List(l) => {
            let mut parts = Vec::new();
            for x in l {
                parts.push(value_key(x)?);
            }
            format!("l:[{}]", parts.join(","))
        }
    })
}

fn collect_type_node(dts: &Dts, tn: Node<'_>, out: &mut Vec<(QName, AttrInfo)>, depth: usize) {
    if depth > 16 {
        return;
    }
    let schema_tns = |n: Node<'_>| {
        n.ancestors()
            .find(|a| a.is(XS, "schema"))
            .and_then(|s| s.att("targetNamespace"))
            .unwrap_or("")
            .to_string()
    };
    let mut stack: Vec<Node<'_>> = tn.elements().collect();
    while let Some(n) = stack.pop() {
        if n.ns() != XS {
            continue;
        }
        match n.local() {
            "attribute" => {
                if n.att("use").map(str::trim) == Some("prohibited") {
                    continue;
                }
                let (q, mut info) = if let Some(name) = n.att("name") {
                    let qualified = n.att("form").map(str::trim) == Some("qualified")
                        || (n.att("form").is_none()
                            && n.ancestors()
                                .find(|a| a.is(XS, "schema"))
                                .and_then(|s| s.att("attributeFormDefault"))
                                .map(str::trim)
                                == Some("qualified"));
                    let ns_ = if qualified {
                        schema_tns(n)
                    } else {
                        String::new()
                    };
                    (QName::new(&ns_, name.trim()), attr_info_from_decl(n))
                } else if let Some(r) = n.att("ref").and_then(|r| n.resolve_qname(r, true)) {
                    let mut info = attr_info_from_decl(n);
                    if let Some(g) = dts.schemas.attribute(&r) {
                        info.type_name = g.type_name.clone();
                        info.default = info.default.or_else(|| g.default.clone());
                        info.fixed = info.fixed.or_else(|| g.fixed.clone());
                    }
                    (QName::new(&r.ns, &r.local), info)
                } else {
                    continue;
                };
                if !out.iter().any(|(k, _)| *k == q) {
                    if info.type_name.is_none() {
                        info.type_name = None;
                    }
                    out.push((q, info));
                }
            }
            "attributeGroup" => {
                if let Some(q) = n.att("ref").and_then(|r| n.resolve_qname(r, true)) {
                    if let Some(&(d, gn)) = dts.schemas.attribute_groups.get(&q) {
                        collect_type_node(dts, dts.schemas.doc(d).node(gn), out, depth + 1);
                    }
                }
            }
            "simpleContent" | "complexContent" | "restriction" | "extension" => {
                stack.extend(n.elements())
            }
            _ => {}
        }
    }
}

/// Every attribute declaration reachable from a type (nearest derivation step wins).
pub fn type_attributes(dts: &Dts, ty: &QName) -> Vec<(QName, AttrInfo)> {
    let mut out = Vec::new();
    let mut cur = Some(ty.clone());
    let mut guard = 0;
    while let Some(t) = cur {
        guard += 1;
        if guard > 32 {
            break;
        }
        if let Some(td) = dts.schemas.type_def(&t) {
            if td.doc != usize::MAX {
                collect_type_node(dts, dts.schemas.doc(td.doc).node(td.node), &mut out, 0);
            }
        }
        cur = dts.schemas.base_of(&t);
    }
    out
}
