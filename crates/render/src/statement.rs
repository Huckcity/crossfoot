//! Statements: presentation trees filled with facts. Columns are the distinct periods (and
//! dimension members, when the role's hypercubes allow them) of the facts reported against
//! the statement's concepts; instants sit in the duration column they open or close.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crossfoot_core::{
    arcrole, canonical, ns, Decimal, Decimals, DimValue, Dts, Endpoint, FactId, FactKind, Instance,
    Period, QName,
};

use crate::format;
use crate::tree::{self, Labels, Tree};

#[derive(Clone, Debug)]
pub struct RenderOptions {
    /// Label language (default `en`).
    pub lang: Option<String>,
    /// Keep roles that have no facts.
    pub all_roles: bool,
    /// Drop rows whose subtree has no facts.
    pub prune_empty: bool,
    /// Facts with dimensions other than the column dimension get member rows under their
    /// concept (off in the judge's view, whose rows are exactly the presentation tree).
    pub member_rows: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            lang: None,
            all_roles: false,
            prune_empty: true,
            member_rows: true,
        }
    }
}

impl RenderOptions {
    /// Every role and every row (the judge's view).
    pub fn full() -> Self {
        RenderOptions {
            lang: None,
            all_roles: true,
            prune_empty: false,
            member_rows: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ColumnDim {
    /// Dimension Clark name.
    pub dimension: String,
    /// Member Clark name or typed value.
    pub member: String,
    pub dimension_label: String,
    pub member_label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Column {
    /// Canonical period key (`i:…`, `d:…/…`, `forever`), as in the canonical dump.
    pub period: String,
    /// Human period text, e.g. `31 Mar 2026` or `1 Apr 2025 – 31 Mar 2026`.
    pub period_label: String,
    pub dims: Vec<ColumnDim>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Cell {
    /// Lexical value (`None` when nil).
    pub value: Option<String>,
    /// Display text: grouped digits, negatives in brackets, labels' negation applied.
    pub display: String,
    pub numeric: bool,
    /// The displayed number is negative.
    pub negative: bool,
    pub decimals: Option<String>,
    pub unit: Option<String>,
    pub fact_id: Option<String>,
    /// Other facts for the same cell (duplicates), and whether they disagree.
    pub duplicates: usize,
    pub inconsistent: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Row {
    /// Concept Clark name.
    pub concept: String,
    /// `prefix:local`.
    pub name: String,
    pub label: String,
    pub preferred_label: Option<String>,
    pub depth: usize,
    pub is_abstract: bool,
    pub is_total: bool,
    pub balance: Option<String>,
    /// For member rows: the dimension members of the row's facts (empty for tree rows).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<ColumnDim>,
    pub cells: Vec<Option<Cell>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Statement {
    pub role: String,
    pub definition: String,
    /// Definition without a leading sort code (`[210000] `, `001 - `).
    pub title: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// The single currency/unit of the monetary cells, when there is one (e.g. `GBP`).
    pub unit_note: Option<String>,
}

impl Statement {
    pub fn fact_count(&self) -> usize {
        self.rows
            .iter()
            .map(|r| r.cells.iter().filter(|c| c.is_some()).count())
            .sum()
    }
}

/// `001 - Balance sheet` → `Balance sheet`; `[210000] Statement of…` → `Statement of…`.
pub fn title_of(definition: &str) -> String {
    let d = definition.trim();
    if let Some(rest) = d.strip_prefix('[') {
        if let Some(i) = rest.find(']') {
            return rest[i + 1..].trim().to_string();
        }
    }
    let digits = d.chars().take_while(|c| c.is_ascii_alphanumeric()).count();
    if digits > 0 && d[..digits].chars().any(|c| c.is_ascii_digit()) {
        let rest = d[digits..].trim_start();
        if let Some(r) = rest.strip_prefix("- ").or_else(|| rest.strip_prefix("– ")) {
            return r.trim().to_string();
        }
    }
    d.to_string()
}

fn is_period_start(pref: Option<&str>) -> bool {
    pref.map(|p| p.ends_with("periodStartLabel"))
        .unwrap_or(false)
}
fn is_negated(pref: Option<&str>) -> bool {
    pref.map(|p| p.rsplit('/').next().unwrap_or("").starts_with("negated"))
        .unwrap_or(false)
}
fn is_total_label(pref: Option<&str>) -> bool {
    pref.map(|p| {
        let l = p.rsplit('/').next().unwrap_or("");
        l == "totalLabel" || l == "negatedTotalLabel"
    })
    .unwrap_or(false)
}

/// Dimensions allowed by the hypercubes of a link role (`all` arcs and their consecutive
/// hypercube-dimension arcs); `None` when the role has no `all` relationships.
fn role_dimensions(dts: &Dts, link_role: &str) -> Option<HashSet<QName>> {
    let mut dims = HashSet::new();
    let mut any = false;
    for (id, r) in dts.relationships(arcrole::ALL, Some(link_role)) {
        any = true;
        let Endpoint::Concept(hc) = &r.to else {
            continue;
        };
        let target = dts
            .arc_node(id)
            .attr(ns::XBRLDT, "targetRole")
            .map(|s| s.to_string())
            .unwrap_or_else(|| link_role.to_string());
        for (_, hd) in dts.relationships(arcrole::HYPERCUBE_DIMENSION, Some(&target)) {
            if hd.from == Endpoint::Concept(hc.clone()) {
                if let Endpoint::Concept(d) = &hd.to {
                    dims.insert(d.clone());
                }
            }
        }
    }
    any.then_some(dims)
}

/// Calculation parents (summation-item) per link role.
fn calc_parents(dts: &Dts, link_role: &str) -> HashSet<QName> {
    dts.relationships(arcrole::SUMMATION_ITEM, Some(link_role))
        .filter_map(|(_, r)| match &r.from {
            Endpoint::Concept(q) => Some(q.clone()),
            _ => None,
        })
        .collect()
}

/// Sorted (dimension, member Clark name or typed value) pairs of a context.
type Dims = Vec<(QName, String)>;
/// A fact placed against a statement row: id, context period, dimensions.
type RowFact = (FactId, Period, Dims);

fn dims_of(inst: &Instance, ctx: &crossfoot_core::Context) -> Vec<(QName, String)> {
    let mut v: Vec<(QName, String)> = ctx
        .dims
        .iter()
        .map(|d| match d {
            DimValue::Explicit {
                dimension, member, ..
            } => (dimension.clone(), member.clone().clark()),
            DimValue::Typed {
                dimension, value, ..
            } => (
                dimension.clone(),
                inst.node(*value).string_value().trim().to_string(),
            ),
        })
        .collect();
    v.sort();
    v
}

/// Build the statements of an instance.
pub fn statements_with(dts: &Dts, inst: &Instance, opts: &RenderOptions) -> Vec<Statement> {
    let trees = tree::trees(dts, opts.lang.as_deref());
    let labels = Labels::new(dts, opts.lang.as_deref());
    let mut by_concept: HashMap<&QName, Vec<FactId>> = HashMap::new();
    for (i, f) in inst.facts.iter().enumerate() {
        if f.kind == FactKind::Item {
            by_concept
                .entry(&f.concept)
                .or_default()
                .push(FactId(i as u32));
        }
    }
    let mut out = Vec::new();
    for t in &trees {
        let st = statement(dts, inst, &labels, t, &by_concept, opts);
        if opts.all_roles || st.fact_count() > 0 {
            out.push(st);
        }
    }
    out
}

fn statement(
    dts: &Dts,
    inst: &Instance,
    labels: &Labels<'_>,
    t: &Tree,
    by_concept: &HashMap<&QName, Vec<FactId>>,
    opts: &RenderOptions,
) -> Statement {
    let allowed = role_dimensions(dts, &t.role);
    let mut totals = calc_parents(dts, &t.role);
    if totals.is_empty() {
        totals = dts
            .relationships(arcrole::SUMMATION_ITEM, None)
            .filter_map(|(_, r)| match &r.from {
                Endpoint::Concept(q) => Some(q.clone()),
                _ => None,
            })
            .collect();
    }

    // 1. facts per row, filtered by the role's dimensions
    let mut row_facts: Vec<Vec<RowFact>> = Vec::with_capacity(t.rows.len());
    let mut has_duration = false;
    for r in &t.rows {
        let mut v = Vec::new();
        let is_abstract = dts
            .concept(&r.concept)
            .map(|c| c.is_abstract)
            .unwrap_or(false);
        if !is_abstract {
            for &fid in by_concept
                .get(&r.concept)
                .map(|v| v.as_slice())
                .unwrap_or(&[])
            {
                let f = inst.fact(fid);
                let Some(ctx) = inst.context_of(f) else {
                    continue;
                };
                let d = dims_of(inst, ctx);
                let ok = match &allowed {
                    Some(a) => d.iter().all(|(q, _)| a.contains(q)),
                    None => true,
                };
                if ok {
                    if matches!(ctx.period, Period::Duration { .. }) {
                        has_duration = true;
                    }
                    v.push((fid, ctx.period.clone(), d));
                }
            }
        }
        row_facts.push(v);
    }

    // 2. periods: in a duration-led statement instants sit in the duration column they close
    // (or open, for period-start rows).
    // A statement is instant-led (balance sheet) when most of its facts are instants: then
    // durations sit in the instant column of their end date.
    let (mut n_inst, mut n_dur) = (0usize, 0usize);
    for v in &row_facts {
        for (_, p, _) in v {
            match p {
                Period::Instant(_) => n_inst += 1,
                Period::Duration { .. } => n_dur += 1,
                Period::Forever => {}
            }
        }
    }
    // roll-forward statements (opening balances via periodStartLabel) are duration-led
    let has_start_rows = t
        .rows
        .iter()
        .any(|r| is_period_start(r.preferred_label.as_deref()));
    let instant_led = n_inst > n_dur && !has_start_rows;
    let mut durations: Vec<Period> = Vec::new();
    let mut instants: Vec<Period> = Vec::new();
    if has_duration {
        for v in &row_facts {
            for (_, p, _) in v {
                let list = if matches!(p, Period::Duration { .. }) {
                    &mut durations
                } else {
                    &mut instants
                };
                if !list.contains(p) {
                    list.push(p.clone());
                }
            }
        }
    }
    let col_period = |p: &Period, start_row: bool| -> Period {
        match p {
            Period::Instant(i) if !instant_led => {
                for dp in &durations {
                    if let Period::Duration { start, end } = dp {
                        if (start_row && start.secs == i.secs) || (!start_row && end.secs == i.secs)
                        {
                            return dp.clone();
                        }
                    }
                }
            }
            Period::Duration { end, .. } if instant_led => {
                for ip in &instants {
                    if let Period::Instant(i) = ip {
                        if i.secs == end.secs {
                            return ip.clone();
                        }
                    }
                }
            }
            _ => {}
        }
        p.clone()
    };

    // 3. one column dimension at most: a dimension with few members used across most rows
    // (consolidated/company, equity components). Other dimensions become member rows.
    let rows_with_facts = row_facts.iter().filter(|v| !v.is_empty()).count();
    let mut dim_stats: Vec<(QName, Vec<String>, usize)> = Vec::new();
    for v in &row_facts {
        let mut seen_here: HashSet<&QName> = HashSet::new();
        for (_, _, d) in v {
            for (q, m) in d {
                let idx = match dim_stats.iter().position(|(dq, _, _)| dq == q) {
                    Some(i) => i,
                    None => {
                        dim_stats.push((q.clone(), Vec::new(), 0));
                        dim_stats.len() - 1
                    }
                };
                if !dim_stats[idx].1.contains(m) {
                    dim_stats[idx].1.push(m.clone());
                }
                if seen_here.insert(q) {
                    dim_stats[idx].2 += 1;
                }
            }
        }
    }
    let col_dim: Option<(QName, Vec<String>)> = dim_stats
        .iter()
        .filter(|(_, ms, cov)| ms.len() <= 6 && rows_with_facts > 0 && cov * 2 >= rows_with_facts)
        .max_by(|a, b| a.2.cmp(&b.2).then(b.1.len().cmp(&a.1.len())))
        .map(|(q, ms, _)| (q.clone(), ms.clone()));
    let default_member: Option<QName> = col_dim.as_ref().and_then(|(q, _)| {
        dts.relationships(arcrole::DIMENSION_DEFAULT, None)
            .find_map(|(_, r)| match (&r.from, &r.to) {
                (Endpoint::Concept(f), Endpoint::Concept(t)) if f == q => Some(t.clone()),
                _ => None,
            })
    });
    let member_label = |m: &str| -> String {
        if m.starts_with('{') {
            labels.label(&QName::from_clark(m), None, Some(&t.role))
        } else {
            m.to_string()
        }
    };
    // split dims of a fact into (column member, residual dims)
    let split = |d: &[(QName, String)]| -> (Option<String>, Vec<(QName, String)>) {
        let mut cm = None;
        let mut rest = Vec::new();
        for (q, m) in d {
            if col_dim.as_ref().map(|(cq, _)| cq == q).unwrap_or(false) {
                cm = Some(m.clone());
            } else {
                rest.push((q.clone(), m.clone()));
            }
        }
        (cm, rest)
    };

    // columns
    let mut cols: Vec<(Period, Option<String>)> = Vec::new();
    for (ri, v) in row_facts.iter().enumerate() {
        let start_row = is_period_start(t.rows[ri].preferred_label.as_deref());
        for (_, p, d) in v {
            let (cm, rest) = split(d);
            if !rest.is_empty() && !opts.member_rows {
                continue;
            }
            let key = (col_period(p, start_row), cm);
            if !cols.contains(&key) {
                cols.push(key);
            }
        }
    }
    let end_secs = |p: &Period| match p {
        Period::Instant(i) => i.secs,
        Period::Duration { end, .. } => end.secs,
        Period::Forever => i64::MAX,
    };
    let start_secs = |p: &Period| match p {
        Period::Duration { start, .. } => start.secs,
        Period::Instant(i) => i.secs,
        Period::Forever => i64::MIN,
    };
    let member_rank = |m: &Option<String>| -> usize {
        match (m, &col_dim) {
            (None, _) => 0,
            (Some(m), Some((_, ms))) => 1 + ms.iter().position(|x| x == m).unwrap_or(ms.len()),
            _ => 0,
        }
    };
    cols.sort_by(|(pa, ma), (pb, mb)| {
        end_secs(pb)
            .cmp(&end_secs(pa))
            .then(start_secs(pa).cmp(&start_secs(pb)))
            .then(member_rank(ma).cmp(&member_rank(mb)))
    });
    let columns: Vec<Column> = cols
        .iter()
        .map(|(p, m)| {
            let mut dims = Vec::new();
            if let Some((q, _)) = &col_dim {
                let (member, label) = match (m, &default_member) {
                    (Some(m), _) => (m.clone(), member_label(m)),
                    (None, Some(dm)) => (dm.clark(), labels.label(dm, None, Some(&t.role))),
                    (None, None) => (String::new(), String::new()),
                };
                dims.push(ColumnDim {
                    dimension: q.clark(),
                    member,
                    dimension_label: labels.label(q, None, Some(&t.role)),
                    member_label: label,
                });
            }
            Column {
                period: canonical::period_key(p),
                period_label: format::period_label(p),
                dims,
            }
        })
        .collect();

    // 4. rows and cells (+ member rows for the remaining dimensions)
    let mut units: HashSet<String> = HashSet::new();
    let mut rows: Vec<Row> = Vec::with_capacity(t.rows.len());
    for (ri, tr) in t.rows.iter().enumerate() {
        let c = dts.concept(&tr.concept);
        let pref = tr.preferred_label.as_deref();
        let start_row = is_period_start(pref);
        let negate = is_negated(pref);
        let is_abstract = c.map(|c| c.is_abstract).unwrap_or(false);
        let mut main: Vec<Option<Cell>> = vec![None; columns.len()];
        let mut subs: Vec<(Dims, Vec<Option<Cell>>)> = Vec::new();
        for (fid, p, d) in &row_facts[ri] {
            let (cm, rest) = split(d);
            let key = (col_period(p, start_row), cm);
            let Some(ci) = cols.iter().position(|k| *k == key) else {
                continue;
            };
            let f = inst.fact(*fid);
            let cells = if rest.is_empty() {
                &mut main
            } else if opts.member_rows {
                match subs.iter().position(|(k, _)| *k == rest) {
                    Some(i) => &mut subs[i].1,
                    None => {
                        subs.push((rest.clone(), vec![None; columns.len()]));
                        &mut subs.last_mut().expect("pushed").1
                    }
                }
            } else {
                continue;
            };
            match &mut cells[ci] {
                Some(cell) => {
                    cell.duplicates += 1;
                    if cell.value != (if f.is_nil { None } else { f.value.clone() }) {
                        cell.inconsistent = true;
                    }
                }
                slot @ None => {
                    let cell = make_cell(inst, c, f, negate);
                    if cell.numeric && c.map(|c| c.is_monetary).unwrap_or(false) {
                        if let Some(u) = &cell.unit {
                            units.insert(u.clone());
                        }
                    }
                    *slot = Some(cell);
                }
            }
        }
        let name = labels.qname_text(&tr.concept);
        rows.push(Row {
            concept: tr.concept.clark(),
            name: name.clone(),
            label: tr.label.clone(),
            preferred_label: tr.preferred_label.clone(),
            depth: tr.depth,
            is_abstract,
            // a calculation parent reads as a total when it closes its block (no presentation
            // children below it)
            is_total: is_total_label(pref)
                || (totals.contains(&tr.concept)
                    && !is_abstract
                    && t.rows
                        .get(ri + 1)
                        .map(|n| n.depth <= tr.depth)
                        .unwrap_or(true)),
            balance: c
                .and_then(|c| c.balance)
                .map(|b| format!("{:?}", b).to_ascii_lowercase()),
            members: Vec::new(),
            cells: main,
        });
        for (rest, cells) in subs {
            let members: Vec<ColumnDim> = rest
                .iter()
                .map(|(q, m)| ColumnDim {
                    dimension: q.clark(),
                    member: m.clone(),
                    dimension_label: labels.label(q, None, Some(&t.role)),
                    member_label: member_label(m),
                })
                .collect();
            rows.push(Row {
                concept: tr.concept.clark(),
                name: name.clone(),
                label: members
                    .iter()
                    .map(|m| m.member_label.as_str())
                    .collect::<Vec<_>>()
                    .join(" · "),
                preferred_label: tr.preferred_label.clone(),
                depth: tr.depth + 1,
                is_abstract: false,
                is_total: false,
                balance: c
                    .and_then(|c| c.balance)
                    .map(|b| format!("{:?}", b).to_ascii_lowercase()),
                members,
                cells,
            });
        }
    }

    if opts.prune_empty {
        rows = prune(rows);
    }
    // drop columns left empty by pruning
    let used: Vec<bool> = (0..columns.len())
        .map(|ci| rows.iter().any(|r| r.cells[ci].is_some()))
        .collect();
    let columns: Vec<Column> = columns
        .into_iter()
        .zip(used.iter())
        .filter(|(_, u)| **u)
        .map(|(c, _)| c)
        .collect();
    for r in &mut rows {
        let cells = std::mem::take(&mut r.cells);
        r.cells = cells
            .into_iter()
            .zip(used.iter())
            .filter(|(_, u)| **u)
            .map(|(c, _)| c)
            .collect();
    }
    let unit_note = if units.len() == 1 {
        units.into_iter().next()
    } else {
        None
    };
    Statement {
        role: t.role.clone(),
        definition: t.definition.clone(),
        title: title_of(&t.definition),
        columns,
        rows,
        unit_note,
    }
}

fn make_cell(
    inst: &Instance,
    c: Option<&crossfoot_core::Concept>,
    f: &crossfoot_core::Fact,
    negate: bool,
) -> Cell {
    let unit = inst.unit_of(f).map(|u| {
        let n: Vec<String> = u.numerator.iter().map(|q| q.local.to_string()).collect();
        let d: Vec<String> = u.denominator.iter().map(|q| q.local.to_string()).collect();
        if d.is_empty() {
            n.join("*")
        } else {
            format!("{}/{}", n.join("*"), d.join("*"))
        }
    });
    let numeric = c.map(|c| c.is_numeric).unwrap_or(f.unit.is_some());
    let (display, negative) = if f.is_nil {
        ("—".to_string(), false)
    } else if numeric {
        format::number(f.value.as_deref().unwrap_or(""), f.decimals, negate)
    } else {
        (format::text(f.value.as_deref().unwrap_or("")), false)
    };
    Cell {
        value: if f.is_nil { None } else { f.value.clone() },
        display,
        numeric,
        negative,
        decimals: f.decimals.map(|d| match d {
            Decimals::Inf => "INF".to_string(),
            Decimals::N(n) => n.to_string(),
        }),
        unit,
        fact_id: f.id.as_ref().map(|s| s.to_string()),
        duplicates: 0,
        inconsistent: false,
    }
}

/// Keep rows that have a cell, and the ancestors of such rows.
fn prune(rows: Vec<Row>) -> Vec<Row> {
    let n = rows.len();
    let mut keep = vec![false; n];
    for i in 0..n {
        if rows[i].cells.iter().any(|c| c.is_some()) {
            keep[i] = true;
            // ancestors: nearest preceding rows with smaller depth
            let mut d = rows[i].depth;
            let mut j = i;
            while j > 0 && d > 0 {
                j -= 1;
                if rows[j].depth < d {
                    keep[j] = true;
                    d = rows[j].depth;
                }
            }
        }
    }
    rows.into_iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(r, _)| r)
        .collect()
}

/// Exact decimal parse helper for formatting.
pub(crate) fn parse_decimal(v: &str) -> Option<Decimal> {
    Decimal::parse(v.trim()).or_else(|| Decimal::parse_sci(v.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(depth: usize, has: bool) -> Row {
        let cell = Cell {
            value: Some("1".into()),
            display: "1".into(),
            numeric: true,
            negative: false,
            decimals: None,
            unit: None,
            fact_id: None,
            duplicates: 0,
            inconsistent: false,
        };
        Row {
            concept: String::new(),
            name: String::new(),
            label: format!("d{}", depth),
            preferred_label: None,
            depth,
            is_abstract: !has,
            is_total: false,
            balance: None,
            members: Vec::new(),
            cells: if has { vec![Some(cell)] } else { vec![None] },
        }
    }

    #[test]
    fn titles() {
        assert_eq!(title_of("001 - Balance sheet"), "Balance sheet");
        assert_eq!(
            title_of("[210000] Statement of financial position"),
            "Statement of financial position"
        );
        assert_eq!(title_of("Notes"), "Notes");
    }

    #[test]
    fn pruning_keeps_ancestors() {
        let rows = vec![
            row(0, false),
            row(1, false),
            row(2, true),
            row(1, false),
            row(2, false),
            row(0, false),
        ];
        let kept: Vec<String> = prune(rows).into_iter().map(|r| r.label).collect();
        assert_eq!(kept, vec!["d0", "d1", "d2"]);
    }
}
