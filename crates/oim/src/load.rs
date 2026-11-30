//! OIM → xBRL-XML: parse xBRL-JSON (or xBRL-CSV) into OIM facts and write an equivalent
//! XBRL 2.1 instance document that the engine loads like any other instance.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::Value;

use crossfoot_core::datetime::XDateTime;
use crossfoot_core::xml::{escape_attr, escape_text};
use crossfoot_core::{ns, Dts, QName};

use crate::model::{OimFact, FACT_EXPLANATORY_FACT, NS_OIM};
use crate::OimError;

/// A parsed OIM report.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    /// prefix → namespace
    pub namespaces: IndexMap<String, String>,
    pub taxonomy: Vec<String>,
    /// alias → arcrole
    pub link_types: HashMap<String, String>,
    /// alias → link role
    pub link_groups: HashMap<String, String>,
    pub facts: Vec<OimFact>,
}

fn err(msg: impl Into<String>) -> OimError {
    OimError {
        code: "xbrlje:invalidJSON".into(),
        message: msg.into(),
    }
}

fn str_map(v: Option<&Value>) -> IndexMap<String, String> {
    let mut m = IndexMap::new();
    if let Some(Value::Object(o)) = v {
        for (k, v) in o {
            if let Some(s) = v.as_str() {
                m.insert(k.clone(), s.to_string());
            }
        }
    }
    m
}

/// Parse an xBRL-JSON document.
pub fn parse_json(json: &str) -> Result<Parsed, OimError> {
    #[derive(serde::Deserialize)]
    struct Doc {
        #[serde(rename = "documentInfo")]
        document_info: Value,
        #[serde(default)]
        facts: IndexMap<String, Value>,
    }
    let doc: Doc =
        serde_json::from_str(json).map_err(|e| err(format!("not valid xBRL-JSON: {}", e)))?;
    let di = doc
        .document_info
        .as_object()
        .ok_or_else(|| err("documentInfo is not an object"))?;
    let dt = di
        .get("documentType")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !dt.ends_with("/xbrl-json") {
        return Err(OimError {
            code: "oimce:unsupportedDocumentType".into(),
            message: format!("documentType {:?} is not xBRL-JSON", dt),
        });
    }
    let mut p = Parsed {
        namespaces: str_map(di.get("namespaces")),
        ..Default::default()
    };
    if let Some(Value::Array(a)) = di.get("taxonomy") {
        p.taxonomy = a
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
    }
    p.link_types = str_map(di.get("linkTypes")).into_iter().collect();
    p.link_groups = str_map(di.get("linkGroups")).into_iter().collect();
    for (id, f) in doc.facts {
        let o = f
            .as_object()
            .ok_or_else(|| err(format!("fact {} is not an object", id)))?;
        let mut fact = OimFact {
            id: id.clone(),
            ..Default::default()
        };
        fact.value = match o.get("value") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(other) => Some(other.to_string()),
        };
        fact.decimals = match o.get("decimals") {
            Some(Value::Number(n)) => n.as_i64(),
            _ => None,
        };
        if let Some(Value::Object(dims)) = o.get("dimensions") {
            for (k, v) in dims {
                let s = match v {
                    Value::Null => None,
                    Value::String(s) => Some(s.clone()),
                    other => Some(other.to_string()),
                };
                match k.as_str() {
                    "concept" => fact.concept = s.unwrap_or_default(),
                    "entity" => fact.entity = s,
                    "period" => fact.period = s,
                    "unit" => fact.unit = s,
                    "language" => fact.language = s,
                    "noteId" => fact.note_id = s,
                    _ => fact.dims.push((k.clone(), s)),
                }
            }
        }
        if let Some(Value::Object(links)) = o.get("links") {
            for (t, groups) in links {
                if let Value::Object(groups) = groups {
                    for (g, ids) in groups {
                        let ids: Vec<String> = ids
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        fact.links.push((t.clone(), g.clone(), ids));
                    }
                }
            }
        }
        if fact.concept.is_empty() {
            return Err(OimError {
                code: "oime:missingConceptDimension".into(),
                message: format!("fact {} has no concept", id),
            });
        }
        p.facts.push(fact);
    }
    Ok(p)
}

struct Names {
    /// prefix → ns of the report
    ns: IndexMap<String, String>,
    /// infrastructure prefixes chosen for the output
    xbrli: String,
    link: String,
    xlink: String,
    xbrldi: String,
    xsi: String,
}

impl Names {
    fn new(report: &IndexMap<String, String>) -> Names {
        let mut ns = report.clone();
        let pick = |uri: &str, pref: &str, ns: &mut IndexMap<String, String>| -> String {
            if let Some((p, _)) = ns.iter().find(|(_, u)| u.as_str() == uri) {
                return p.clone();
            }
            let mut cand = pref.to_string();
            let mut n = 0;
            while ns.contains_key(&cand) {
                n += 1;
                cand = format!("{}{}", pref, n);
            }
            ns.insert(cand.clone(), uri.to_string());
            cand
        };
        let xbrli = pick(ns::XBRLI, "xbrli", &mut ns);
        let link = pick(ns::LINK, "link", &mut ns);
        let xlink = pick(ns::XLINK, "xlink", &mut ns);
        let xbrldi = pick(ns::XBRLDI, "xbrldi", &mut ns);
        let xsi = pick(ns::XSI, "xsi", &mut ns);
        Names {
            ns,
            xbrli,
            link,
            xlink,
            xbrldi,
            xsi,
        }
    }
    /// Expand an SQName.
    fn expand(&self, sq: &str) -> Result<QName, OimError> {
        let (p, l) = sq.split_once(':').ok_or_else(|| OimError {
            code: "oimce:invalidSQName".into(),
            message: format!("{:?} is not an SQName", sq),
        })?;
        let uri = self.ns.get(p).ok_or_else(|| OimError {
            code: "oimce:unboundPrefix".into(),
            message: format!("prefix {:?} is not bound in documentInfo.namespaces", p),
        })?;
        Ok(QName::with_prefix(uri, l, p))
    }
}

#[derive(Default)]
struct LinkParts {
    labels: HashSet<String>,
    resources: String,
    arcs: String,
}

/// `YYYY-MM-DDT00:00:00` → date (end dates and instants move back one day).
fn period_date(s: &str, end: bool) -> String {
    if let Some(d) = s.strip_suffix("T00:00:00") {
        if !end {
            return d.to_string();
        }
        if let Some(x) = XDateTime::parse(s, false) {
            let prev = XDateTime {
                secs: x.secs - 86400,
                nanos: 0,
                date_only: false,
                has_tz: false,
            };
            let (y, m, dd, _, _, _) = prev.parts();
            return format!("{:04}-{:02}-{:02}", y, m, dd);
        }
    }
    s.to_string()
}

fn parse_unit(s: &str) -> (Vec<String>, Vec<String>) {
    let strip = |x: &str| {
        x.trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .to_string()
    };
    let (n, d) = match s.split_once('/') {
        Some((n, d)) => (strip(n), strip(d)),
        None => (strip(s), String::new()),
    };
    let split = |x: &str| {
        x.split('*')
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .collect::<Vec<_>>()
    };
    (split(&n), split(&d))
}

/// Write the xBRL-XML instance for a parsed OIM report.
pub fn to_xml(p: &Parsed, dts: Option<&Dts>) -> Result<String, OimError> {
    let names = Names::new(&p.namespaces);
    let mut used_ids: HashSet<String> = p.facts.iter().map(|f| f.id.clone()).collect();
    let fresh = |prefix: &str, used: &mut HashSet<String>| -> String {
        let mut n = used.len();
        loop {
            n += 1;
            let c = format!("{}{}", prefix, n);
            if used.insert(c.clone()) {
                return c;
            }
        }
    };

    // the most common language becomes the document default
    let mut lang_count: IndexMap<String, usize> = IndexMap::new();
    for f in &p.facts {
        if f.note_id.is_none() {
            if let Some(l) = &f.language {
                *lang_count.entry(l.clone()).or_default() += 1;
            }
        }
    }
    let default_lang = lang_count
        .iter()
        .max_by_key(|(_, c)| **c)
        .map(|(l, _)| l.clone());

    let (xi, lk, xl, di, xs) = (
        &names.xbrli,
        &names.link,
        &names.xlink,
        &names.xbrldi,
        &names.xsi,
    );
    let mut contexts: IndexMap<String, (String, String)> = IndexMap::new(); // key → (id, xml)
    let mut units: IndexMap<String, (String, String)> = IndexMap::new();
    let mut facts_xml = String::new();
    // footnote links grouped by link role
    let mut by_group: IndexMap<String, LinkParts> = IndexMap::new();

    for f in &p.facts {
        if f.note_id.is_some()
            || f.concept == "xbrl:note"
            || names
                .expand(&f.concept)
                .map(|q| &*q.ns == NS_OIM)
                .unwrap_or(false)
        {
            continue;
        }
        let concept = names.expand(&f.concept)?;
        let decl = dts.and_then(|d| d.concept(&concept));
        let numeric = decl
            .map(|c| c.is_numeric)
            .unwrap_or(f.unit.is_some() || f.decimals.is_some());

        // context
        let mut cx = String::new();
        let (scheme, ident) = match &f.entity {
            Some(e) => {
                let q = names.expand(e)?;
                (q.ns.to_string(), q.local.to_string())
            }
            None => ("https://xbrl.org/entities".to_string(), "NA".to_string()),
        };
        cx.push_str(&format!("<{xi}:entity><{xi}:identifier scheme=\""));
        escape_attr(&scheme, &mut cx);
        cx.push_str("\">");
        escape_text(&ident, &mut cx);
        cx.push_str(&format!("</{xi}:identifier>"));
        let mut dims_xml = String::new();
        let mut dims = f.dims.clone();
        dims.sort();
        for (d, v) in &dims {
            let dq = names.expand(d)?;
            let ddecl = dts.and_then(|t| t.concept(&dq));
            let typed = ddecl.and_then(|c| c.typed_domain.clone());
            match typed {
                Some(dom) => {
                    let dom_lex = match names.ns.iter().find(|(_, u)| **u == *dom.ns) {
                        Some((pp, _)) => format!("{}:{}", pp, dom.local),
                        None => {
                            return Err(OimError {
                                code: "oimce:unboundPrefix".into(),
                                message: format!("no prefix for typed domain namespace {}", dom.ns),
                            })
                        }
                    };
                    dims_xml.push_str(&format!("<{di}:typedMember dimension=\"{}\">", d));
                    match v {
                        Some(v) => {
                            dims_xml.push_str(&format!("<{}>", dom_lex));
                            escape_text(v, &mut dims_xml);
                            dims_xml.push_str(&format!("</{}>", dom_lex));
                        }
                        None => dims_xml.push_str(&format!("<{} {xs}:nil=\"true\"/>", dom_lex)),
                    }
                    dims_xml.push_str(&format!("</{di}:typedMember>"));
                }
                None => {
                    if dts.is_some() && ddecl.is_none() {
                        return Err(OimError {
                            code: "oime:unknownDimension".into(),
                            message: format!("dimension {} is not in the taxonomy", d),
                        });
                    }
                    let m = v.clone().unwrap_or_default();
                    names.expand(&m)?;
                    dims_xml.push_str(&format!(
                        "<{di}:explicitMember dimension=\"{}\">{}</{di}:explicitMember>",
                        d, m
                    ));
                }
            }
        }
        if !dims_xml.is_empty() {
            cx.push_str(&format!("<{xi}:segment>{}</{xi}:segment>", dims_xml));
        }
        cx.push_str(&format!("</{xi}:entity><{xi}:period>"));
        match &f.period {
            None => cx.push_str(&format!("<{xi}:forever/>")),
            Some(per) => match per.split_once('/') {
                Some((s, e)) => cx.push_str(&format!(
                    "<{xi}:startDate>{}</{xi}:startDate><{xi}:endDate>{}</{xi}:endDate>",
                    period_date(s, false),
                    period_date(e, true)
                )),
                None => cx.push_str(&format!(
                    "<{xi}:instant>{}</{xi}:instant>",
                    period_date(per, true)
                )),
            },
        }
        cx.push_str(&format!("</{xi}:period>"));
        let ctx_id = match contexts.get(&cx) {
            Some((id, _)) => id.clone(),
            None => {
                let id = fresh("_c", &mut used_ids);
                contexts.insert(cx.clone(), (id.clone(), cx));
                id
            }
        };

        // unit
        let mut unit_id = None;
        if numeric {
            let u = f.unit.clone().unwrap_or_else(|| "xbrli:pure".into());
            let (num, den) = parse_unit(&u);
            let mut ux = String::new();
            let measure = |m: &str, out: &mut String| -> Result<(), OimError> {
                let q = if m == "xbrli:pure" || m == "xbrli:shares" {
                    QName::new(ns::XBRLI, &m[6..])
                } else {
                    names.expand(m)?
                };
                let pref = names
                    .ns
                    .iter()
                    .find(|(_, uri)| **uri == *q.ns)
                    .map(|(p, _)| p.clone())
                    .unwrap_or_default();
                out.push_str(&format!(
                    "<{xi}:measure>{}:{}</{xi}:measure>",
                    pref, q.local
                ));
                Ok(())
            };
            if den.is_empty() {
                for m in &num {
                    measure(m, &mut ux)?;
                }
            } else {
                ux.push_str(&format!("<{xi}:divide><{xi}:unitNumerator>"));
                for m in &num {
                    measure(m, &mut ux)?;
                }
                ux.push_str(&format!("</{xi}:unitNumerator><{xi}:unitDenominator>"));
                for m in &den {
                    measure(m, &mut ux)?;
                }
                ux.push_str(&format!("</{xi}:unitDenominator></{xi}:divide>"));
            }
            unit_id = Some(match units.get(&ux) {
                Some((id, _)) => id.clone(),
                None => {
                    let id = fresh("_u", &mut used_ids);
                    units.insert(ux.clone(), (id.clone(), ux));
                    id
                }
            });
        }

        // fact
        let el = format!("{}:{}", concept.prefix, concept.local);
        facts_xml.push_str(&format!("  <{} id=\"", el));
        escape_attr(&f.id, &mut facts_xml);
        facts_xml.push_str(&format!("\" contextRef=\"{}\"", ctx_id));
        if let Some(u) = &unit_id {
            facts_xml.push_str(&format!(" unitRef=\"{}\"", u));
        }
        if numeric && f.value.is_some() {
            match f.decimals {
                Some(d) => facts_xml.push_str(&format!(" decimals=\"{}\"", d)),
                None => facts_xml.push_str(" decimals=\"INF\""),
            }
        }
        if let Some(l) = &f.language {
            if Some(l) != default_lang.as_ref() {
                facts_xml.push_str(" xml:lang=\"");
                escape_attr(l, &mut facts_xml);
                facts_xml.push('"');
            }
        }
        match &f.value {
            None => facts_xml.push_str(&format!(" {xs}:nil=\"true\"/>\n")),
            Some(v) => {
                facts_xml.push('>');
                escape_text(v, &mut facts_xml);
                facts_xml.push_str(&format!("</{}>\n", el));
            }
        }

        // links
        for (t, g, targets) in &f.links {
            let arcrole = p
                .link_types
                .get(t)
                .cloned()
                .unwrap_or_else(|| match t.as_str() {
                    "footnote" => crossfoot_core::arcrole::FACT_FOOTNOTE.to_string(),
                    "explanatoryFact" => FACT_EXPLANATORY_FACT.to_string(),
                    other => other.to_string(),
                });
            let role = p.link_groups.get(g).cloned().unwrap_or_else(|| {
                if g == "_" {
                    crossfoot_core::role::LINK.to_string()
                } else {
                    g.clone()
                }
            });
            let entry = by_group.entry(role).or_default();
            let lbl = format!("loc_{}", f.id);
            if entry.labels.insert(lbl.clone()) {
                entry.resources.push_str(&format!(
                    "    <{lk}:loc {xl}:type=\"locator\" {xl}:href=\"#{}\" {xl}:label=\"{}\"/>\n",
                    f.id, lbl
                ));
            }
            for t_id in targets {
                let note = p.facts.iter().find(|n| {
                    n.note_id.as_deref() == Some(t_id.as_str())
                        || (n.id == *t_id && n.concept == "xbrl:note")
                });
                let to_lbl = if note.is_some() {
                    format!("note_{}", t_id)
                } else {
                    format!("loc_{}", t_id)
                };
                if entry.labels.insert(to_lbl.clone()) {
                    match note {
                        None => entry.resources.push_str(&format!("    <{lk}:loc {xl}:type=\"locator\" {xl}:href=\"#{}\" {xl}:label=\"{}\"/>\n", t_id, to_lbl)),
                        Some(n) => {
                            let mut r = format!("    <{lk}:footnote {xl}:type=\"resource\" {xl}:label=\"{}\" {xl}:role=\"{}\" id=\"", to_lbl, crossfoot_core::role::FOOTNOTE);
                            escape_attr(t_id, &mut r);
                            r.push('"');
                            if let Some(l) = &n.language {
                                r.push_str(" xml:lang=\"");
                                escape_attr(l, &mut r);
                                r.push('"');
                            }
                            r.push('>');
                            escape_text(n.value.as_deref().unwrap_or(""), &mut r);
                            r.push_str(&format!("</{lk}:footnote>\n"));
                            entry.resources.push_str(&r);
                        }
                    }
                }
                entry.arcs.push_str(&format!("    <{lk}:footnoteArc {xl}:type=\"arc\" {xl}:arcrole=\"{}\" {xl}:from=\"{}\" {xl}:to=\"{}\"/>\n", arcrole, lbl, to_lbl));
            }
        }
    }

    let mut out = String::with_capacity(facts_xml.len() + 4096);
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str(&format!("<{xi}:xbrl"));
    for (pfx, uri) in &names.ns {
        if pfx == "xml" {
            continue;
        }
        out.push_str(&format!(" xmlns:{}=\"", pfx));
        escape_attr(uri, &mut out);
        out.push('"');
    }
    if let Some(l) = &default_lang {
        out.push_str(" xml:lang=\"");
        escape_attr(l, &mut out);
        out.push('"');
    }
    out.push_str(">\n");
    for t in &p.taxonomy {
        let lower = t.to_ascii_lowercase();
        let kind = if lower.ends_with(".xsd") {
            "schemaRef"
        } else {
            "linkbaseRef"
        };
        out.push_str(&format!("  <{lk}:{kind} {xl}:type=\"simple\" {xl}:href=\""));
        escape_attr(t, &mut out);
        out.push('"');
        if kind == "linkbaseRef" {
            out.push_str(&format!(
                " {xl}:arcrole=\"http://www.w3.org/1999/xlink/properties/linkbase\""
            ));
        }
        out.push_str("/>\n");
    }
    for (id, cx) in contexts.values() {
        out.push_str(&format!(
            "  <{xi}:context id=\"{}\">{}</{xi}:context>\n",
            id, cx
        ));
    }
    for (id, ux) in units.values() {
        out.push_str(&format!("  <{xi}:unit id=\"{}\">{}</{xi}:unit>\n", id, ux));
    }
    out.push_str(&facts_xml);
    for (
        role,
        LinkParts {
            resources, arcs, ..
        },
    ) in &by_group
    {
        out.push_str(&format!(
            "  <{lk}:footnoteLink {xl}:type=\"extended\" {xl}:role=\""
        ));
        escape_attr(role, &mut out);
        out.push_str("\">\n");
        out.push_str(resources);
        out.push_str(arcs);
        out.push_str(&format!("  </{lk}:footnoteLink>\n"));
    }
    out.push_str(&format!("</{xi}:xbrl>\n"));
    Ok(out)
}

/// Parse a minimal RFC 4180 CSV document into rows of cells.
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut cell)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                any = false;
            }
            _ => cell.push(c),
        }
    }
    if any {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// Decode a CSV cell: `None` = empty cell (no value), `Some(None)` = `#nil`.
fn csv_cell(s: &str) -> Option<Option<String>> {
    match s {
        "" => None,
        "#nil" => Some(None),
        "#empty" => Some(Some(String::new())),
        _ if s.starts_with("##") => Some(Some(s[1..].to_string())),
        _ => Some(Some(s.to_string())),
    }
}

/// Parse an xBRL-CSV report written as row-per-fact tables (the shape [`crate::to_xbrl_csv`]
/// writes): every template dimension is a `$column` reference or a constant, the value column
/// has its own dimensions, and `decimals` is a template property.
pub fn parse_csv_report(files: &[(String, Vec<u8>)]) -> Result<Parsed, OimError> {
    let cerr = |m: String| OimError {
        code: "xbrlce:invalidJSONStructure".into(),
        message: m,
    };
    let (_, meta) = files
        .iter()
        .find(|(n, _)| n.ends_with(".json"))
        .ok_or_else(|| cerr("no metadata JSON file".into()))?;
    let meta: Value =
        serde_json::from_slice(meta).map_err(|e| cerr(format!("metadata is not JSON: {}", e)))?;
    let di = meta
        .get("documentInfo")
        .and_then(|v| v.as_object())
        .ok_or_else(|| cerr("no documentInfo".into()))?;
    let mut p = Parsed {
        namespaces: str_map(di.get("namespaces")),
        ..Default::default()
    };
    if let Some(Value::Array(a)) = di.get("taxonomy") {
        p.taxonomy = a
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
    }
    p.link_types = str_map(di.get("linkTypes")).into_iter().collect();
    p.link_groups = str_map(di.get("linkGroups")).into_iter().collect();
    let templates = meta
        .get("tableTemplates")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let tables = meta
        .get("tables")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    // fact id by "table.row.column"
    let mut ids: HashMap<String, String> = HashMap::new();
    for (tname, t) in &tables {
        let tmpl_name = t.get("template").and_then(|v| v.as_str()).unwrap_or(tname);
        let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let tmpl = templates
            .get(tmpl_name)
            .ok_or_else(|| cerr(format!("table {} has no template {}", tname, tmpl_name)))?;
        let data = files
            .iter()
            .find(|(n, _)| n == url || n.ends_with(&format!("/{}", url)))
            .ok_or_else(|| cerr(format!("missing CSV file {}", url)))?;
        let rows = parse_csv(&String::from_utf8_lossy(&data.1));
        let Some(header) = rows.first() else { continue };
        let col_of = |name: &str| header.iter().position(|h| h == name);
        let row_id_col = tmpl
            .get("rowIdColumn")
            .and_then(|v| v.as_str())
            .and_then(col_of);
        let tdims = str_map(tmpl.get("dimensions"));
        let tdec = tmpl
            .get("decimals")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let columns = tmpl
            .get("columns")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        for (ri, r) in rows.iter().enumerate().skip(1) {
            let row_id = row_id_col
                .and_then(|c| r.get(c).cloned())
                .unwrap_or_else(|| format!("r{}", ri));
            for (cname, col) in &columns {
                let Some(cdims) = col.get("dimensions").and_then(|v| v.as_object()) else {
                    continue;
                };
                let Some(ci) = col_of(cname) else { continue };
                let Some(value) = csv_cell(r.get(ci).map(|s| s.as_str()).unwrap_or("")) else {
                    continue;
                };
                let resolve = |spec: &str| -> Option<Option<String>> {
                    if let Some(c) = spec.strip_prefix('$') {
                        col_of(c).and_then(|i| csv_cell(r.get(i).map(|s| s.as_str()).unwrap_or("")))
                    } else {
                        Some(Some(spec.to_string()))
                    }
                };
                let mut dims: IndexMap<String, Option<String>> = IndexMap::new();
                for (k, v) in &tdims {
                    if let Some(val) = resolve(v) {
                        dims.insert(k.clone(), val);
                    }
                }
                for (k, v) in str_map(Some(&Value::Object(cdims.clone()))) {
                    if let Some(val) = resolve(&v) {
                        dims.insert(k, val);
                    }
                }
                let id = if columns.len() == 1 || cname == "value" || cname == "footnote" {
                    row_id.clone()
                } else {
                    format!("{}.{}", row_id, cname)
                };
                let mut f = OimFact {
                    id: id.clone(),
                    value,
                    ..Default::default()
                };
                f.decimals = tdec
                    .as_deref()
                    .and_then(resolve)
                    .flatten()
                    .and_then(|d| d.parse().ok());
                for (k, v) in dims {
                    match k.as_str() {
                        "concept" => f.concept = v.unwrap_or_default(),
                        "entity" => f.entity = v,
                        "period" => f.period = v,
                        "unit" => f.unit = v,
                        "language" => f.language = v,
                        _ => f.dims.push((k, v)),
                    }
                }
                if f.concept == "xbrl:note" {
                    f.note_id = Some(id.clone());
                }
                ids.insert(format!("{}.{}.{}", tname, row_id, cname), id);
                p.facts.push(f);
            }
        }
    }
    if let Some(Value::Object(links)) = meta.get("links") {
        for (t, groups) in links {
            let Value::Object(groups) = groups else {
                continue;
            };
            for (g, srcs) in groups {
                let Value::Object(srcs) = srcs else { continue };
                for (src, targets) in srcs {
                    let Some(src_id) = ids.get(src) else { continue };
                    let tids: Vec<String> = targets
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str())
                                .filter_map(|s| ids.get(s).cloned())
                                .collect()
                        })
                        .unwrap_or_default();
                    if let Some(f) = p.facts.iter_mut().find(|f| &f.id == src_id) {
                        f.links.push((t.clone(), g.clone(), tids));
                    }
                }
            }
        }
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(period_date("2025-04-01T00:00:00", false), "2025-04-01");
        assert_eq!(period_date("2026-04-01T00:00:00", true), "2026-03-31");
        assert_eq!(period_date("2026-03-01T00:00:00", true), "2026-02-28");
        assert_eq!(
            period_date("2026-04-01T10:00:00", true),
            "2026-04-01T10:00:00"
        );
    }

    #[test]
    fn units() {
        assert_eq!(
            parse_unit("iso4217:GBP"),
            (vec!["iso4217:GBP".to_string()], vec![])
        );
        assert_eq!(
            parse_unit("(a:x*a:y)/a:z"),
            (
                vec!["a:x".to_string(), "a:y".to_string()],
                vec!["a:z".to_string()]
            )
        );
    }

    #[test]
    fn csv_parse() {
        let rows = parse_csv("a,\"b,\"\"c\"\"\"\r\n1,2\r\n");
        assert_eq!(
            rows,
            vec![
                vec!["a".to_string(), "b,\"c\"".to_string()],
                vec!["1".to_string(), "2".to_string()]
            ]
        );
    }
}
