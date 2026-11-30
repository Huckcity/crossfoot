//! xBRL-CSV 1.0 writer: a JSON metadata file and one row-per-fact CSV table (plus a
//! footnotes table when the report has footnotes).

use std::collections::BTreeSet;

use crate::json::{document_info, jstr};
use crate::model::OimReport;

/// RFC 4180 field quoting.
fn field(s: &str, out: &mut String) {
    if s.contains([',', '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(s);
    }
}

fn row(cells: &[String], out: &mut String) {
    for (i, c) in cells.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        field(c, out);
    }
    out.push_str("\r\n");
}

/// Cell text for a value: `#nil`, `#empty`, `#`-escaping.
fn cell(v: Option<&str>) -> String {
    match v {
        None => "#nil".into(),
        Some("") => "#empty".into(),
        Some(s) if s.starts_with('#') => format!("#{}", s),
        Some(s) => s.to_string(),
    }
}

/// Column name for an SQName dimension (`prefix:local` → `prefix_local`).
fn col_name(sq: &str) -> String {
    sq.replace([':', '.', '-'], "_")
}

pub fn write(r: &OimReport, stem: &str) -> Vec<(String, Vec<u8>)> {
    let facts_file = format!("{}-facts.csv", stem);
    let notes_file = format!("{}-footnotes.csv", stem);
    let meta_file = format!("{}-metadata.json", stem);

    let data_facts: Vec<_> = r.facts.iter().filter(|f| f.note_id.is_none()).collect();
    let notes: Vec<_> = r.facts.iter().filter(|f| f.note_id.is_some()).collect();
    let has_numeric = data_facts.iter().any(|f| f.decimals.is_some());
    let has_lang = data_facts.iter().any(|f| f.language.is_some());
    let has_entity = data_facts.iter().any(|f| f.entity.is_some());
    let has_period = data_facts.iter().any(|f| f.period.is_some());
    let has_unit = data_facts.iter().any(|f| f.unit.is_some());
    let dims: BTreeSet<String> = data_facts
        .iter()
        .flat_map(|f| f.dims.iter().map(|(d, _)| d.clone()))
        .collect();

    // columns: (column name, dimension name or special)
    let mut cols: Vec<(String, String)> = vec![
        ("id".into(), String::new()),
        ("concept".into(), "concept".into()),
    ];
    if has_numeric {
        cols.push(("decimals".into(), String::new()));
    }
    if has_entity {
        cols.push(("entity".into(), "entity".into()));
    }
    if has_period {
        cols.push(("period".into(), "period".into()));
    }
    if has_unit {
        cols.push(("unit".into(), "unit".into()));
    }
    if has_lang {
        cols.push(("language".into(), "language".into()));
    }
    let mut taken: BTreeSet<String> = cols.iter().map(|c| c.0.clone()).collect();
    taken.insert("value".into());
    for d in &dims {
        let mut name = col_name(d);
        while taken.contains(&name) {
            name.push('_');
        }
        taken.insert(name.clone());
        cols.push((name, d.clone()));
    }
    cols.push(("value".into(), String::new()));

    // facts table
    let mut csv = String::new();
    row(
        &cols.iter().map(|c| c.0.clone()).collect::<Vec<_>>(),
        &mut csv,
    );
    for f in &data_facts {
        let mut cells = Vec::with_capacity(cols.len());
        for (name, dim) in &cols {
            let v = match name.as_str() {
                "id" => f.id.clone(),
                "concept" => f.concept.clone(),
                "decimals" => f.decimals.map(|d| d.to_string()).unwrap_or_default(),
                "entity" if dim == "entity" => f
                    .entity
                    .as_deref()
                    .map(|s| cell(Some(s)))
                    .unwrap_or_default(),
                "period" if dim == "period" => f
                    .period
                    .as_deref()
                    .map(|s| cell(Some(s)))
                    .unwrap_or_default(),
                "unit" if dim == "unit" => {
                    f.unit.as_deref().map(|s| cell(Some(s))).unwrap_or_default()
                }
                "language" if dim == "language" => f
                    .language
                    .as_deref()
                    .map(|s| cell(Some(s)))
                    .unwrap_or_default(),
                "value" => cell(f.value.as_deref()),
                _ => match f.dims.iter().find(|(d, _)| d == dim) {
                    Some((_, v)) => cell(v.as_deref()),
                    None => String::new(),
                },
            };
            cells.push(v);
        }
        row(&cells, &mut csv);
    }

    // metadata
    let mut m = String::new();
    m.push_str("{\n \"documentInfo\": ");
    document_info(r, "xbrl-csv", false, &mut m, 1);
    m.push_str(",\n \"tableTemplates\": {\n  \"facts\": {\n   \"rowIdColumn\": \"id\",\n   \"dimensions\": {");
    let dim_cols: Vec<&(String, String)> = cols.iter().filter(|c| !c.1.is_empty()).collect();
    for (i, (name, dim)) in dim_cols.iter().enumerate() {
        m.push_str(if i > 0 { ",\n    " } else { "\n    " });
        jstr(dim, &mut m);
        m.push_str(": ");
        jstr(&format!("${}", name), &mut m);
    }
    m.push_str("\n   },\n");
    if has_numeric {
        m.push_str("   \"decimals\": \"$decimals\",\n");
    }
    m.push_str("   \"columns\": {");
    for (i, (name, _)) in cols.iter().enumerate() {
        m.push_str(if i > 0 { ",\n    " } else { "\n    " });
        jstr(name, &mut m);
        if name == "value" {
            m.push_str(": {\"dimensions\": {}}");
        } else {
            m.push_str(": {}");
        }
    }
    m.push_str("\n   }\n  }");
    if !notes.is_empty() {
        m.push_str(",\n  \"footnotes\": {\n   \"rowIdColumn\": \"id\",\n   \"dimensions\": {\"language\": \"$language\"},\n   \"columns\": {\n    \"id\": {},\n    \"footnote\": {\"dimensions\": {\"concept\": \"xbrl:note\"}},\n    \"language\": {}\n   }\n  }");
    }
    m.push_str("\n },\n \"tables\": {\n  \"facts\": {\"template\": \"facts\", \"url\": ");
    jstr(&facts_file, &mut m);
    m.push('}');
    if !notes.is_empty() {
        m.push_str(",\n  \"footnotes\": {\"template\": \"footnotes\", \"url\": ");
        jstr(&notes_file, &mut m);
        m.push('}');
    }
    m.push_str("\n }");
    // links: type → group → source fact → targets
    let mut links: Vec<(String, String, String, Vec<String>)> = Vec::new();
    for f in &data_facts {
        for (t, g, ids) in &f.links {
            let targets = ids
                .iter()
                .map(|id| {
                    if notes.iter().any(|n| &n.id == id) {
                        format!("footnotes.{}.footnote", id)
                    } else {
                        format!("facts.{}.value", id)
                    }
                })
                .collect();
            links.push((
                t.clone(),
                g.clone(),
                format!("facts.{}.value", f.id),
                targets,
            ));
        }
    }
    if !links.is_empty() {
        links.sort();
        m.push_str(",\n \"links\": {");
        let mut first_t = true;
        let mut i = 0;
        while i < links.len() {
            let t = links[i].0.clone();
            m.push_str(if first_t { "\n  " } else { ",\n  " });
            first_t = false;
            jstr(&t, &mut m);
            m.push_str(": {");
            let mut first_g = true;
            while i < links.len() && links[i].0 == t {
                let g = links[i].1.clone();
                m.push_str(if first_g { "\n   " } else { ",\n   " });
                first_g = false;
                jstr(&g, &mut m);
                m.push_str(": {");
                let mut first_s = true;
                while i < links.len() && links[i].0 == t && links[i].1 == g {
                    m.push_str(if first_s { "\n    " } else { ",\n    " });
                    first_s = false;
                    jstr(&links[i].2, &mut m);
                    m.push_str(": [");
                    for (k, id) in links[i].3.iter().enumerate() {
                        if k > 0 {
                            m.push_str(", ");
                        }
                        jstr(id, &mut m);
                    }
                    m.push(']');
                    i += 1;
                }
                m.push_str("\n   }");
            }
            m.push_str("\n  }");
        }
        m.push_str("\n }");
    }
    m.push_str("\n}\n");

    let mut files = vec![(meta_file, m.into_bytes()), (facts_file, csv.into_bytes())];
    if !notes.is_empty() {
        let mut n = String::new();
        row(&["id".into(), "footnote".into(), "language".into()], &mut n);
        for f in &notes {
            row(
                &[
                    f.id.clone(),
                    cell(f.value.as_deref()),
                    f.language.clone().unwrap_or_default(),
                ],
                &mut n,
            );
        }
        files.push((notes_file, n.into_bytes()));
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        let mut s = String::new();
        row(&["a".into(), "b,c".into(), "say \"hi\"".into()], &mut s);
        assert_eq!(s, "a,\"b,c\",\"say \"\"hi\"\"\"\r\n");
        assert_eq!(cell(None), "#nil");
        assert_eq!(cell(Some("")), "#empty");
        assert_eq!(cell(Some("#x")), "##x");
    }
}
