//! HTML rendering: an accounting layout (indented labels, right-aligned tabular figures,
//! negatives in brackets, ruled totals) that reads like a printed set of accounts.

use crate::statement::{Cell, Row, Statement};

/// The stylesheet used by [`to_html`]; embed it with [`statement_html`] fragments.
pub const STYLE: &str = r#"
:root{
  --paper:#fbf9f4;--sheet:#fffefb;--ink:#1c2230;--muted:#6a6f7b;--faint:#e7e2d6;
  --rule:#1c2230;--accent:#1f5c48;--accent-soft:#e3efe9;--warn:#9a3b1f;
  --serif:"Iowan Old Style","Palatino Linotype",Palatino,"Book Antiqua",Georgia,serif;
  --sans:"Seravek","Gill Sans Nova","Gill Sans","Segoe UI",Ubuntu,"Noto Sans",system-ui,sans-serif;
}
@media (prefers-color-scheme:dark){:root{
  --paper:#14171d;--sheet:#1a1e26;--ink:#e6e3da;--muted:#9a9ea8;--faint:#2b303a;
  --rule:#e6e3da;--accent:#7cc4a6;--accent-soft:#1f2c28;--warn:#e59a7d;}}
*{box-sizing:border-box}
html{background:var(--paper);color:var(--ink)}
body{margin:0;font:15px/1.45 var(--sans);font-feature-settings:"kern","liga"}
.cf-doc{padding:2.5rem clamp(1rem,4vw,3.5rem) 4rem}
.cf-doc>header{display:flex;align-items:baseline;gap:1rem;flex-wrap:wrap;border-bottom:2px solid var(--rule);padding-bottom:.6rem;margin-bottom:1.4rem}
.cf-doc>header h1{font:600 1.9rem/1.1 var(--serif);margin:0;letter-spacing:-.01em}
.cf-doc>header .cf-meta{color:var(--muted);font-size:.9rem}
.cf-toc{columns:18rem auto;column-gap:2.5rem;margin:0 0 2.5rem;padding:0;list-style:none;font-size:.92rem}
.cf-toc li{break-inside:avoid;display:flex;gap:.6rem;padding:.18rem 0;border-bottom:1px dotted var(--faint)}
.cf-toc a{color:inherit;text-decoration:none;flex:1}
.cf-toc a:hover{color:var(--accent)}
.cf-toc .n{color:var(--muted);font-variant-numeric:tabular-nums}
.cf-statement{background:var(--sheet);border:1px solid var(--faint);border-radius:3px;margin:0 0 2.2rem;padding:1.4rem 1.6rem 1.6rem;box-shadow:0 1px 0 var(--faint)}
.cf-statement>h2{font:600 1.32rem/1.2 var(--serif);margin:0 0 .15rem;padding-left:.75rem;border-left:4px solid var(--accent)}
.cf-statement>.cf-sub{color:var(--muted);font-size:.82rem;margin:0 0 1rem .75rem;word-break:break-all}
.cf-table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums lining-nums}
.cf-table th,.cf-table td{padding:.28rem .7rem;vertical-align:top}
.cf-table thead th{font-weight:600;font-size:.78rem;letter-spacing:.04em;text-transform:uppercase;color:var(--muted);text-align:right;border-bottom:1px solid var(--rule);vertical-align:bottom;white-space:nowrap}
.cf-table thead th.cf-label{text-align:left}
.cf-table thead tr.cf-band th{text-align:center;color:var(--ink);border-bottom:1px solid var(--faint);padding-bottom:.2rem}
.cf-table thead tr.cf-band th.cf-label{border-bottom:0}
.cf-table thead th .cf-dim{display:block;text-transform:none;letter-spacing:0;font-weight:500;color:var(--ink);white-space:normal}
.cf-table thead th .cf-unit{display:block;font-weight:500;color:var(--accent);letter-spacing:0;text-transform:none}
.cf-table tbody tr:hover td{background:var(--accent-soft)}
.cf-scroll{overflow-x:auto;margin:0 -.4rem;padding:0 .4rem}
.cf-table td.cf-label{width:100%;min-width:18rem}
.cf-table td.cf-num{text-align:right;white-space:nowrap;padding-right:1.35rem;position:relative}
.cf-table td.cf-num.cf-neg{padding-right:.95rem}
.cf-table td.cf-text{text-align:left;min-width:14rem;font-size:.92rem}
.cf-table tr.cf-member td.cf-label{color:var(--muted);font-style:italic}
.cf-table tr.cf-member td.cf-label::before{content:"↳ ";font-style:normal;color:var(--accent)}
.cf-table tr.cf-abstract td.cf-label{font-weight:650;padding-top:.75rem}
.cf-table tr.cf-abstract.cf-d0 td.cf-label{font:600 .8rem/1.3 var(--sans);letter-spacing:.07em;text-transform:uppercase;color:var(--accent);padding-top:1rem}
.cf-table tr.cf-total td.cf-label{font-weight:600}
.cf-table tr.cf-total td.cf-num{font-weight:600;border-top:1px solid var(--rule)}
.cf-table tr.cf-grand td.cf-num{border-bottom:3px double var(--rule)}
.cf-table .cf-nil{color:var(--muted)}
.cf-table .cf-dup::after{content:"";position:absolute;right:.35rem;top:.75em;width:.38rem;height:.38rem;border-radius:50%;background:var(--warn)}
.cf-empty{color:var(--muted);font-style:italic}
@media print{html{background:#fff}.cf-statement{box-shadow:none;border:0;break-inside:auto}.cf-toc{display:none}}
"#;

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

fn anchor(st: &Statement, i: usize) -> String {
    let slug: String = st
        .title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|s| !s.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("-");
    format!("s{}-{}", i + 1, slug)
}

fn currency_symbol(u: &str) -> &str {
    match u {
        "GBP" => "£",
        "EUR" => "€",
        "USD" => "$",
        "JPY" => "¥",
        other => other,
    }
}

fn cell_html(c: &Cell, row: &Row, out: &mut String) {
    let mut class = String::from(if c.numeric { "cf-num" } else { "cf-text" });
    if c.negative {
        class.push_str(" cf-neg");
    }
    if c.value.is_none() {
        class.push_str(" cf-nil");
    }
    if c.inconsistent {
        class.push_str(" cf-dup");
    }
    out.push_str("<td class=\"");
    out.push_str(&class);
    out.push_str("\" title=\"");
    let mut tip = row.name.clone();
    if let Some(id) = &c.fact_id {
        tip.push_str(&format!(" · #{}", id));
    }
    if let Some(d) = &c.decimals {
        tip.push_str(&format!(" · decimals {}", d));
    }
    if let Some(u) = &c.unit {
        tip.push_str(&format!(" · {}", u));
    }
    if c.duplicates > 0 {
        tip.push_str(&format!(
            " · {} duplicate{}{}",
            c.duplicates,
            if c.duplicates == 1 { "" } else { "s" },
            if c.inconsistent {
                " (inconsistent)"
            } else {
                ""
            }
        ));
    }
    esc(&tip, out);
    out.push_str("\">");
    esc(&c.display, out);
    out.push_str("</td>");
}

/// One statement as an HTML `<section>` (uses the [`STYLE`] classes).
pub fn statement_html(st: &Statement, id: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "<section class=\"cf-statement\" id=\"{}\">\n<h2>",
        id
    ));
    esc(&st.title, &mut out);
    out.push_str("</h2>\n<p class=\"cf-sub\">");
    esc(&st.role, &mut out);
    out.push_str("</p>\n");
    if st.rows.is_empty() {
        out.push_str(
            "<p class=\"cf-empty\">No facts are reported for this statement.</p>\n</section>\n",
        );
        return out;
    }
    out.push_str("<div class=\"cf-scroll\"><table class=\"cf-table\">\n<thead>");
    let has_dims = st.columns.iter().any(|c| !c.dims.is_empty());
    if has_dims {
        // period band spanning its member columns
        out.push_str("<tr class=\"cf-band\"><th class=\"cf-label\"></th>");
        let mut i = 0;
        while i < st.columns.len() {
            let mut j = i + 1;
            while j < st.columns.len() && st.columns[j].period == st.columns[i].period {
                j += 1;
            }
            out.push_str(&format!("<th scope=\"colgroup\" colspan=\"{}\">", j - i));
            esc(&st.columns[i].period_label, &mut out);
            out.push_str("</th>");
            i = j;
        }
        out.push_str("</tr>");
    }
    out.push_str("<tr><th class=\"cf-label\" scope=\"col\"></th>");
    for col in &st.columns {
        out.push_str("<th scope=\"col\">");
        if has_dims {
            for d in &col.dims {
                out.push_str("<span class=\"cf-dim\" title=\"");
                esc(&d.dimension_label, &mut out);
                out.push_str("\">");
                esc(d.member_label.trim_end_matches(" [default]"), &mut out);
                out.push_str("</span>");
            }
        } else {
            esc(&col.period_label, &mut out);
        }
        if let Some(u) = &st.unit_note {
            out.push_str("<span class=\"cf-unit\">");
            esc(currency_symbol(u), &mut out);
            out.push_str("</span>");
        }
        out.push_str("</th>");
    }
    out.push_str("</tr></thead>\n<tbody>\n");
    let last_total = st.rows.iter().rposition(|r| {
        r.is_total
            && r.cells
                .iter()
                .any(|c| c.as_ref().map(|c| c.numeric).unwrap_or(false))
    });
    for (ri, r) in st.rows.iter().enumerate() {
        let mut class = format!("cf-d{}", r.depth.min(9));
        if r.is_abstract {
            class.push_str(" cf-abstract");
        }
        if !r.members.is_empty() {
            class.push_str(" cf-member");
        }
        if r.is_total {
            class.push_str(" cf-total");
        }
        if Some(ri) == last_total {
            class.push_str(" cf-grand");
        }
        out.push_str(&format!(
            "<tr class=\"{}\"><td class=\"cf-label\" style=\"padding-left:{:.2}rem\" title=\"",
            class,
            0.7 + 1.15 * r.depth as f64
        ));
        esc(&r.name, &mut out);
        out.push_str("\">");
        esc(&r.label, &mut out);
        out.push_str("</td>");
        for c in &r.cells {
            match c {
                Some(c) => cell_html(c, r, &mut out),
                None => out.push_str("<td></td>"),
            }
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table></div>\n</section>\n");
    out
}

/// A complete, self-contained HTML document of the statements.
pub fn to_html(statements: &[Statement]) -> String {
    to_html_titled(statements, "Financial statements", "")
}

/// [`to_html`] with a document title and a subtitle line (e.g. entity and period).
pub fn to_html_titled(statements: &[Statement], title: &str, subtitle: &str) -> String {
    let mut out = String::with_capacity(16384);
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>");
    esc(title, &mut out);
    out.push_str("</title>\n<style>");
    out.push_str(STYLE);
    out.push_str("</style>\n</head>\n<body>\n<main class=\"cf-doc\">\n<header><h1>");
    esc(title, &mut out);
    out.push_str("</h1><span class=\"cf-meta\">");
    if !subtitle.is_empty() {
        esc(subtitle, &mut out);
        out.push_str(" · ");
    }
    let facts: usize = statements.iter().map(|s| s.fact_count()).sum();
    out.push_str(&format!(
        "{} statements · {} facts</span></header>\n",
        statements.len(),
        facts
    ));
    out.push_str("<ol class=\"cf-toc\">\n");
    for (i, st) in statements.iter().enumerate() {
        out.push_str(&format!("<li><a href=\"#{}\">", anchor(st, i)));
        esc(&st.title, &mut out);
        out.push_str(&format!(
            "</a><span class=\"n\">{}</span></li>\n",
            st.fact_count()
        ));
    }
    out.push_str("</ol>\n");
    for (i, st) in statements.iter().enumerate() {
        out.push_str(&statement_html(st, &anchor(st, i)));
    }
    out.push_str("</main>\n</body>\n</html>\n");
    out
}
