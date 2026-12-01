//! Formula evaluation timing.
//!
//! `formula_perf gen <dir> <facts>` writes a synthetic filing (schema, formula linkbase with
//! ESEF-style assertions, instance with about `<facts>` facts over many contexts).
//! `formula_perf run <instance> [cache dirs...]` loads it and times `crossfoot_formula::run`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("gen") => gen(&PathBuf::from(&args[2]), args[3].parse().unwrap()),
        Some("run") => run(&args[2], &args[3..]),
        _ => eprintln!("usage: formula_perf gen <dir> <facts> | run <instance> [cache...]"),
    }
}

fn run(entry: &str, cache: &[String]) {
    let cache: Vec<PathBuf> = cache.iter().map(PathBuf::from).collect();
    let engine = crossfoot::Engine::new(std::sync::Arc::new(crossfoot::default_resolver(&cache)));
    let t0 = Instant::now();
    let path = std::fs::canonicalize(entry).unwrap();
    let loaded = engine.load(&[crossfoot_core::resolve::path_to_uri(&path)]);
    let load = t0.elapsed();
    let Some(inst) = loaded.instances.first() else {
        eprintln!("no instance loaded");
        return;
    };
    let t1 = Instant::now();
    let res = crossfoot_formula::run(&loaded.dts, inst, &Default::default());
    let eval = t1.elapsed();
    let (s, n): (usize, usize) = res
        .assertions
        .iter()
        .fold((0, 0), |a, r| (a.0 + r.satisfied, a.1 + r.not_satisfied));
    println!(
        "facts={} contexts={} load={:.2}s formula={:.3}s assertions={} satisfied={} unsatisfied={} diags={}",
        inst.facts.len(),
        inst.contexts.len(),
        load.as_secs_f64(),
        eval.as_secs_f64(),
        res.assertions.len(),
        s,
        n,
        res.diags.len()
    );
    for d in res.diags.iter().take(5) {
        println!("  {}", d);
    }
}

const FILLERS: usize = 200;

fn gen(dir: &PathBuf, facts: usize) {
    std::fs::create_dir_all(dir).unwrap();
    // schema
    let mut xsd = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
  xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
  xmlns:xbrldt="http://xbrl.org/2005/xbrldt"
  xmlns:p="http://example.com/perf" targetNamespace="http://example.com/perf" elementFormDefault="qualified">
  <xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
  <xs:import namespace="http://xbrl.org/2005/xbrldt" schemaLocation="http://www.xbrl.org/2005/xbrldt-2005.xsd"/>
  <xs:annotation><xs:appinfo>
    <link:linkbaseRef xlink:type="simple" xlink:href="perf-formula.xml" xlink:arcrole="http://www.w3.org/1999/xlink/properties/linkbase"/>
  </xs:appinfo></xs:annotation>
  <xs:element name="Segment" id="p_Segment" type="xbrli:stringItemType" substitutionGroup="xbrldt:dimensionItem" abstract="true" xbrli:periodType="duration" nillable="true"/>
  <xs:element name="SegmentDomain" id="p_SegmentDomain" type="xbrli:stringItemType" substitutionGroup="xbrli:item" abstract="true" xbrli:periodType="duration" nillable="true"/>
"#,
    );
    for c in ["Assets", "Liabilities", "Equity"] {
        writeln!(xsd, r#"  <xs:element name="{c}" id="p_{c}" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant" xbrli:balance="debit" nillable="true"/>"#).unwrap();
    }
    for c in ["Revenue", "Profit"] {
        writeln!(xsd, r#"  <xs:element name="{c}" id="p_{c}" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration" xbrli:balance="credit" nillable="true"/>"#).unwrap();
    }
    for i in 0..FILLERS {
        writeln!(xsd, r#"  <xs:element name="F{i}" id="p_F{i}" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration" nillable="true"/>"#).unwrap();
    }
    for i in 0..40 {
        writeln!(xsd, r#"  <xs:element name="M{i}" id="p_M{i}" type="xbrli:stringItemType" substitutionGroup="xbrli:item" abstract="true" xbrli:periodType="duration" nillable="true"/>"#).unwrap();
    }
    xsd.push_str("</xs:schema>\n");
    std::fs::write(dir.join("perf.xsd"), xsd).unwrap();

    // formula linkbase: ESEF-like assertions
    let concept_filter = |label: &str, c: &str| {
        format!(
            r#"    <cf:conceptName xlink:type="resource" xlink:label="{label}"><cf:concept><cf:qname>p:{c}</cf:qname></cf:concept></cf:conceptName>
"#
        )
    };
    let mut fl = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<link:linkbase xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
  xmlns:generic="http://xbrl.org/2008/generic" xmlns:variable="http://xbrl.org/2008/variable"
  xmlns:va="http://xbrl.org/2008/assertion/value" xmlns:ea="http://xbrl.org/2008/assertion/existence"
  xmlns:cf="http://xbrl.org/2008/filter/concept" xmlns:p="http://example.com/perf"
  xmlns:xfi="http://www.xbrl.org/2008/function/instance">
  <link:arcroleRef arcroleURI="http://xbrl.org/arcrole/2008/variable-set" xlink:type="simple" xlink:href="http://www.xbrl.org/2008/variable.xsd#variable-set"/>
  <link:arcroleRef arcroleURI="http://xbrl.org/arcrole/2008/variable-filter" xlink:type="simple" xlink:href="http://www.xbrl.org/2008/variable.xsd#variable-filter"/>
  <link:roleRef roleURI="http://www.xbrl.org/2008/role/link" xlink:type="simple" xlink:href="http://www.xbrl.org/2008/generic-link.xsd#standard-link-role"/>
  <generic:link xlink:type="extended" xlink:role="http://www.xbrl.org/2008/role/link">
    <!-- balance sheet: Assets = Liabilities + Equity, matched by implicit filtering -->
    <va:valueAssertion xlink:type="resource" xlink:label="bs" id="bs" aspectModel="dimensional" implicitFiltering="true" test="$a eq $l + $e"/>
    <variable:factVariable xlink:type="resource" xlink:label="va" bindAsSequence="false"/>
    <variable:factVariable xlink:type="resource" xlink:label="vl" bindAsSequence="false"/>
    <variable:factVariable xlink:type="resource" xlink:label="ve" bindAsSequence="false"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="bs" xlink:to="va" name="a"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="bs" xlink:to="vl" name="l"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="bs" xlink:to="ve" name="e"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="va" xlink:to="fa" complement="false" cover="true"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="vl" xlink:to="fl" complement="false" cover="true"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="ve" xlink:to="fe" complement="false" cover="true"/>
"#,
    );
    fl.push_str(&concept_filter("fa", "Assets"));
    fl.push_str(&concept_filter("fl", "Liabilities"));
    fl.push_str(&concept_filter("fe", "Equity"));
    // pairwise: Profit <= Revenue, matched
    fl.push_str(
        r#"    <va:valueAssertion xlink:type="resource" xlink:label="pr" id="pr" aspectModel="dimensional" implicitFiltering="true" test="$p le $r"/>
    <variable:factVariable xlink:type="resource" xlink:label="vp" bindAsSequence="false"/>
    <variable:factVariable xlink:type="resource" xlink:label="vr" bindAsSequence="false"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="pr" xlink:to="vp" name="p"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="pr" xlink:to="vr" name="r"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="vp" xlink:to="fp" complement="false" cover="true"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="vr" xlink:to="fr" complement="false" cover="true"/>
"#,
    );
    fl.push_str(&concept_filter("fp", "Profit"));
    fl.push_str(&concept_filter("fr", "Revenue"));
    // every monetary fact non-negative (one variable over all facts)
    fl.push_str(
        r#"    <va:valueAssertion xlink:type="resource" xlink:label="nn" id="nn" aspectModel="dimensional" implicitFiltering="true" test="$x ge -1000000000"/>
    <variable:factVariable xlink:type="resource" xlink:label="vx" bindAsSequence="false"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="nn" xlink:to="vx" name="x"/>
    <!-- sum of the filler facts per context (bindAsSequence, uncovered aspects partition) -->
    <va:valueAssertion xlink:type="resource" xlink:label="sum" id="sum" aspectModel="dimensional" implicitFiltering="true" test="sum($fs) ge 0"/>
    <variable:factVariable xlink:type="resource" xlink:label="vfs" bindAsSequence="true"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="sum" xlink:to="vfs" name="fs"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="vfs" xlink:to="fany" complement="false" cover="true"/>
    <cf:conceptPeriodType xlink:type="resource" xlink:label="fany" periodType="duration"/>
    <!-- existence -->
    <ea:existenceAssertion xlink:type="resource" xlink:label="ex" id="ex" aspectModel="dimensional" implicitFiltering="true"/>
    <variable:factVariable xlink:type="resource" xlink:label="vrev" bindAsSequence="false"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="ex" xlink:to="vrev" name="rev"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="vrev" xlink:to="frev" complement="false" cover="true"/>
"#,
    );
    fl.push_str(&concept_filter("frev", "Revenue"));
    // filler pairs: F(i) <= F(i+1)*1000, matched (many two-variable assertions)
    for i in 0..20 {
        writeln!(
            fl,
            r#"    <va:valueAssertion xlink:type="resource" xlink:label="pair{i}" id="pair{i}" aspectModel="dimensional" implicitFiltering="true" test="$u le $w * 1000"/>
    <variable:factVariable xlink:type="resource" xlink:label="pu{i}" bindAsSequence="false"/>
    <variable:factVariable xlink:type="resource" xlink:label="pw{i}" bindAsSequence="false"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="pair{i}" xlink:to="pu{i}" name="u"/>
    <variable:variableArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-set" xlink:from="pair{i}" xlink:to="pw{i}" name="w"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="pu{i}" xlink:to="fu{i}" complement="false" cover="true"/>
    <variable:variableFilterArc xlink:type="arc" xlink:arcrole="http://xbrl.org/arcrole/2008/variable-filter" xlink:from="pw{i}" xlink:to="fw{i}" complement="false" cover="true"/>"#
        )
        .unwrap();
        fl.push_str(&concept_filter(&format!("fu{i}"), &format!("F{}", i)));
        fl.push_str(&concept_filter(&format!("fw{i}"), &format!("F{}", i + 1)));
    }
    fl.push_str("  </generic:link>\n</link:linkbase>\n");
    std::fs::write(dir.join("perf-formula.xml"), fl).unwrap();

    // instance: contexts = years x segment members; facts spread over concepts
    let concepts_per_ctx = 5 + FILLERS; // A, L, E (instant), Revenue, Profit + fillers (duration)
    let ctx_pairs = facts.div_ceil(concepts_per_ctx).max(1);
    let mut x = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<xbrli:xbrl xmlns:xbrli="http://www.xbrl.org/2003/instance" xmlns:link="http://www.xbrl.org/2003/linkbase"
  xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:xbrldi="http://xbrl.org/2006/xbrldi"
  xmlns:iso4217="http://www.xbrl.org/2003/iso4217" xmlns:p="http://example.com/perf">
  <link:schemaRef xlink:type="simple" xlink:href="perf.xsd"/>
  <xbrli:unit id="EUR"><xbrli:measure>iso4217:EUR</xbrli:measure></xbrli:unit>
"#,
    );
    let mut n = 0usize;
    for k in 0..ctx_pairs {
        let year = 1900 + (k % 120);
        let member = k / 120;
        let seg = if member == 0 {
            String::new()
        } else {
            format!(
                r#"<xbrli:segment><xbrldi:explicitMember dimension="p:Segment">p:M{}</xbrldi:explicitMember></xbrli:segment>"#,
                member % 40
            )
        };
        writeln!(x, r#"  <xbrli:context id="i{k}"><xbrli:entity><xbrli:identifier scheme="http://standards.iso.org/iso/17442">5299000000000000000{}</xbrli:identifier>{seg}</xbrli:entity><xbrli:period><xbrli:instant>{year}-12-31</xbrli:instant></xbrli:period></xbrli:context>"#, member / 40).unwrap();
        writeln!(x, r#"  <xbrli:context id="d{k}"><xbrli:entity><xbrli:identifier scheme="http://standards.iso.org/iso/17442">5299000000000000000{}</xbrli:identifier>{seg}</xbrli:entity><xbrli:period><xbrli:startDate>{year}-01-01</xbrli:startDate><xbrli:endDate>{year}-12-31</xbrli:endDate></xbrli:period></xbrli:context>"#, member / 40).unwrap();
        let v = 1000 + k as i64;
        for (c, val, inst) in [
            ("Assets", 3 * v, true),
            ("Liabilities", v, true),
            ("Equity", 2 * v, true),
            ("Revenue", 5 * v, false),
            ("Profit", v, false),
        ] {
            if n >= facts {
                break;
            }
            let cr = if inst { 'i' } else { 'd' };
            writeln!(
                x,
                r#"  <p:{c} contextRef="{cr}{k}" unitRef="EUR" decimals="0">{val}</p:{c}>"#
            )
            .unwrap();
            n += 1;
        }
        for i in 0..FILLERS {
            if n >= facts {
                break;
            }
            writeln!(
                x,
                r#"  <p:F{i} contextRef="d{k}" unitRef="EUR" decimals="0">{}</p:F{i}>"#,
                v + i as i64
            )
            .unwrap();
            n += 1;
        }
    }
    x.push_str("</xbrli:xbrl>\n");
    std::fs::write(dir.join("perf-instance.xml"), x).unwrap();
    println!(
        "wrote {} facts in {} context pairs to {}",
        n,
        ctx_pairs,
        dir.display()
    );
}
