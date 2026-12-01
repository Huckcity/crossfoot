//! HTML rendering of a taxonomy diff: a printable change ledger.

use crate::diff::{ConceptBrief, TaxonomyDiff};

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

fn opt(s: &Option<String>) -> String {
    s.as_deref().map(esc).unwrap_or_default()
}

const STYLE: &str = r#"
:root{--paper:#f6f3ea;--ink:#1c2230;--muted:#6b6f7a;--rule:#d9d3c3;--add:#1f7a4d;--add-bg:#e6f2ea;--del:#a3312b;--del-bg:#f6e4e1;--chg:#9a6a00;--chg-bg:#f7eed6;--accent:#24406b}
*{box-sizing:border-box}
body{margin:0;background:var(--paper);color:var(--ink);font:15px/1.5 "Iowan Old Style","Palatino Linotype",Palatino,Georgia,serif}
header{padding:28px 40px 18px;border-bottom:3px double var(--ink);background:linear-gradient(#fbf9f3,#f6f3ea)}
header h1{margin:0;font-size:30px;letter-spacing:.02em;font-weight:600}
header .sub{color:var(--muted);font:13px/1.4 ui-monospace,SFMono-Regular,Menlo,monospace;margin-top:6px;word-break:break-all}
.wrap{display:grid;grid-template-columns:230px 1fr;gap:0}
nav{position:sticky;top:0;align-self:start;height:100vh;overflow:auto;padding:22px 18px;border-right:1px solid var(--rule);font-size:13.5px}
nav a{display:block;color:var(--ink);text-decoration:none;padding:3px 0;border-bottom:1px dotted var(--rule)}
nav a span{float:right;font-variant-numeric:tabular-nums;color:var(--muted)}
nav input{width:100%;padding:6px 8px;margin-bottom:14px;border:1px solid var(--rule);background:#fffdf7;font:inherit}
main{padding:24px 40px 80px}
h2{font-size:21px;margin:34px 0 10px;padding-bottom:4px;border-bottom:1px solid var(--ink);font-weight:600}
h2 small{font-weight:normal;color:var(--muted);font-size:14px;margin-left:8px}
table{border-collapse:collapse;width:100%;font-size:14px}
th{text-align:left;font-weight:600;border-bottom:2px solid var(--ink);padding:5px 8px;font-size:12.5px;text-transform:uppercase;letter-spacing:.06em;color:#3b4253}
td{padding:5px 8px;border-bottom:1px solid var(--rule);vertical-align:top}
td.num,th.num{text-align:right;font-variant-numeric:tabular-nums;font-family:ui-monospace,SFMono-Regular,Menlo,monospace}
code,.qn{font:12.5px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--accent);word-break:break-all}
.qn.ty{word-break:normal;white-space:nowrap}
table.ns td{font:12.5px ui-monospace,monospace;color:var(--accent);word-break:break-all}
.ledger td{font-size:15px}
.ledger tr.total td{border-top:2px solid var(--ink);border-bottom:3px double var(--ink);font-weight:600}
.pos{color:var(--add)}.neg{color:var(--del)}.chg{color:var(--chg)}
tr.add td:first-child{box-shadow:inset 3px 0 var(--add)}tr.del td:first-child{box-shadow:inset 3px 0 var(--del)}tr.mod td:first-child{box-shadow:inset 3px 0 var(--chg)}
.mark{font:700 13px ui-monospace,monospace;width:18px}
.old{background:var(--del-bg);text-decoration:line-through;text-decoration-color:rgba(163,49,43,.45);padding:0 3px;white-space:pre-wrap}
.new{background:var(--add-bg);padding:0 3px;white-space:pre-wrap}
.tag{display:inline-block;font:11px ui-monospace,monospace;padding:0 5px;border:1px solid var(--rule);border-radius:3px;color:var(--muted);margin-left:4px}
details{border:1px solid var(--rule);background:#fffdf7;margin:10px 0}
details>summary{cursor:pointer;padding:8px 12px;list-style:none;display:flex;gap:10px;align-items:baseline}
details>summary::-webkit-details-marker{display:none}
details>summary .t{flex:1;font-weight:600}
details>summary .c{font:12.5px ui-monospace,monospace;color:var(--muted);white-space:nowrap}
details[open]>summary{border-bottom:1px solid var(--rule)}
details .body{padding:6px 12px 12px}
.status{font:11px ui-monospace,monospace;text-transform:uppercase;padding:1px 6px;border-radius:3px}
.status.added{background:var(--add-bg);color:var(--add)}.status.removed{background:var(--del-bg);color:var(--del)}.status.changed{background:var(--chg-bg);color:var(--chg)}
.empty{color:var(--muted);font-style:italic}
footer{color:var(--muted);font-size:12px;margin-top:40px}
@media print{nav{display:none}.wrap{display:block}details{break-inside:avoid}details:not([open]) .body{display:block}body{background:#fff}}
"#;

const SCRIPT: &str = r#"
document.getElementById('flt').addEventListener('input',function(e){
  var q=e.target.value.toLowerCase();
  document.querySelectorAll('tr[data-s]').forEach(function(r){r.style.display=(!q||r.dataset.s.indexOf(q)>=0)?'':'none'});
  document.querySelectorAll('details[data-s]').forEach(function(d){
    var hit=!q||d.dataset.s.indexOf(q)>=0||d.querySelector('tr[data-s]:not([style*="none"])');
    d.style.display=hit?'':'none'; if(q&&hit)d.open=true;});
});
"#;

fn concept_rows(out: &mut String, list: &[ConceptBrief], cls: &str, mark: &str) {
    out.push_str("<table><thead><tr><th></th><th>Concept</th><th>Label</th><th>Type</th><th>Period</th><th>Balance</th></tr></thead><tbody>");
    for c in list {
        out.push_str(&format!(
            "<tr class=\"{cls}\" data-s=\"{s}\"><td class=\"mark {mc}\">{mark}</td><td class=\"qn\">{n}</td><td>{l}{a}</td><td class=\"qn ty\">{t}</td><td>{p}</td><td>{b}</td></tr>",
            s = esc(&format!("{} {}", c.name, c.label.as_deref().unwrap_or("")).to_lowercase()),
            mc = if cls == "add" { "pos" } else { "neg" },
            n = esc(&c.name),
            l = opt(&c.label),
            a = if c.is_abstract { "<span class=\"tag\">abstract</span>" } else { "" },
            t = opt(&c.type_name),
            p = opt(&c.period_type),
            b = opt(&c.balance),
        ));
    }
    out.push_str("</tbody></table>");
}

/// A standalone HTML page for the diff.
pub fn to_html(d: &TaxonomyDiff, title: &str) -> String {
    let s = &d.summary;
    let mut o = String::new();
    o.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    o.push_str(&format!(
        "<title>{}</title><style>{}</style></head><body>",
        esc(title),
        STYLE
    ));
    o.push_str(&format!(
        "<header><h1>{}</h1><div class=\"sub\">from {}<br>to&nbsp;&nbsp; {}</div></header>",
        esc(title),
        esc(&d.old_entry.join(", ")),
        esc(&d.new_entry.join(", "))
    ));
    let rel_total = s.relationships_added
        + s.relationships_removed
        + s.relationships_moved
        + s.relationships_changed;
    o.push_str(
        "<div class=\"wrap\"><nav><input id=\"flt\" placeholder=\"Filter concepts, labels…\">",
    );
    for (id, name, n) in [
        ("summary", "Summary", None),
        ("added", "Concepts added", Some(s.concepts_added)),
        ("removed", "Concepts removed", Some(s.concepts_removed)),
        ("changed", "Concepts changed", Some(s.concepts_changed)),
        (
            "roles",
            "Roles",
            Some(s.roles_added + s.roles_removed + s.roles_changed),
        ),
        ("networks", "Relationships", Some(rel_total)),
    ] {
        o.push_str(&format!(
            "<a href=\"#{}\">{}{}</a>",
            id,
            name,
            n.map(|n| format!("<span>{}</span>", n)).unwrap_or_default()
        ));
    }
    o.push_str("</nav><main>");
    // summary ledger
    o.push_str("<h2 id=\"summary\">Summary</h2><table class=\"ledger\"><thead><tr><th></th><th class=\"num\">Old</th><th class=\"num\">New</th><th class=\"num\">Added</th><th class=\"num\">Removed</th><th class=\"num\">Changed</th></tr></thead><tbody>");
    o.push_str(&format!(
        "<tr><td>Concepts</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num pos\">+{}</td><td class=\"num neg\">−{}</td><td class=\"num chg\">{}</td></tr>",
        s.concepts_old, s.concepts_new, s.concepts_added, s.concepts_removed, s.concepts_changed
    ));
    o.push_str(&format!("<tr><td>&nbsp;&nbsp;of which label changes</td><td></td><td></td><td></td><td></td><td class=\"num chg\">{}</td></tr>", s.label_changes));
    o.push_str(&format!("<tr><td>&nbsp;&nbsp;of which reference changes</td><td></td><td></td><td></td><td></td><td class=\"num chg\">{}</td></tr>", s.reference_changes));
    o.push_str(&format!(
        "<tr><td>Roles</td><td></td><td></td><td class=\"num pos\">+{}</td><td class=\"num neg\">−{}</td><td class=\"num chg\">{}</td></tr>",
        s.roles_added, s.roles_removed, s.roles_changed
    ));
    o.push_str(&format!(
        "<tr><td>Networks</td><td></td><td></td><td class=\"num pos\">+{}</td><td class=\"num neg\">−{}</td><td class=\"num chg\">{}</td></tr>",
        s.networks_added, s.networks_removed, s.networks_changed
    ));
    o.push_str(&format!(
        "<tr class=\"total\"><td>Relationships</td><td></td><td></td><td class=\"num pos\">+{}</td><td class=\"num neg\">−{}</td><td class=\"num chg\">{}</td></tr>",
        s.relationships_added, s.relationships_removed, s.relationships_changed + s.relationships_moved
    ));
    o.push_str("</tbody></table>");
    o.push_str(&format!(
        "<p style=\"color:var(--muted);font-size:13px\">{} moved to a new parent, {} reordered within their parent. ",
        s.relationships_moved, s.relationships_reordered
    ));
    o.push_str("</p>");
    if !d.namespace_renames.is_empty() {
        o.push_str(&format!(
            "<details><summary><span class=\"t\">Namespaces matched across versions</span><span class=\"c\">{}</span></summary><div class=\"body\"><table class=\"ns\"><thead><tr><th>Old</th><th>New</th></tr></thead><tbody>",
            d.namespace_renames.len()
        ));
        for (a, b) in &d.namespace_renames {
            o.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", esc(a), esc(b)));
        }
        o.push_str("</tbody></table></div></details>");
    }
    // concepts
    o.push_str(&format!(
        "<h2 id=\"added\">Concepts added<small>{}</small></h2>",
        d.concepts_added.len()
    ));
    if d.concepts_added.is_empty() {
        o.push_str("<p class=\"empty\">None.</p>");
    } else {
        concept_rows(&mut o, &d.concepts_added, "add", "+");
    }
    o.push_str(&format!(
        "<h2 id=\"removed\">Concepts removed<small>{}</small></h2>",
        d.concepts_removed.len()
    ));
    if d.concepts_removed.is_empty() {
        o.push_str("<p class=\"empty\">None.</p>");
    } else {
        concept_rows(&mut o, &d.concepts_removed, "del", "−");
    }
    o.push_str(&format!(
        "<h2 id=\"changed\">Concepts changed<small>{}</small></h2>",
        d.concepts_changed.len()
    ));
    if d.concepts_changed.is_empty() {
        o.push_str("<p class=\"empty\">None.</p>");
    } else {
        o.push_str("<table><thead><tr><th></th><th>Concept</th><th>What</th><th>Was</th><th>Now</th></tr></thead><tbody>");
        for c in &d.concepts_changed {
            let key =
                esc(&format!("{} {}", c.name, c.label.as_deref().unwrap_or("")).to_lowercase());
            for (i, f) in c.changes.iter().enumerate() {
                o.push_str(&format!(
                    "<tr class=\"mod\" data-s=\"{key}\"><td class=\"mark chg\">{m}</td><td>{who}</td><td>{f}</td><td>{a}</td><td>{b}</td></tr>",
                    m = if i == 0 { "~" } else { "" },
                    who = if i == 0 {
                        format!("<span class=\"qn\">{}</span><br>{}", esc(&c.name), opt(&c.label))
                    } else {
                        String::new()
                    },
                    f = esc(&f.field),
                    a = f.old.as_deref().map(|x| format!("<span class=\"old\">{}</span>", esc(x))).unwrap_or_else(|| "<span class=\"empty\">—</span>".into()),
                    b = f.new.as_deref().map(|x| format!("<span class=\"new\">{}</span>", esc(x))).unwrap_or_else(|| "<span class=\"empty\">—</span>".into()),
                ));
            }
        }
        o.push_str("</tbody></table>");
    }
    // roles
    o.push_str("<h2 id=\"roles\">Roles</h2>");
    if d.roles_added.is_empty()
        && d.roles_removed.is_empty()
        && d.roles_changed
            .iter()
            .all(|r| r.old_definition == r.definition)
    {
        o.push_str("<p class=\"empty\">No roles added, removed or redefined.</p>");
    } else {
        o.push_str(
            "<table><thead><tr><th></th><th>Role</th><th>Definition</th></tr></thead><tbody>",
        );
        for r in &d.roles_added {
            o.push_str(&format!("<tr class=\"add\" data-s=\"{}\"><td class=\"mark pos\">+</td><td class=\"qn\">{}</td><td>{}</td></tr>", esc(&r.uri.to_lowercase()), esc(&r.uri), opt(&r.definition)));
        }
        for r in &d.roles_removed {
            o.push_str(&format!("<tr class=\"del\" data-s=\"{}\"><td class=\"mark neg\">−</td><td class=\"qn\">{}</td><td>{}</td></tr>", esc(&r.uri.to_lowercase()), esc(&r.uri), opt(&r.definition)));
        }
        for r in d
            .roles_changed
            .iter()
            .filter(|r| r.old_definition != r.definition)
        {
            o.push_str(&format!(
                "<tr class=\"mod\" data-s=\"{}\"><td class=\"mark chg\">~</td><td class=\"qn\">{}</td><td><span class=\"old\">{}</span><br><span class=\"new\">{}</span></td></tr>",
                esc(&r.uri.to_lowercase()),
                esc(&r.uri),
                opt(&r.old_definition),
                opt(&r.definition)
            ));
        }
        o.push_str("</tbody></table>");
    }
    // networks
    o.push_str(&format!(
        "<h2 id=\"networks\">Relationships<small>{} networks with changes</small></h2>",
        d.networks.len()
    ));
    for n in &d.networks {
        let title = n.definition.clone().unwrap_or_else(|| n.role.clone());
        let reordered = n.changed.iter().filter(|c| c.field == "order").count();
        o.push_str(&format!(
            "<details data-s=\"{}\"><summary><span class=\"status {}\">{}</span><span class=\"t\">{}</span><span class=\"c\">{} · <span class=\"pos\">+{}</span> <span class=\"neg\">−{}</span> <span class=\"chg\">~{}</span></span></summary><div class=\"body\"><div class=\"qn\">{}</div>",
            esc(&title.to_lowercase()),
            n.status,
            n.status,
            esc(&title),
            n.kind.name(),
            n.added.len(),
            n.removed.len(),
            n.moved.len() + n.changed.len() - reordered,
            esc(&n.role)
        ));
        o.push_str("<table><thead><tr><th></th><th>From</th><th>To</th><th>Detail</th></tr></thead><tbody>");
        for r in &n.added {
            o.push_str(&format!(
                "<tr class=\"add\" data-s=\"{}\"><td class=\"mark pos\">+</td><td>{}<br><span class=\"qn\">{}</span></td><td>{}<br><span class=\"qn\">{}</span></td><td>{}{}</td></tr>",
                esc(&format!("{} {} {}", r.to, r.to_label.as_deref().unwrap_or(""), r.from).to_lowercase()),
                opt(&r.from_label),
                esc(&r.from),
                opt(&r.to_label),
                esc(&r.to),
                r.weight.map(|w| format!("weight {} ", w)).unwrap_or_default(),
                if r.arcrole != "parent-child" && r.arcrole != "summation-item" { format!("<span class=\"tag\">{}</span>", esc(&r.arcrole)) } else { String::new() }
            ));
        }
        for r in &n.removed {
            o.push_str(&format!(
                "<tr class=\"del\" data-s=\"{}\"><td class=\"mark neg\">−</td><td>{}<br><span class=\"qn\">{}</span></td><td>{}<br><span class=\"qn\">{}</span></td><td>{}{}</td></tr>",
                esc(&format!("{} {} {}", r.to, r.to_label.as_deref().unwrap_or(""), r.from).to_lowercase()),
                opt(&r.from_label),
                esc(&r.from),
                opt(&r.to_label),
                esc(&r.to),
                r.weight.map(|w| format!("weight {} ", w)).unwrap_or_default(),
                if r.arcrole != "parent-child" && r.arcrole != "summation-item" { format!("<span class=\"tag\">{}</span>", esc(&r.arcrole)) } else { String::new() }
            ));
        }
        for m in &n.moved {
            o.push_str(&format!(
                "<tr class=\"mod\" data-s=\"{}\"><td class=\"mark chg\">↷</td><td><span class=\"old\">{}</span><br><span class=\"new\">{}</span></td><td>{}<br><span class=\"qn\">{}</span></td><td>moved to a new parent</td></tr>",
                esc(&format!("{} {}", m.concept, m.label.as_deref().unwrap_or("")).to_lowercase()),
                esc(&m.old_parent),
                esc(&m.new_parent),
                opt(&m.label),
                esc(&m.concept)
            ));
        }
        for c in n.changed.iter().filter(|c| c.field != "order") {
            o.push_str(&format!(
                "<tr class=\"mod\" data-s=\"{}\"><td class=\"mark chg\">~</td><td class=\"qn\">{}</td><td>{}<br><span class=\"qn\">{}</span></td><td>{} <span class=\"old\">{}</span> → <span class=\"new\">{}</span></td></tr>",
                esc(&format!("{} {}", c.to, c.to_label.as_deref().unwrap_or("")).to_lowercase()),
                esc(&c.from),
                opt(&c.to_label),
                esc(&c.to),
                esc(&c.field),
                opt(&c.old),
                opt(&c.new)
            ));
        }
        if reordered > 0 {
            o.push_str(&format!("<tr><td></td><td colspan=\"3\" class=\"empty\">{} relationship(s) reordered within their parent</td></tr>", reordered));
        }
        o.push_str("</tbody></table></div></details>");
    }
    o.push_str("<footer>Generated by Crossfoot (crossfoot taxonomy diff).</footer></main></div>");
    o.push_str(&format!("<script>{}</script></body></html>", SCRIPT));
    o
}
