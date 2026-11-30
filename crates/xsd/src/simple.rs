//! Simple-type validation: built-in lexical/value spaces, whitespace handling, and the facets
//! of derived types (accumulated down the derivation chain), list and union varieties.
//!
//! Each simple type (or simple-content complex type) is compiled once into an [`St`] and
//! memoized in the `SchemaSet` cache.

use std::cmp::Ordering;
use std::sync::Arc;

use crossfoot_xml::{is_name, is_ncname, Node, NodeId, QName};
use regex::Regex;

use crate::datetime::{self, Dt, DtKind, Dur};
use crate::{Decimal, SchemaSet, Value, XsdError, XS};

pub(crate) fn verr(ty: &QName, lex: &str) -> XsdError {
    XsdError::new(
        "xmlSchema:valueError",
        format!("'{}' is not a valid value of {}", truncate(lex), ty),
    )
}

fn truncate(s: &str) -> String {
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(60).collect::<String>())
    } else {
        s.to_string()
    }
}

pub fn collapse(s: &str) -> String {
    s.split([' ', '\t', '\n', '\r'])
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn replace_ws(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\t' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Ws {
    Preserve,
    Replace,
    Collapse,
}

fn normalize(s: &str, ws: Ws) -> String {
    match ws {
        Ws::Preserve => s.to_string(),
        Ws::Replace => replace_ws(s),
        Ws::Collapse => collapse(s),
    }
}

/// Internal typed value (richer than the public [`Value`]).
#[derive(Clone, Debug)]
pub(crate) enum V {
    Str(String),
    Bool(bool),
    Dec(Decimal),
    Float(f64),
    Double(f64),
    Dt(Dt),
    Dur(Dur),
    QName(QName),
    Notation(QName),
    Uri(String),
    Hex(Vec<u8>),
    B64(Vec<u8>),
    List(Vec<V>),
}

impl V {
    pub(crate) fn to_public(&self) -> Value {
        match self {
            V::Str(s) => Value::String(s.clone()),
            V::Bool(b) => Value::Boolean(*b),
            V::Dec(d) => Value::Decimal(d.clone()),
            V::Float(f) => Value::Float(*f),
            V::Double(f) => Value::Double(*f),
            V::Dt(d) => Value::DateTime(d.canonical()),
            V::Dur(d) => Value::Duration(d.canonical()),
            V::QName(q) | V::Notation(q) => Value::QName(q.clone()),
            V::Uri(s) => Value::AnyUri(s.clone()),
            V::Hex(b) | V::B64(b) => Value::Binary(b.clone()),
            V::List(v) => Value::List(v.iter().map(V::to_public).collect()),
        }
    }
}

/// Namespace marker for QName enumeration values whose prefix the schema does not declare.
const UNRESOLVED: &str = "\u{0}unresolved";

/// Value-space identity (enumeration).
pub(crate) fn veq(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Str(x), V::Str(y)) => x == y,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::Dec(x), V::Dec(y)) => x == y,
        (V::Float(x), V::Float(y)) | (V::Double(x), V::Double(y)) => {
            x == y || (x.is_nan() && y.is_nan())
        }
        (V::Dt(x), V::Dt(y)) => datetime::compare(x, y) == Some(Ordering::Equal),
        (V::Dur(x), V::Dur(y)) => datetime::compare_duration(x, y) == Some(Ordering::Equal),
        (V::QName(x), V::QName(y)) | (V::Notation(x), V::Notation(y)) => {
            if &*x.ns == UNRESOLVED || &*y.ns == UNRESOLVED {
                x.prefix == y.prefix && x.local == y.local
            } else {
                x == y
            }
        }
        (V::Uri(x), V::Uri(y)) => x == y,
        (V::Hex(x), V::Hex(y)) | (V::B64(x), V::B64(y)) => x == y,
        (V::List(x), V::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| veq(p, q)),
        _ => false,
    }
}

/// Order relation for range facets. `None` = incomparable.
pub(crate) fn vcmp(a: &V, b: &V) -> Option<Ordering> {
    match (a, b) {
        (V::Dec(x), V::Dec(y)) => Some(x.cmp(y)),
        (V::Float(x), V::Float(y)) | (V::Double(x), V::Double(y)) => x.partial_cmp(y),
        (V::Dt(x), V::Dt(y)) => datetime::compare(x, y),
        (V::Dur(x), V::Dur(y)) => datetime::compare_duration(x, y),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Facet {
    Length(usize),
    MinLength(usize),
    MaxLength(usize),
    MinInclusive(V),
    MaxInclusive(V),
    MinExclusive(V),
    MaxExclusive(V),
    TotalDigits(u64),
    FractionDigits(u64),
}

#[derive(Clone, Debug)]
pub(crate) enum Variety {
    /// `xs:anySimpleType` (or a complex type without simple content): any string.
    Any,
    /// Atomic type whose nearest built-in ancestor is the given `xs:` local name.
    Atomic(&'static str),
    List(Arc<St>),
    Union(Vec<Arc<St>>),
}

/// A compiled simple type.
#[derive(Clone, Debug)]
pub(crate) struct St {
    pub variety: Variety,
    pub ws: Ws,
    pub facets: Vec<Facet>,
    /// AND across derivation steps, OR within one step.
    pub patterns: Vec<Vec<Regex>>,
    pub enums: Vec<Vec<V>>,
    /// The type is not simple at all (complex type with complex content).
    pub not_simple: bool,
}

impl St {
    fn new(variety: Variety, ws: Ws) -> St {
        St {
            variety,
            ws,
            facets: Vec::new(),
            patterns: Vec::new(),
            enums: Vec::new(),
            not_simple: false,
        }
    }
}

const BUILTIN_NAMES: &[&str] = &[
    "anySimpleType",
    "anyType",
    "string",
    "boolean",
    "decimal",
    "float",
    "double",
    "duration",
    "dateTime",
    "time",
    "date",
    "gYearMonth",
    "gYear",
    "gMonthDay",
    "gDay",
    "gMonth",
    "hexBinary",
    "base64Binary",
    "anyURI",
    "QName",
    "NOTATION",
    "normalizedString",
    "token",
    "language",
    "NMTOKEN",
    "NMTOKENS",
    "Name",
    "NCName",
    "ID",
    "IDREF",
    "IDREFS",
    "ENTITY",
    "ENTITIES",
    "integer",
    "nonPositiveInteger",
    "negativeInteger",
    "long",
    "int",
    "short",
    "byte",
    "nonNegativeInteger",
    "unsignedLong",
    "unsignedInt",
    "unsignedShort",
    "unsignedByte",
    "positiveInteger",
];

fn static_name(local: &str) -> Option<&'static str> {
    BUILTIN_NAMES.iter().copied().find(|n| *n == local)
}

/// Compile a built-in type.
pub(crate) fn builtin_st(local: &str) -> Option<St> {
    let name = static_name(local)?;
    Some(match name {
        "anySimpleType" | "anyType" => St::new(Variety::Any, Ws::Preserve),
        "NMTOKENS" | "IDREFS" | "ENTITIES" => {
            let item = match name {
                "NMTOKENS" => "NMTOKEN",
                "IDREFS" => "IDREF",
                _ => "ENTITY",
            };
            let mut st = St::new(Variety::List(Arc::new(builtin_st(item)?)), Ws::Collapse);
            st.facets.push(Facet::MinLength(1));
            st
        }
        "string" => St::new(Variety::Atomic(name), Ws::Preserve),
        "normalizedString" => St::new(Variety::Atomic(name), Ws::Replace),
        _ => St::new(Variety::Atomic(name), Ws::Collapse),
    })
}

fn is_hex(s: &str) -> bool {
    s.len().is_multiple_of(2) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// XSD 1.0 base64Binary lexical space (single spaces allowed between characters).
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut data = String::with_capacity(s.len());
    let mut pad = 0;
    let mut last = ' ';
    for ch in s.chars() {
        match ch {
            ' ' => continue,
            'A'..='Z' | 'a'..='z' | '0'..='9' | '+' | '/' => {
                if pad > 0 {
                    return None;
                }
                data.push(ch);
                last = ch;
            }
            '=' => {
                pad += 1;
                if pad > 2 {
                    return None;
                }
            }
            _ => return None,
        }
    }
    let ok = match pad {
        0 => data.len().is_multiple_of(4),
        1 => data.len() % 4 == 3 && "AEIMQUYcgkosw048".contains(last),
        _ => data.len() % 4 == 2 && "AQgw".contains(last),
    };
    if !ok {
        return None;
    }
    let val = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' => 62,
            _ => 63,
        }
    };
    let bytes = data.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4 + 2);
    for chunk in bytes.chunks(4) {
        let mut acc = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            acc |= val(c) << (18 - 6 * i);
        }
        out.push((acc >> 16) as u8);
        if chunk.len() > 2 {
            out.push((acc >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

fn float_lexical_ok(v: &str) -> bool {
    if matches!(v, "INF" | "-INF" | "NaN") {
        return true;
    }
    let b = v.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut nd = i - ds;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let fs = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        nd += i - fs;
    }
    if nd == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let es = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == es {
            return false;
        }
    }
    i == b.len()
}

fn integer_lexical_ok(v: &str) -> bool {
    let body = v.strip_prefix(['+', '-']).unwrap_or(v);
    !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit())
}

fn int_bounds(local: &str) -> (Option<&'static str>, Option<&'static str>) {
    match local {
        "nonPositiveInteger" => (None, Some("0")),
        "negativeInteger" => (None, Some("-1")),
        "long" => (Some("-9223372036854775808"), Some("9223372036854775807")),
        "int" => (Some("-2147483648"), Some("2147483647")),
        "short" => (Some("-32768"), Some("32767")),
        "byte" => (Some("-128"), Some("127")),
        "nonNegativeInteger" => (Some("0"), None),
        "unsignedLong" => (Some("0"), Some("18446744073709551615")),
        "unsignedInt" => (Some("0"), Some("4294967295")),
        "unsignedShort" => (Some("0"), Some("65535")),
        "unsignedByte" => (Some("0"), Some("255")),
        "positiveInteger" => (Some("1"), None),
        _ => (None, None),
    }
}

fn language_ok(v: &str) -> bool {
    !v.is_empty()
        && v.split('-').enumerate().all(|(i, p)| {
            !p.is_empty()
                && p.len() <= 8
                && if i == 0 {
                    p.bytes().all(|ch| ch.is_ascii_alphabetic())
                } else {
                    p.bytes().all(|ch| ch.is_ascii_alphanumeric())
                }
        })
}

/// Parse an already whitespace-normalized lexical value of a built-in atomic type.
pub(crate) fn builtin_parse(local: &str, v: &str, ctx: Option<Node<'_>>) -> Option<V> {
    Some(match local {
        "string" | "anySimpleType" | "anyType" => V::Str(v.to_string()),
        "normalizedString" => {
            if v.contains(['\t', '\n', '\r']) {
                return None;
            }
            V::Str(v.to_string())
        }
        "token" => {
            if v.contains(['\t', '\n', '\r'])
                || v.starts_with(' ')
                || v.ends_with(' ')
                || v.contains("  ")
            {
                return None;
            }
            V::Str(v.to_string())
        }
        "language" => {
            if !language_ok(v) {
                return None;
            }
            V::Str(v.to_string())
        }
        "NMTOKEN" => {
            if v.is_empty() || !v.chars().all(crossfoot_xml::is_name_char) {
                return None;
            }
            V::Str(v.to_string())
        }
        "Name" => {
            if !is_name(v) {
                return None;
            }
            V::Str(v.to_string())
        }
        "NCName" | "ID" | "IDREF" | "ENTITY" => {
            if !is_ncname(v) {
                return None;
            }
            V::Str(v.to_string())
        }
        "boolean" => match v {
            "true" | "1" => V::Bool(true),
            "false" | "0" => V::Bool(false),
            _ => return None,
        },
        "decimal" => V::Dec(decimal_lexical(v)?),
        "integer" | "nonPositiveInteger" | "negativeInteger" | "long" | "int" | "short"
        | "byte" | "nonNegativeInteger" | "unsignedLong" | "unsignedInt" | "unsignedShort"
        | "unsignedByte" | "positiveInteger" => {
            if !integer_lexical_ok(v) {
                return None;
            }
            let d = Decimal::parse(v)?;
            let (lo, hi) = int_bounds(local);
            if let Some(lo) = lo {
                if d < Decimal::parse(lo)? {
                    return None;
                }
            }
            if let Some(hi) = hi {
                if d > Decimal::parse(hi)? {
                    return None;
                }
            }
            V::Dec(d)
        }
        "float" | "double" => {
            if !float_lexical_ok(v) {
                return None;
            }
            let f = match v {
                "INF" => f64::INFINITY,
                "-INF" => f64::NEG_INFINITY,
                "NaN" => f64::NAN,
                _ => v.parse::<f64>().ok()?,
            };
            if local == "float" {
                V::Float(f as f32 as f64)
            } else {
                V::Double(f)
            }
        }
        "dateTime" | "time" | "date" | "gYearMonth" | "gYear" | "gMonthDay" | "gDay" | "gMonth" => {
            V::Dt(datetime::parse(DtKind::from_local(local)?, v)?)
        }
        "duration" => V::Dur(datetime::parse_duration(v)?),
        "hexBinary" => {
            if !is_hex(v) {
                return None;
            }
            V::Hex(
                (0..v.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&v[i..i + 2], 16).unwrap())
                    .collect(),
            )
        }
        "base64Binary" => V::B64(base64_decode(v)?),
        "anyURI" => {
            if !uri_ok(v) {
                return None;
            }
            V::Uri(v.to_string())
        }
        "QName" | "NOTATION" => {
            let q = match ctx {
                Some(n) => n.resolve_qname(v, true)?,
                None => {
                    let ok = match v.split_once(':') {
                        Some((p, l)) => is_ncname(p) && is_ncname(l),
                        None => is_ncname(v),
                    };
                    if !ok {
                        return None;
                    }
                    QName::new("", v)
                }
            };
            if local == "QName" {
                V::QName(q)
            } else {
                V::Notation(q)
            }
        }
        _ => V::Str(v.to_string()),
    })
}

fn decimal_lexical(v: &str) -> Option<Decimal> {
    let body = v.strip_prefix(['+', '-']).unwrap_or(v);
    if body.is_empty()
        || !body.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || body.bytes().filter(|&b| b == b'.').count() > 1
        || body == "."
    {
        return None;
    }
    Decimal::parse(v)
}

/// anyURI: XSD 1.0 accepts nearly any string; reject what can never become a URI reference
/// after escaping (malformed %-escapes, and more than one '#').
fn uri_ok(v: &str) -> bool {
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if !(b.get(i + 1).is_some_and(|c| c.is_ascii_hexdigit())
                && b.get(i + 2).is_some_and(|c| c.is_ascii_hexdigit()))
            {
                return false;
            }
            i += 3;
            continue;
        }
        i += 1;
    }
    if v.matches('#').count() > 1 {
        return false;
    }
    // a scheme, if present, must be well formed
    if let Some(p) = v.find(':') {
        let scheme = &v[..p];
        let looks_scheme = !scheme.is_empty() && !scheme.contains(['/', '?', '#']);
        if looks_scheme
            && !(scheme.as_bytes()[0].is_ascii_alphabetic()
                && scheme
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')))
        {
            return false;
        }
        if looks_scheme && p == 0 {
            return false;
        }
    }
    true
}

fn length_of(v: &V) -> Option<usize> {
    Some(match v {
        V::Str(s) | V::Uri(s) => s.chars().count(),
        V::Hex(b) | V::B64(b) => b.len(),
        V::List(l) => l.len(),
        _ => return None,
    })
}

fn digit_counts(d: &Decimal) -> (u64, u64) {
    let c = d.canonical();
    let c = c.trim_start_matches('-');
    let (ip, fp) = c.split_once('.').unwrap_or((c, ""));
    let fp = fp.trim_end_matches('0');
    let ip = ip.trim_start_matches('0');
    let total = (ip.len() + fp.len()).max(1) as u64;
    (total, fp.len() as u64)
}

fn check_facets(st: &St, v: &V, lexical: &str) -> bool {
    for f in &st.facets {
        let ok = match f {
            Facet::Length(n) => length_of(v).is_none_or(|l| l == *n),
            Facet::MinLength(n) => length_of(v).is_none_or(|l| l >= *n),
            Facet::MaxLength(n) => length_of(v).is_none_or(|l| l <= *n),
            Facet::MinInclusive(b) => {
                matches!(vcmp(v, b), Some(Ordering::Greater | Ordering::Equal))
            }
            Facet::MaxInclusive(b) => matches!(vcmp(v, b), Some(Ordering::Less | Ordering::Equal)),
            Facet::MinExclusive(b) => vcmp(v, b) == Some(Ordering::Greater),
            Facet::MaxExclusive(b) => vcmp(v, b) == Some(Ordering::Less),
            Facet::TotalDigits(n) => match v {
                V::Dec(d) => digit_counts(d).0 <= *n,
                _ => true,
            },
            Facet::FractionDigits(n) => match v {
                V::Dec(d) => digit_counts(d).1 <= *n,
                _ => true,
            },
        };
        if !ok {
            return false;
        }
    }
    for group in &st.patterns {
        if !group.iter().any(|r| r.is_match(lexical)) {
            return false;
        }
    }
    for group in &st.enums {
        if !group.iter().any(|e| veq(v, e)) {
            return false;
        }
    }
    true
}

/// Validate a lexical value against a compiled simple type.
pub(crate) fn validate_st(st: &St, raw: &str, ctx: Option<Node<'_>>, facets: bool) -> Option<V> {
    match &st.variety {
        Variety::Any => {
            let s = normalize(raw, st.ws);
            let v = V::Str(s.clone());
            (!facets || check_facets(st, &v, &s)).then_some(v)
        }
        Variety::Atomic(b) => {
            let s = normalize(raw, st.ws);
            let v = builtin_parse(b, &s, ctx)?;
            (!facets || check_facets(st, &v, &s)).then_some(v)
        }
        Variety::List(item) => {
            let s = collapse(raw);
            let mut items = Vec::new();
            for tok in s.split(' ').filter(|t| !t.is_empty()) {
                items.push(validate_st(item, tok, ctx, true)?);
            }
            let v = V::List(items);
            (!facets || check_facets(st, &v, &s)).then_some(v)
        }
        Variety::Union(members) => {
            let s = normalize(raw, st.ws);
            let v = members
                .iter()
                .find_map(|m| validate_st(m, raw, ctx, true))?;
            (!facets || check_facets(st, &v, &s)).then_some(v)
        }
    }
}

// ---------------------------------------------------------------------------------------
// Compilation of schema-defined types
// ---------------------------------------------------------------------------------------

fn xs_child<'a>(n: Node<'a>, local: &str) -> Option<Node<'a>> {
    n.first_element_named(XS, local)
}

impl SchemaSet {
    /// Compiled simple type for a type name (built-in or schema-defined), memoized.
    pub(crate) fn simple_type(&self, ty: &QName) -> Result<Arc<St>, XsdError> {
        self.simple_type_depth(ty, 0)
    }

    fn simple_type_depth(&self, ty: &QName, depth: u32) -> Result<Arc<St>, XsdError> {
        if depth > 48 {
            return Err(XsdError::new(
                "xmlSchema:typeNotFound",
                format!("circular type definition {}", ty),
            ));
        }
        if &*ty.ns == XS {
            if let Some(st) = self.cache.builtin_get(&ty.local) {
                return Ok(st);
            }
            if let Some(st) = builtin_st(&ty.local) {
                let st = Arc::new(st);
                self.cache.builtin_put(&ty.local, st.clone());
                return Ok(st);
            }
        }
        let Some(td) = self.types.get(ty) else {
            return Err(XsdError::new(
                "xmlSchema:typeNotFound",
                format!("unknown type {}", ty),
            ));
        };
        self.simple_type_node(td.doc, td.node, depth)
    }

    /// Compile the simple type defined by an `xs:simpleType` / `xs:complexType` node.
    pub(crate) fn simple_type_node(
        &self,
        doc: usize,
        node: NodeId,
        depth: u32,
    ) -> Result<Arc<St>, XsdError> {
        if let Some(st) = self.cache.simple_get(doc, node) {
            return Ok(st);
        }
        let n = self.docs[doc].node(node);
        let st = Arc::new(self.compile_simple(doc, n, depth + 1)?);
        self.cache.simple_put(doc, node, st.clone());
        Ok(st)
    }

    fn type_ref(
        &self,
        doc: usize,
        holder: Node<'_>,
        attr: &str,
        depth: u32,
    ) -> Result<Arc<St>, XsdError> {
        if let Some(v) = holder.att(attr) {
            let q = holder.resolve_qname(v, true).ok_or_else(|| {
                XsdError::new(
                    "xmlSchema:typeNotFound",
                    format!("unresolvable type reference {}", v),
                )
                .at(holder)
            })?;
            return self.simple_type_depth(&q, depth);
        }
        if let Some(st) = xs_child(holder, "simpleType") {
            return self.simple_type_node(doc, st.id, depth);
        }
        Ok(Arc::new(builtin_st("anySimpleType").unwrap()))
    }

    fn compile_simple(&self, doc: usize, n: Node<'_>, depth: u32) -> Result<St, XsdError> {
        if n.local() == "simpleType" {
            for c in n.elements() {
                if c.ns() != XS {
                    continue;
                }
                match c.local() {
                    "restriction" => {
                        let base = self.type_ref(doc, c, "base", depth)?;
                        return Ok(self.restrict(&base, c));
                    }
                    "list" => {
                        let item = self.type_ref(doc, c, "itemType", depth)?;
                        return Ok(St::new(Variety::List(item), Ws::Collapse));
                    }
                    "union" => {
                        let mut members = Vec::new();
                        if let Some(m) = c.att("memberTypes") {
                            for t in m.split_whitespace() {
                                let q = c.resolve_qname(t, true).ok_or_else(|| {
                                    XsdError::new(
                                        "xmlSchema:typeNotFound",
                                        format!("unresolvable member type {}", t),
                                    )
                                    .at(c)
                                })?;
                                members.push(self.simple_type_depth(&q, depth)?);
                            }
                        }
                        for st in c.elements_named(XS, "simpleType") {
                            members.push(self.simple_type_node(doc, st.id, depth)?);
                        }
                        let ws = if !members.is_empty()
                            && members.iter().all(|m| m.ws == Ws::Collapse)
                        {
                            Ws::Collapse
                        } else {
                            Ws::Preserve
                        };
                        return Ok(St::new(Variety::Union(members), ws));
                    }
                    _ => {}
                }
            }
            return Ok(builtin_st("anySimpleType").unwrap());
        }
        // complexType
        let Some(sc) = xs_child(n, "simpleContent") else {
            let mut st = builtin_st("anySimpleType").unwrap();
            st.not_simple = true;
            return Ok(st);
        };
        for d in sc.elements() {
            if d.ns() != XS {
                continue;
            }
            match d.local() {
                "extension" => {
                    return self.content_base(doc, d, depth).map(|b| (*b).clone());
                }
                "restriction" => {
                    let base = match xs_child(d, "simpleType") {
                        Some(st) => self.simple_type_node(doc, st.id, depth)?,
                        None => self.content_base(doc, d, depth)?,
                    };
                    return Ok(self.restrict(&base, d));
                }
                _ => {}
            }
        }
        Ok(builtin_st("anySimpleType").unwrap())
    }

    /// The simple content type of the `base` of a simpleContent extension/restriction.
    fn content_base(&self, _doc: usize, d: Node<'_>, depth: u32) -> Result<Arc<St>, XsdError> {
        match d.att("base").and_then(|v| d.resolve_qname(v, true)) {
            Some(q) => self.simple_type_depth(&q, depth),
            None => Ok(Arc::new(builtin_st("anySimpleType").unwrap())),
        }
    }

    /// Apply the facets of a restriction element to a base type.
    fn restrict(&self, base: &St, r: Node<'_>) -> St {
        let mut st = base.clone();
        st.not_simple = false;
        // whiteSpace first: it governs how the other facet values are read
        for f in r.elements_named(XS, "whiteSpace") {
            st.ws = match f.att("value").map(str::trim) {
                Some("preserve") => Ws::Preserve,
                Some("replace") => Ws::Replace,
                Some("collapse") => Ws::Collapse,
                _ => st.ws,
            };
        }
        let mut lex_base = base.clone();
        lex_base.ws = st.ws;
        let mut patterns = Vec::new();
        let mut enums = Vec::new();
        for f in r.elements() {
            if f.ns() != XS {
                continue;
            }
            let val = f.att("value").unwrap_or("");
            let num = || val.trim().parse::<u64>().ok();
            match f.local() {
                "length" => {
                    if let Some(n) = num() {
                        st.facets.push(Facet::Length(n as usize));
                    }
                }
                "minLength" => {
                    if let Some(n) = num() {
                        st.facets.push(Facet::MinLength(n as usize));
                    }
                }
                "maxLength" => {
                    if let Some(n) = num() {
                        st.facets.push(Facet::MaxLength(n as usize));
                    }
                }
                "totalDigits" => {
                    if let Some(n) = num() {
                        st.facets.push(Facet::TotalDigits(n));
                    }
                }
                "fractionDigits" => {
                    if let Some(n) = num() {
                        st.facets.push(Facet::FractionDigits(n));
                    }
                }
                "minInclusive" | "maxInclusive" | "minExclusive" | "maxExclusive" => {
                    if let Some(b) = validate_st(&lex_base, val, Some(f), false) {
                        st.facets.push(match f.local() {
                            "minInclusive" => Facet::MinInclusive(b),
                            "maxInclusive" => Facet::MaxInclusive(b),
                            "minExclusive" => Facet::MinExclusive(b),
                            _ => Facet::MaxExclusive(b),
                        });
                    }
                }
                "pattern" => {
                    if let Some(re) = self.cache.pattern(val) {
                        patterns.push(re);
                    }
                }
                "enumeration" => {
                    if let Some(v) = validate_st(&lex_base, val, Some(f), false) {
                        enums.push(v);
                    } else if let Some(V::QName(_)) = validate_st(&lex_base, val, None, false) {
                        // QName enumeration whose prefix is not declared in the schema:
                        // compare by prefix and local name.
                        let (p, l) = val.trim().split_once(':').unwrap_or(("", val.trim()));
                        enums.push(V::QName(QName::with_prefix(UNRESOLVED, l, p)));
                    } else {
                        // an enumeration value outside the base type: keep it unmatchable
                        enums.push(V::Str(format!("\u{0}invalid-enumeration:{}", val)));
                    }
                }
                _ => {}
            }
        }
        if !patterns.is_empty() {
            st.patterns.push(patterns);
        }
        if !enums.is_empty() {
            st.enums.push(enums);
        }
        st
    }
}

/// Entry point of `SchemaSet::validate_simple`.
pub fn validate(
    set: &SchemaSet,
    ty: &QName,
    lexical: &str,
    ctx: Option<Node<'_>>,
) -> Result<Value, XsdError> {
    let st = set.simple_type(ty)?;
    if st.not_simple {
        return Ok(Value::String(lexical.to_string()));
    }
    match validate_st(&st, lexical, ctx, true) {
        Some(v) => Ok(v.to_public()),
        None => Err(verr(ty, lexical)),
    }
}

/// Validate a lexical value against a built-in type by local name (whitespace applied).
pub fn builtin_value(local: &str, raw: &str, ctx: Option<Node<'_>>) -> Option<Value> {
    let st = builtin_st(local)?;
    validate_st(&st, raw, ctx, true).map(|v| v.to_public())
}

/// Compile a pattern (helper for the cache).
pub(crate) fn compile_pattern(p: &str) -> Option<Regex> {
    crate::xsregex::compile(p).ok()
}
