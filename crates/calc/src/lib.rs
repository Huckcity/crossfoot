//! crossfoot-calc: summation-item consistency under XBRL 2.1 (calc 1.0) and Calculations 1.1
//! (round-to-nearest and truncation modes), with duplicate-fact handling.
//!
//! Contract (frozen): `CalcMode`, `validate`.

use std::collections::{HashMap, HashSet};

use crossfoot_core::xsd::XS;
use crossfoot_core::{
    arcrole, Decimal, Decimals, Diagnostic, Dts, Endpoint, Fact, FactId, FactKind, Instance, QName,
};
use crossfoot_instance::equal::{context_key, unit_key};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CalcMode {
    /// XBRL 2.1 §5.2.5.2 (inferred precision, duplicates excluded).
    Xbrl21,
    /// Calculations 1.1, round-to-nearest.
    Calc11Round,
    /// Calculations 1.1, truncation.
    Calc11Truncate,
}

/// Calculations 1.1 summation-item arcrole.
pub const SUMMATION_ITEM_11: &str = "https://xbrl.org/2023/arcrole/summation-item";

/// Decimals inferred from a fact's decimals/precision (§4.6.6). `None` = cannot be determined
/// (precision 0); `Some(None)` = infinite.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Inferred {
    Inf,
    D(i64),
    Unknown,
}

/// Parse a numeric fact value (xs:decimal or float/double lexical forms without INF/NaN).
pub fn parse_value(v: &str) -> Option<Decimal> {
    let t = v.trim();
    Decimal::parse_sci(t)
}

/// Inferred decimals of a value with the given decimals/precision.
pub fn inferred_decimals(
    v: &Decimal,
    decimals: Option<Decimals>,
    precision: Option<Decimals>,
) -> Inferred {
    if matches!(decimals, Some(Decimals::Inf)) || matches!(precision, Some(Decimals::Inf)) {
        return Inferred::Inf;
    }
    if let Some(Decimals::N(p)) = precision {
        if p == 0 {
            return Inferred::Unknown;
        }
        return match v.magnitude() {
            None => Inferred::Inf,
            Some(m) => Inferred::D(p as i64 - m - 1),
        };
    }
    if let Some(Decimals::N(d)) = decimals {
        return Inferred::D(d as i64);
    }
    Inferred::Unknown
}

/// XBRL 2.1 rounding of `v` with a fact's decimals/precision (§4.6.7 as applied in §5.2.5.2):
/// decimals round half-to-even; precision is converted to decimals from the magnitude of
/// `basis` (the fact's own value); precision 0 yields `None` (no value can be inferred).
pub fn round_xbrl21(
    v: &Decimal,
    basis: &Decimal,
    decimals: Option<Decimals>,
    precision: Option<Decimals>,
) -> Option<Decimal> {
    if matches!(decimals, Some(Decimals::Inf)) || matches!(precision, Some(Decimals::Inf)) {
        return Some(v.clone());
    }
    if let Some(Decimals::N(p)) = precision {
        if p == 0 {
            return None;
        }
        if v.is_zero() {
            return Some(Decimal::zero());
        }
        let m = basis.magnitude().or_else(|| v.magnitude()).unwrap_or(0);
        let d = p as i64 - m - 1;
        return Some(v.round_half_even(d));
    }
    if let Some(Decimals::N(d)) = decimals {
        return Some(v.round_half_even(d as i64));
    }
    Some(v.clone())
}

/// An interval of values [a, b] with inclusive flags (Calculations 1.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Interval {
    pub a: Decimal,
    pub b: Decimal,
    pub incl_a: bool,
    pub incl_b: bool,
}

/// The interval of true values a reported value with inferred decimals stands for.
pub fn range_value(v: &Decimal, d: Inferred, truncate: bool) -> Interval {
    let d = match d {
        Inferred::D(d) => d,
        _ => {
            return Interval {
                a: v.clone(),
                b: v.clone(),
                incl_a: true,
                incl_b: true,
            }
        }
    };
    let dd = Decimal::from_i64(1).scale_pow10(-d);
    if !truncate {
        let half = dd.mul(&Decimal::parse("0.5").unwrap());
        return Interval {
            a: v.sub(&half),
            b: v.add(&half),
            incl_a: true,
            incl_b: true,
        };
    }
    if v.is_zero() {
        Interval {
            a: dd.neg(),
            b: dd,
            incl_a: false,
            incl_b: false,
        }
    } else if v.is_negative() {
        Interval {
            a: v.sub(&dd),
            b: v.clone(),
            incl_a: false,
            incl_b: true,
        }
    } else {
        Interval {
            a: v.clone(),
            b: v.add(&dd),
            incl_a: true,
            incl_b: false,
        }
    }
}

/// Does `v` have non-zero digits beyond `d` decimal places?
pub fn has_insignificant_digits(v: &Decimal, d: Inferred) -> bool {
    match d {
        Inferred::D(d) => v.truncate(d) != *v,
        _ => false,
    }
}

fn empty(a: &Decimal, b: &Decimal, ia: bool, ib: bool) -> bool {
    (a == b && !(ia && ib)) || a > b
}

enum FactSet {
    Nil,
    Inconsistent(&'static str),
    Range(Interval),
}

/// Calculations 1.1 consistent value interval of a set of duplicate facts.
fn fact_set_interval(facts: &[&Fact], truncate: bool) -> FactSet {
    if facts.iter().any(|f| f.is_nil) {
        return if facts.iter().all(|f| f.is_nil) {
            FactSet::Nil
        } else {
            FactSet::Inconsistent("dup")
        };
    }
    let mut a: Option<Decimal> = None;
    let mut b: Option<Decimal> = None;
    let (mut ia, mut ib) = (false, false);
    let mut by_d: HashMap<Inferred, Decimal> = HashMap::new();
    let mut inconsistent = false;
    let mut excess = false;
    for f in facts {
        let Some(v) = f.value.as_deref().and_then(parse_value) else {
            if facts.len() > 1 {
                inconsistent = true;
            }
            continue;
        };
        let d = inferred_decimals(&v, f.decimals, f.precision);
        if has_insignificant_digits(&v, d) {
            excess = true;
            continue;
        }
        if let Some(prev) = by_d.get(&d) {
            if *prev != v {
                inconsistent = true;
            }
            continue;
        }
        by_d.insert(d, v.clone());
        let r = range_value(&v, d, truncate);
        if a.as_ref().map(|x| r.a >= *x).unwrap_or(true) {
            a = Some(r.a.clone());
            ia |= r.incl_a;
        }
        if b.as_ref().map(|x| r.b <= *x).unwrap_or(true) {
            b = Some(r.b.clone());
            ib |= r.incl_b;
        }
    }
    if excess {
        return FactSet::Inconsistent("excess");
    }
    let (Some(a), Some(b)) = (a, b) else {
        return FactSet::Inconsistent("dup");
    };
    if inconsistent || empty(&a, &b, ia, ib) {
        return FactSet::Inconsistent("dup");
    }
    FactSet::Range(Interval {
        a,
        b,
        incl_a: ia,
        incl_b: ib,
    })
}

fn is_decimal_concept(dts: &Dts, q: &QName) -> bool {
    let Some(c) = dts.concept(q) else {
        return false;
    };
    let Some(t) = &c.type_name else { return false };
    dts.schemas.derives_from(t, &QName::new(XS, "decimal"))
}

/// Bind key: (ancestor tuple or root, context key, unit key).
type BindKey = (Option<FactId>, u32, u32);

struct Binding<'a> {
    /// (concept, bind key) -> item facts bound at that ancestor level
    items: HashMap<(&'a QName, BindKey), Vec<FactId>>,
    item_keys: HashMap<&'a QName, HashSet<BindKey>>,
    /// (concept, bind key at the immediate parent) -> facts
    sums: HashMap<(&'a QName, BindKey), Vec<FactId>>,
    sum_keys: HashMap<&'a QName, HashSet<BindKey>>,
    duplicated: HashSet<FactId>,
}

fn bind<'a>(dts: &Dts, inst: &'a Instance, tuples: bool) -> Binding<'a> {
    let mut ctx_ids: HashMap<String, u32> = HashMap::new();
    let mut ctx_of: HashMap<&str, u32> = HashMap::new();
    for (id, c) in &inst.contexts {
        let k = context_key(dts, inst, c);
        let n = ctx_ids.len() as u32;
        let v = *ctx_ids.entry(k).or_insert(n);
        ctx_of.insert(id, v);
    }
    let mut unit_ids: HashMap<String, u32> = HashMap::new();
    let mut unit_of: HashMap<&str, u32> = HashMap::new();
    for (id, u) in &inst.units {
        let k = unit_key(u);
        let n = unit_ids.len() as u32;
        let v = *unit_ids.entry(k).or_insert(n);
        unit_of.insert(id, v);
    }
    let mut b = Binding {
        items: HashMap::new(),
        item_keys: HashMap::new(),
        sums: HashMap::new(),
        sum_keys: HashMap::new(),
        duplicated: HashSet::new(),
    };
    let mut first: HashMap<(&QName, BindKey), FactId> = HashMap::new();
    for (i, f) in inst.facts.iter().enumerate() {
        let id = FactId(i as u32);
        if f.kind != FactKind::Item {
            continue;
        }
        let Some(c) = dts.concept(&f.concept) else {
            continue;
        };
        if !c.is_numeric || c.is_fraction {
            continue;
        }
        if !f.is_nil && f.value.as_deref().and_then(parse_value).is_none() {
            continue;
        }
        // ancestors: the chain of enclosing tuples, then the root; nil tuples break binding
        let mut chain: Vec<Option<FactId>> = Vec::new();
        let mut p = f.parent;
        let mut ok = true;
        while let Some(t) = p {
            if inst.fact(t).is_nil {
                ok = false;
            }
            chain.push(Some(t));
            p = inst.fact(t).parent;
        }
        chain.push(None);
        if !ok {
            continue;
        }
        if !tuples && f.parent.is_some() {
            continue;
        }
        let (Some(cid), Some(uid)) = (
            f.context.as_deref().and_then(|c| ctx_of.get(c)),
            f.unit.as_deref().and_then(|u| unit_of.get(u)),
        ) else {
            continue;
        };
        for anc in &chain {
            let k: BindKey = (*anc, *cid, *uid);
            b.items.entry((&f.concept, k)).or_default().push(id);
            b.item_keys.entry(&f.concept).or_default().insert(k);
        }
        let k: BindKey = (f.parent, *cid, *uid);
        b.sums.entry((&f.concept, k)).or_default().push(id);
        b.sum_keys.entry(&f.concept).or_default().insert(k);
        if !f.is_nil {
            match first.get(&(&f.concept, k)) {
                Some(&other) => {
                    b.duplicated.insert(other);
                    b.duplicated.insert(id);
                }
                None => {
                    first.insert((&f.concept, k), id);
                }
            }
        }
    }
    b
}

fn fact_loc(inst: &Instance, f: &Fact) -> Option<crossfoot_core::Location> {
    f.node
        .filter(|fr| (fr.doc as usize) < inst.docs.len())
        .map(|fr| crossfoot_core::Location::of(inst.node(fr)))
}

pub fn validate(dts: &Dts, inst: &Instance, mode: CalcMode) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let calc11 = mode != CalcMode::Xbrl21;
    let truncate = mode == CalcMode::Calc11Truncate;
    let arcroles: &[&str] = if calc11 {
        &[arcrole::SUMMATION_ITEM, SUMMATION_ITEM_11]
    } else {
        &[arcrole::SUMMATION_ITEM]
    };
    let has_networks = dts.networks.keys().any(|k| arcroles.contains(&&*k.arcrole));
    if !has_networks {
        return out;
    }
    if !calc11 && inst.facts.is_empty() {
        return out;
    }
    let b = bind(dts, inst, !calc11);
    for (key, rels) in &dts.networks {
        if !arcroles.contains(&&*key.arcrole) {
            continue;
        }
        // group by summation concept, keeping relationship order
        let mut groups: Vec<(&QName, Vec<(&QName, Decimal)>)> = Vec::new();
        for &rid in rels {
            let r = dts.rel(rid);
            let (Endpoint::Concept(s), Endpoint::Concept(it)) = (&r.from, &r.to) else {
                continue;
            };
            let w = r.weight.clone().unwrap_or_else(|| Decimal::from_i64(1));
            match groups.iter_mut().find(|(g, _)| *g == s) {
                Some((_, v)) => v.push((it, w)),
                None => groups.push((s, vec![(it, w)])),
            }
        }
        for (sum, items) in groups {
            if calc11 {
                let mut seen: HashSet<&QName> = HashSet::new();
                for (it, _) in &items {
                    if !seen.insert(*it) {
                        out.push(Diagnostic::error("calc11e:duplicateCalculationRelationships", format!("duplicate summation-item relationships from {} to {} in link role {}", sum.lexical(), it.lexical(), key.link_role)));
                    }
                    if !is_decimal_concept(dts, sum) || !is_decimal_concept(dts, it) {
                        out.push(Diagnostic::error("calc11e:nonDecimalItemNode", format!("calculation 1.1 relationship from {} to {} must be between decimal concepts", sum.lexical(), it.lexical())));
                    }
                }
            }
            let Some(sum_keys) = b.sum_keys.get(sum) else {
                continue;
            };
            let mut bound: Vec<BindKey> = Vec::new();
            for (it, _) in &items {
                if let Some(ik) = b.item_keys.get(it) {
                    for k in sum_keys.intersection(ik) {
                        if !bound.contains(k) {
                            bound.push(*k);
                        }
                    }
                }
            }
            bound.sort();
            for k in bound {
                let sum_facts: Vec<FactId> = b.sums.get(&(sum, k)).cloned().unwrap_or_default();
                if sum_facts.is_empty() {
                    continue;
                }
                if !calc11 {
                    // XBRL 2.1
                    let mut total: Option<Decimal> = Some(Decimal::zero());
                    let mut any = false;
                    let mut dup = false;
                    for (it, w) in &items {
                        for &fid in b.items.get(&(*it, k)).map(|v| v.as_slice()).unwrap_or(&[]) {
                            let f = inst.fact(fid);
                            if f.is_nil {
                                continue;
                            }
                            if b.duplicated.contains(&fid) {
                                dup = true;
                                continue;
                            }
                            let v = parse_value(f.value.as_deref().unwrap_or(""))
                                .unwrap_or_else(Decimal::zero);
                            let r = round_xbrl21(&v, &v, f.decimals, f.precision);
                            total = match (total, r) {
                                (Some(t), Some(r)) => Some(t.add(&r.mul(w))),
                                _ => None,
                            };
                            any = true;
                        }
                    }
                    if !any || dup {
                        continue;
                    }
                    let non_nil: Vec<FactId> = sum_facts
                        .iter()
                        .copied()
                        .filter(|&f| !inst.fact(f).is_nil)
                        .collect();
                    if sum_facts.len() > 1 {
                        continue; // duplicated summation items do not bind
                    }
                    for fid in non_nil {
                        if b.duplicated.contains(&fid) {
                            continue;
                        }
                        let f = inst.fact(fid);
                        let v = parse_value(f.value.as_deref().unwrap_or(""))
                            .unwrap_or_else(Decimal::zero);
                        let rs = round_xbrl21(&v, &v, f.decimals, f.precision);
                        let ri = total
                            .as_ref()
                            .and_then(|t| round_xbrl21(t, &v, f.decimals, f.precision));
                        let consistent = matches!((&rs, &ri), (Some(a), Some(b)) if a == b);
                        if !consistent {
                            out.push(
                                Diagnostic::inconsistency(
                                    "xbrl.5.2.5.2:calcInconsistency",
                                    format!(
                                        "calculation inconsistent from {} in link role {}: reported sum {} computed sum {} context {}",
                                        sum.lexical(),
                                        key.link_role,
                                        rs.map(|d| d.canonical()).unwrap_or_else(|| "NaN".into()),
                                        ri.map(|d| d.canonical()).unwrap_or_else(|| "NaN".into()),
                                        f.context.as_deref().unwrap_or("")
                                    ),
                                )
                                .at_loc(fact_loc(inst, f)),
                            );
                        }
                    }
                } else {
                    // Calculations 1.1
                    let mut x = Interval {
                        a: Decimal::zero(),
                        b: Decimal::zero(),
                        incl_a: true,
                        incl_b: true,
                    };
                    let mut blocked = false;
                    let mut any = false;
                    for (it, w) in &items {
                        let fs: Vec<&Fact> = b
                            .items
                            .get(&(*it, k))
                            .map(|v| v.iter().map(|&f| inst.fact(f)).collect())
                            .unwrap_or_default();
                        if fs.is_empty() {
                            continue;
                        }
                        match fact_set_interval(&fs, truncate) {
                            FactSet::Nil => {}
                            FactSet::Inconsistent(why) => {
                                out.push(set_diag(why, truncate, it, inst, fs[0]));
                                blocked = true;
                            }
                            FactSet::Range(r) => {
                                let (mut y1, mut y2) = (r.a.mul(w), r.b.mul(w));
                                let (mut i1, mut i2) = (r.incl_a, r.incl_b);
                                if y2 < y1 {
                                    std::mem::swap(&mut y1, &mut y2);
                                    std::mem::swap(&mut i1, &mut i2);
                                }
                                x = Interval {
                                    a: x.a.add(&y1),
                                    b: x.b.add(&y2),
                                    incl_a: x.incl_a && i1,
                                    incl_b: x.incl_b && i2,
                                };
                                any = true;
                            }
                        }
                    }
                    let sfs: Vec<&Fact> = sum_facts.iter().map(|&f| inst.fact(f)).collect();
                    match fact_set_interval(&sfs, truncate) {
                        FactSet::Nil => {}
                        FactSet::Inconsistent(why) => {
                            out.push(set_diag(why, truncate, sum, inst, sfs[0]))
                        }
                        FactSet::Range(s) => {
                            if !blocked && any {
                                let a = if s.a > x.a { s.a.clone() } else { x.a.clone() };
                                let bb = if s.b < x.b { s.b.clone() } else { x.b.clone() };
                                let ia = s.incl_a | x.incl_a;
                                let ib = s.incl_b | x.incl_b;
                                if empty(&a, &bb, ia, ib) {
                                    let code = if truncate {
                                        "calc11e:inconsistentCalculationUsingTruncation"
                                    } else {
                                        "calc11e:inconsistentCalculationUsingRounding"
                                    };
                                    out.push(
                                        Diagnostic::inconsistency(code, format!("calculation inconsistent from {} in link role {}: reported sum {} computed sum {}", sum.lexical(), key.link_role, fmt_iv(&s), fmt_iv(&x)))
                                            .at_loc(fact_loc(inst, sfs[0])),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

fn set_diag(why: &str, truncate: bool, c: &QName, inst: &Instance, f: &Fact) -> Diagnostic {
    if why == "excess" {
        Diagnostic::inconsistency(
            "calc11e:excessDigits",
            format!(
                "calculation check stopped for excess digits in values of {}",
                c.lexical()
            ),
        )
        .at_loc(fact_loc(inst, f))
    } else {
        let code = if truncate {
            "calc11e:disallowedDuplicateFactsUsingTruncation"
        } else {
            "oime:disallowedDuplicateFacts"
        };
        Diagnostic::inconsistency(
            code,
            format!(
                "calculation check stopped for inconsistent duplicate facts of {}",
                c.lexical()
            ),
        )
        .at_loc(fact_loc(inst, f))
    }
}

fn fmt_iv(i: &Interval) -> String {
    format!(
        "{}{}, {}{}",
        if i.incl_a { "[" } else { "(" },
        i.a,
        i.b,
        if i.incl_b { "]" } else { ")" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        Decimal::parse(s).unwrap()
    }

    #[test]
    fn xbrl21_rounding() {
        // decimals: half to even
        assert_eq!(
            round_xbrl21(&d("-26.5"), &d("-26.5"), Some(Decimals::N(0)), None),
            Some(d("-26"))
        );
        assert_eq!(
            round_xbrl21(&d("2.5"), &d("2.5"), Some(Decimals::N(0)), None),
            Some(d("2"))
        );
        assert_eq!(
            round_xbrl21(&d("12345"), &d("12345"), Some(Decimals::N(-2)), None),
            Some(d("12300"))
        );
        // precision: magnitude of the basis value
        assert_eq!(
            round_xbrl21(&d("123.456"), &d("123.456"), None, Some(Decimals::N(4))),
            Some(d("123.5"))
        );
        assert_eq!(
            round_xbrl21(&d("0.00123"), &d("0.00123"), None, Some(Decimals::N(2))),
            Some(d("0.0012"))
        );
        // precision zero: nothing can be inferred
        assert_eq!(
            round_xbrl21(&d("0.8"), &d("0.8"), None, Some(Decimals::N(0))),
            None
        );
        assert_eq!(
            round_xbrl21(&d("7"), &d("7"), Some(Decimals::Inf), None),
            Some(d("7"))
        );
    }

    #[test]
    fn inferred() {
        assert_eq!(
            inferred_decimals(&d("123.456"), None, Some(Decimals::N(4))),
            Inferred::D(1)
        );
        assert_eq!(
            inferred_decimals(&d("1000"), Some(Decimals::N(-3)), None),
            Inferred::D(-3)
        );
        assert_eq!(
            inferred_decimals(&d("5"), None, Some(Decimals::N(0))),
            Inferred::Unknown
        );
    }

    #[test]
    fn calc11_intervals() {
        let r = range_value(&d("10"), Inferred::D(0), false);
        assert_eq!(
            (r.a, r.b, r.incl_a, r.incl_b),
            (d("9.5"), d("10.5"), true, true)
        );
        let t = range_value(&d("10"), Inferred::D(0), true);
        assert_eq!(
            (t.a, t.b, t.incl_a, t.incl_b),
            (d("10"), d("11"), true, false)
        );
        let n = range_value(&d("-10"), Inferred::D(-1), true);
        assert_eq!(
            (n.a, n.b, n.incl_a, n.incl_b),
            (d("-20"), d("-10"), false, true)
        );
        assert!(has_insignificant_digits(&d("10.5"), Inferred::D(0)));
        assert!(!has_insignificant_digits(&d("1200"), Inferred::D(-2)));
        assert!(empty(&d("1"), &d("1"), true, false));
        assert!(!empty(&d("1"), &d("1"), true, true));
    }
}
