//! xBRL-JSON 1.0 writer.

use crate::model::{OimFact, OimReport, NS_OIM};

pub(crate) fn jstr(s: &str, out: &mut String) {
    out.push_str(&serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()));
}

fn indent(out: &mut String, n: usize) {
    out.push('\n');
    for _ in 0..n {
        out.push(' ');
    }
}

/// Write `"key": "value"` pairs of an object at depth `d`.
fn obj_strs(out: &mut String, d: usize, pairs: &[(String, String)]) {
    out.push('{');
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        indent(out, d + 1);
        jstr(k, out);
        out.push_str(": ");
        jstr(v, out);
    }
    if !pairs.is_empty() {
        indent(out, d);
    }
    out.push('}');
}

pub(crate) fn document_info(
    r: &OimReport,
    doc_type: &str,
    json_features: bool,
    out: &mut String,
    d: usize,
) {
    out.push('{');
    indent(out, d + 1);
    out.push_str("\"documentType\": ");
    jstr(&format!("{}/{}", NS_OIM, doc_type), out);
    if json_features {
        out.push(',');
        indent(out, d + 1);
        out.push_str("\"features\": {");
        indent(out, d + 2);
        out.push_str("\"xbrl:canonicalValues\": true");
        indent(out, d + 1);
        out.push('}');
    }
    out.push(',');
    indent(out, d + 1);
    out.push_str("\"namespaces\": ");
    obj_strs(out, d + 1, &r.prefixes.sorted());
    if !r.link_types.is_empty() {
        out.push(',');
        indent(out, d + 1);
        out.push_str("\"linkTypes\": ");
        obj_strs(out, d + 1, &r.link_types);
    }
    if !r.link_groups.is_empty() {
        out.push(',');
        indent(out, d + 1);
        out.push_str("\"linkGroups\": ");
        obj_strs(out, d + 1, &r.link_groups);
    }
    out.push(',');
    indent(out, d + 1);
    out.push_str("\"taxonomy\": [");
    for (i, t) in r.taxonomy.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        indent(out, d + 2);
        jstr(t, out);
    }
    if !r.taxonomy.is_empty() {
        indent(out, d + 1);
    }
    out.push(']');
    indent(out, d);
    out.push('}');
}

/// The `dimensions` object of a fact, in Arelle's order.
pub(crate) fn fact_dimensions(f: &OimFact) -> Vec<(String, Option<String>)> {
    let mut v: Vec<(String, Option<String>)> = vec![("concept".into(), Some(f.concept.clone()))];
    if let Some(n) = &f.note_id {
        v.push(("noteId".into(), Some(n.clone())));
    }
    if let Some(l) = &f.language {
        v.push(("language".into(), Some(l.clone())));
    }
    if let Some(e) = &f.entity {
        v.push(("entity".into(), Some(e.clone())));
    }
    if let Some(p) = &f.period {
        v.push(("period".into(), Some(p.clone())));
    }
    v.extend(f.dims.iter().cloned());
    if let Some(u) = &f.unit {
        v.push(("unit".into(), Some(u.clone())));
    }
    v
}

fn write_fact(f: &OimFact, out: &mut String, d: usize) {
    out.push('{');
    indent(out, d + 1);
    out.push_str("\"value\": ");
    match &f.value {
        Some(v) => jstr(v, out),
        None => out.push_str("null"),
    }
    if let Some(dec) = f.decimals {
        out.push(',');
        indent(out, d + 1);
        out.push_str(&format!("\"decimals\": {}", dec));
    }
    out.push(',');
    indent(out, d + 1);
    out.push_str("\"dimensions\": {");
    for (i, (k, v)) in fact_dimensions(f).iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        indent(out, d + 2);
        jstr(k, out);
        out.push_str(": ");
        match v {
            Some(v) => jstr(v, out),
            None => out.push_str("null"),
        }
    }
    indent(out, d + 1);
    out.push('}');
    if !f.links.is_empty() {
        out.push(',');
        indent(out, d + 1);
        out.push_str("\"links\": {");
        let mut types: Vec<&str> = Vec::new();
        for (t, _, _) in &f.links {
            if !types.contains(&t.as_str()) {
                types.push(t);
            }
        }
        for (ti, t) in types.iter().enumerate() {
            if ti > 0 {
                out.push(',');
            }
            indent(out, d + 2);
            jstr(t, out);
            out.push_str(": {");
            for (gi, (_, g, ids)) in f.links.iter().filter(|(tt, _, _)| tt == t).enumerate() {
                if gi > 0 {
                    out.push(',');
                }
                indent(out, d + 3);
                jstr(g, out);
                out.push_str(": [");
                for (k, id) in ids.iter().enumerate() {
                    if k > 0 {
                        out.push_str(", ");
                    }
                    jstr(id, out);
                }
                out.push(']');
            }
            indent(out, d + 2);
            out.push('}');
        }
        indent(out, d + 1);
        out.push('}');
    }
    indent(out, d);
    out.push('}');
}

pub fn write(r: &OimReport) -> String {
    let mut out = String::with_capacity(256 + r.facts.len() * 300);
    out.push('{');
    indent(&mut out, 1);
    out.push_str("\"documentInfo\": ");
    document_info(r, "xbrl-json", true, &mut out, 1);
    out.push(',');
    indent(&mut out, 1);
    out.push_str("\"facts\": {");
    for (i, f) in r.facts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        indent(&mut out, 2);
        jstr(&f.id, &mut out);
        out.push_str(": ");
        write_fact(f, &mut out, 2);
    }
    if !r.facts.is_empty() {
        indent(&mut out, 1);
    }
    out.push('}');
    out.push_str("\n}\n");
    out
}
