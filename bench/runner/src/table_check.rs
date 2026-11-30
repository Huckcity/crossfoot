//! Table-suite checks (owned by the table workstream): run the table linkbase static checks
//! and the renderer, and compare the layout model with the expected `<table>` output.
//!
//! The comparison follows Arelle's `ValidateInfoset.compareRenderingInfosetElts`:
//! same element names, same attributes (`xml:base` ignored; `span` defaults to 1 and
//! `rollup` to false on cells), header order across axes not significant, cell constraints
//! compared as a multiset of (aspect, tag, canonical value) with QName values resolved and
//! period dates normalized to XBRL end-of-day datetimes, labels and other children compared
//! in order, leaf text compared after trimming, and `fact` references resolved against the
//! document base URI.

use crossfoot::{Engine, Loaded};
use crossfoot_core::datetime::XDateTime;
use crossfoot_core::xml::{self, Node};
use crossfoot_core::Diagnostic;

const TM: &str = "http://xbrl.org/2014/table/model";
const XBRLI: &str = "http://www.xbrl.org/2003/instance";

/// Returns the table diagnostics (to merge with the engine's) and, when the variation names
/// an expected layout, whether it matched.
pub fn check(
    _engine: &Engine,
    loaded: &Loaded,
    result_xml: &str,
    testcase_dir: &std::path::Path,
) -> (Vec<Diagnostic>, Option<(bool, String)>) {
    let mut diags = crossfoot_table::validate_linkbases(&loaded.dts);
    let static_errors = diags.iter().any(|d| d.is_error());
    let expected = expected_table(result_xml, testcase_dir);
    let layouts = if static_errors {
        Vec::new()
    } else {
        let (layouts, d) = crossfoot_table::render(&loaded.dts, loaded.instances.first(), None);
        diags.extend(d);
        layouts
    };
    let Some(exp_uri) = expected else {
        return (diags, None);
    };
    let xml_out = crossfoot_table::to_layout_xml(&layouts);
    if let Ok(dir) = std::env::var("CROSSFOOT_TABLE_DUMP") {
        let name = exp_uri.rsplit('/').next().unwrap_or("out.xml");
        let _ = std::fs::write(std::path::Path::new(&dir).join(name), &xml_out);
    }
    let out_uri = "file:///crossfoot-layout-output.xml";
    let got = match xml::parse_str(out_uri, &xml_out) {
        Ok(d) => d,
        Err(e) => {
            return (
                diags,
                Some((
                    false,
                    format!("layout output not well-formed: {}", e.message),
                )),
            )
        }
    };
    let path = exp_uri.strip_prefix("file://").unwrap_or(&exp_uri);
    let want = match std::fs::read(path)
        .ok()
        .and_then(|b| xml::parse(&exp_uri, &b, &Default::default()).ok())
    {
        Some(d) => d,
        None => {
            return (
                diags,
                Some((false, format!("cannot read expected layout {}", exp_uri))),
            )
        }
    };
    let (Some(g), Some(w)) = (got.document_element(), want.document_element()) else {
        return (diags, Some((false, "empty layout document".into())));
    };
    match compare(g, w) {
        Ok(()) => (diags, Some((true, String::new()))),
        Err(e) => (diags, Some((false, format!("layout: {}", e)))),
    }
}

fn expected_table(result_xml: &str, dir: &std::path::Path) -> Option<String> {
    let doc = xml::parse_str("result.xml", result_xml).ok()?;
    let root = doc.document_element()?;
    for e in root.elements() {
        if e.local() == "table" {
            let f = e.string_value().trim().to_string();
            if !f.is_empty() {
                return Some(crossfoot_core::resolve::path_to_uri(&dir.join(f)));
            }
        }
    }
    None
}

fn clark(n: Node<'_>) -> String {
    n.name().clark()
}

fn path_of(n: Node<'_>) -> String {
    let mut parts: Vec<String> = n
        .ancestors()
        .filter(|a| a.is_element())
        .map(|a| format!("{}[{}]", a.local(), a.element_index() + 1))
        .collect();
    parts.reverse();
    parts.push(format!("{}[{}]", n.local(), n.element_index() + 1));
    format!("/{}", parts.join("/"))
}

fn layout_attrs(n: Node<'_>) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = n
        .attributes()
        .iter()
        .filter(|a| !(a.name.ns.as_ref() == xml_ns() && a.name.local.as_ref() == "base"))
        .map(|a| (a.name.clark(), a.value.trim().to_string()))
        .collect();
    if n.is(TM, "cell") {
        let mut span = "1".to_string();
        let mut rollup = "false".to_string();
        v.retain(|(k, val)| {
            if k == "span" {
                let s = val.trim_start_matches('+');
                span = if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
                    s.parse::<u64>()
                        .map(|n| n.to_string())
                        .unwrap_or_else(|_| val.clone())
                } else {
                    val.clone()
                };
                false
            } else if k == "rollup" {
                rollup = match val.as_str() {
                    "1" => "true".into(),
                    "0" => "false".into(),
                    o => o.to_string(),
                };
                false
            } else {
                true
            }
        });
        v.push(("rollup".into(), rollup));
        v.push(("span".into(), span));
    }
    v.sort();
    v
}

fn xml_ns() -> &'static str {
    "http://www.w3.org/XML/1998/namespace"
}

fn layout_children(n: Node<'_>) -> Vec<Node<'_>> {
    let mut c: Vec<Node<'_>> = n.elements().collect();
    if n.is(TM, "table") {
        let mut headers: Vec<Node<'_>> =
            c.iter().copied().filter(|e| e.is(TM, "headers")).collect();
        headers.sort_by_key(|h| h.att("axis").unwrap_or("").to_string());
        let others: Vec<Node<'_>> = c.iter().copied().filter(|e| !e.is(TM, "headers")).collect();
        c = headers;
        c.extend(others);
    } else if n.is(TM, "cell") {
        c.retain(|e| !e.is(TM, "constraint"));
    }
    c
}

fn qname_or_text(n: Node<'_>, text: &str) -> String {
    let t = text.trim();
    if !t.is_empty() && !t.contains(char::is_whitespace) {
        if let Some((p, l)) = t.split_once(':') {
            if let Some(ns) = n.lookup_namespace(p) {
                if xml::is_ncname(l) {
                    return format!("{{{}}}{}", ns, l);
                }
            }
            return t.to_string();
        }
        if xml::is_ncname(t) {
            return t.to_string();
        }
    }
    t.to_string()
}

fn period_text(n: Node<'_>, text: &str) -> String {
    let t = text.trim().replace('Z', "");
    let eod = n.local() != "startDate";
    match XDateTime::parse(&t, eod) {
        Some(d) => d.canonical(),
        None => text.trim().to_string(),
    }
}

fn canonical_value(n: Node<'_>) -> String {
    let mut text = n.child_text().trim().to_string();
    if n.ns() == XBRLI && matches!(n.local(), "startDate" | "endDate" | "instant") {
        text = period_text(n, &text);
    } else if n.is(TM, "value") || n.is(XBRLI, "measure") {
        text = qname_or_text(n, &text);
    }
    let mut attrs: Vec<(String, String)> = n
        .attributes()
        .iter()
        .map(|a| (a.name.clark(), a.value.to_string()))
        .collect();
    attrs.sort();
    let kids: Vec<String> = n.elements().map(canonical_value).collect();
    format!("<{} {:?} {:?} [{}]>", clark(n), attrs, text, kids.join(","))
}

fn canonical_constraint(c: Node<'_>) -> String {
    let aspect = c
        .first_element_named(TM, "aspect")
        .map(|a| qname_or_text(a, &a.child_text()))
        .unwrap_or_default();
    let value = c
        .first_element_named(TM, "value")
        .map(canonical_value)
        .unwrap_or_else(|| "None".into());
    format!("{} | {} | {}", aspect, c.att("tag").unwrap_or(""), value)
}

fn fact_location(n: Node<'_>) -> String {
    let base = n.base_uri();
    xml::resolve_uri(&base, n.child_text().trim())
}

fn compare(src: Node<'_>, cmp: Node<'_>) -> Result<(), String> {
    if src.name() != cmp.name() {
        return Err(format!(
            "expected element {} found {} at {}",
            cmp.local(),
            src.local(),
            path_of(src)
        ));
    }
    let (sa, ca) = (layout_attrs(src), layout_attrs(cmp));
    if sa != ca {
        return Err(format!(
            "{} attributes expected {:?} found {:?} at {}",
            src.local(),
            ca,
            sa,
            path_of(src)
        ));
    }
    if src.is(TM, "cell") {
        let mut s: Vec<String> = src
            .elements_named(TM, "constraint")
            .map(canonical_constraint)
            .collect();
        let mut c: Vec<String> = cmp
            .elements_named(TM, "constraint")
            .map(canonical_constraint)
            .collect();
        s.sort();
        c.sort();
        if s != c {
            return Err(format!(
                "constraints expected {:?} found {:?} at {}",
                c,
                s,
                path_of(src)
            ));
        }
    }
    let (sc, cc) = (layout_children(src), layout_children(cmp));
    if sc.is_empty() && cc.is_empty() {
        let (st, ct) = if src.is(TM, "fact") {
            (fact_location(src), fact_location(cmp))
        } else {
            (
                src.child_text().trim().to_string(),
                cmp.child_text().trim().to_string(),
            )
        };
        if st != ct {
            return Err(format!(
                "{} text expected {:?} found {:?} at {}",
                src.local(),
                ct,
                st,
                path_of(src)
            ));
        }
    }
    if sc.len() != cc.len() {
        return Err(format!(
            "{} expected {} children found {} at {}",
            src.local(),
            cc.len(),
            sc.len(),
            path_of(src)
        ));
    }
    for (s, c) in sc.into_iter().zip(cc) {
        compare(s, c)?;
    }
    Ok(())
}
