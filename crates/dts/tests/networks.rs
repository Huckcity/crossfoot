//! Base-set networks: prohibition and override of equivalent relationships (XBRL 2.1
//! §3.5.3.9.7), plus a few DTS validation rules, on a tiny in-memory taxonomy.

use crossfoot_core::resolve::DocCache;
use crossfoot_core::{arcrole, Dts, Endpoint, QName, StdResolver};

const NS: &str = "http://example.com/t";

fn schema(linkbases: &[&str]) -> String {
    let refs: String = linkbases
        .iter()
        .map(|l| format!(r#"<link:linkbaseRef xlink:type="simple" xlink:href="{}" xlink:arcrole="http://www.w3.org/1999/xlink/properties/linkbase"/>"#, l))
        .collect();
    format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink" targetNamespace="{NS}">
  <xs:annotation><xs:appinfo>{refs}</xs:appinfo></xs:annotation>
  <xs:element name="a" id="a"/><xs:element name="b" id="b"/><xs:element name="c" id="c"/><xs:element name="d" id="d"/>
</xs:schema>"#
    )
}

fn calc_linkbase(arcs: &str) -> String {
    format!(
        r#"<link:linkbase xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink">
  <link:calculationLink xlink:type="extended" xlink:role="http://www.xbrl.org/2003/role/link">
    <link:loc xlink:type="locator" xlink:href="t.xsd#a" xlink:label="a"/>
    <link:loc xlink:type="locator" xlink:href="t.xsd#b" xlink:label="b"/>
    <link:loc xlink:type="locator" xlink:href="t.xsd#c" xlink:label="c"/>
    <link:loc xlink:type="locator" xlink:href="t.xsd#d" xlink:label="d"/>
    {arcs}
  </link:calculationLink>
</link:linkbase>"#
    )
}

fn load(docs: &[(&str, String)]) -> Dts {
    let r = StdResolver::new();
    for (u, b) in docs {
        r.add_document(&format!("http://example.com/{}", u), b.clone().into_bytes());
    }
    let cache = DocCache::new();
    let (dts, diags) = crossfoot_dts::discover(
        &["http://example.com/t.xsd".to_string()],
        &r,
        &cache,
        &Default::default(),
    );
    assert!(diags.is_empty(), "{:?}", diags);
    dts
}

fn effective(dts: &Dts) -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = dts
        .relationships(arcrole::SUMMATION_ITEM, None)
        .map(|(_, r)| {
            let n = |e: &Endpoint| match e {
                Endpoint::Concept(q) => q.local.to_string(),
                _ => "?".into(),
            };
            (
                n(&r.from),
                n(&r.to),
                r.weight.as_ref().map(|w| w.canonical()).unwrap_or_default(),
            )
        })
        .collect();
    v.sort();
    v
}

const SI: &str = "http://www.xbrl.org/2003/arcrole/summation-item";

#[test]
fn prohibition_and_override() {
    let base = calc_linkbase(&format!(
        r#"<link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="b" weight="1" order="1"/>
           <link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="c" weight="1" order="2"/>
           <link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="d" weight="1" order="3"/>"#
    ));
    let ext = calc_linkbase(&format!(
        // a->b: equivalent (order 1.0 == 1, weight 1.0 == 1), higher priority: overrides
        // a->c: equivalent, prohibited at higher priority: removed
        // a->d: prohibiting arc with a different order is not equivalent: no effect
        r#"<link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="b" weight="1.0" order="1.0" priority="2"/>
           <link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="c" weight="1" order="2" use="prohibited" priority="1"/>
           <link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="d" weight="1" order="4" use="prohibited" priority="1"/>"#
    ));
    let dts = load(&[
        ("t.xsd", schema(&["base.xml", "ext.xml"])),
        ("base.xml", base),
        ("ext.xml", ext),
    ]);
    assert_eq!(
        effective(&dts),
        vec![
            ("a".into(), "b".into(), "1".into()),
            ("a".into(), "d".into(), "1".into())
        ]
    );
    // the overriding a->b comes from ext.xml
    let (_, r) = dts
        .relationships(arcrole::SUMMATION_ITEM, None)
        .find(|(_, r)| r.to == Endpoint::Concept(QName::new(NS, "b")))
        .unwrap();
    assert!(dts.doc(r.doc).uri.ends_with("ext.xml"));
}

#[test]
fn prohibition_at_lower_priority_is_ineffective() {
    let base = calc_linkbase(&format!(
        r#"<link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="b" weight="1" order="1" priority="3"/>"#
    ));
    let ext = calc_linkbase(&format!(
        r#"<link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="b" weight="1" order="1" use="prohibited" priority="2"/>"#
    ));
    let dts = load(&[
        ("t.xsd", schema(&["base.xml", "ext.xml"])),
        ("base.xml", base),
        ("ext.xml", ext),
    ]);
    assert_eq!(effective(&dts), vec![("a".into(), "b".into(), "1".into())]);
}

#[test]
fn duplicate_arcs_and_missing_labels_are_reported() {
    let lb = calc_linkbase(&format!(
        r#"<link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="b" weight="1" order="1"/>
           <link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="b" weight="1" order="2"/>
           <link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="zz" weight="1" order="3"/>"#
    ));
    let dts = load(&[("t.xsd", schema(&["lb.xml"])), ("lb.xml", lb)]);
    let codes: Vec<String> = crossfoot_dts::validate_dts(&dts)
        .iter()
        .map(|d| d.code.to_string())
        .collect();
    assert!(codes.iter().any(|c| c == "xlink:dupArcs"), "{:?}", codes);
    assert!(
        codes.iter().any(|c| c == "xbrl.3.5.3.9.3:arcResource"),
        "{:?}",
        codes
    );
}

#[test]
fn directed_calculation_cycles_are_allowed_but_presentation_cycles_are_not() {
    let calc = calc_linkbase(&format!(
        r#"<link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="a" xlink:to="b" weight="1"/>
           <link:calculationArc xlink:type="arc" xlink:arcrole="{SI}" xlink:from="b" xlink:to="a" weight="1"/>"#
    ));
    let pres = calc
        .replace("calculationLink", "presentationLink")
        .replace("calculationArc", "presentationArc")
        .replace(SI, "http://www.xbrl.org/2003/arcrole/parent-child")
        .replace(r#" weight="1""#, "");
    let dts = load(&[
        ("t.xsd", schema(&["c.xml", "p.xml"])),
        ("c.xml", calc),
        ("p.xml", pres),
    ]);
    let codes: Vec<String> = crossfoot_dts::validate_dts(&dts)
        .iter()
        .map(|d| d.code.to_string())
        .collect();
    assert_eq!(
        codes
            .iter()
            .filter(|c| c.as_str() == "xbrl.5.2.4.2")
            .count(),
        1,
        "{:?}",
        codes
    );
}
