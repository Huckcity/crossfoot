use super::*;
use crossfoot_core::StdResolver;

const FROM: &str = r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
  xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
  targetNamespace="http://example.com/2020" elementFormDefault="qualified">
  <xs:annotation><xs:appinfo>
    <link:linkbaseRef xlink:type="simple" xlink:href="from-lab.xml" xlink:arcrole="http://www.w3.org/1999/xlink/properties/linkbase" xlink:role="http://www.xbrl.org/2003/role/labelLinkbaseRef"/>
  </xs:appinfo></xs:annotation>
  <xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
  <xs:element name="Revenue" id="Revenue" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration" nillable="true"/>
  <xs:element name="Gone" id="Gone" type="xbrli:stringItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration"/>
</xs:schema>"#;

const FROM_LAB: &str = r#"<?xml version="1.0"?>
<link:linkbase xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink">
  <link:labelLink xlink:type="extended" xlink:role="http://www.xbrl.org/2003/role/link">
    <link:loc xlink:type="locator" xlink:href="from.xsd#Revenue" xlink:label="r"/>
    <link:label xlink:type="resource" xlink:label="rl" id="rev_lbl" xlink:role="http://www.xbrl.org/2003/role/label" xml:lang="en">Revenue</link:label>
    <link:labelArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/concept-label" xlink:from="r" xlink:to="rl"/>
  </link:labelLink>
</link:linkbase>"#;

const TO: &str = r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
  xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
  targetNamespace="http://example.com/2021" elementFormDefault="qualified">
  <xs:annotation><xs:appinfo>
    <link:linkbaseRef xlink:type="simple" xlink:href="to-lab.xml" xlink:arcrole="http://www.w3.org/1999/xlink/properties/linkbase" xlink:role="http://www.xbrl.org/2003/role/labelLinkbaseRef"/>
  </xs:appinfo></xs:annotation>
  <xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
  <xs:element name="Revenue" id="Revenue" type="xbrli:decimalItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration" nillable="true"/>
  <xs:element name="New" id="New" type="xbrli:stringItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant"/>
</xs:schema>"#;

const TO_LAB: &str = r#"<?xml version="1.0"?>
<link:linkbase xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink">
  <link:labelLink xlink:type="extended" xlink:role="http://www.xbrl.org/2003/role/link">
    <link:loc xlink:type="locator" xlink:href="to.xsd#Revenue" xlink:label="r"/>
    <link:label xlink:type="resource" xlink:label="rl" id="rev_lbl" xlink:role="http://www.xbrl.org/2003/role/label" xml:lang="en">Revenue from contracts</link:label>
    <link:labelArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/concept-label" xlink:from="r" xlink:to="rl"/>
  </link:labelLink>
</link:linkbase>"#;

const BASE: &str = "http://test.example/v/";

fn resolver() -> StdResolver {
    let r = StdResolver::new();
    for (n, t) in [
        ("from.xsd", FROM),
        ("from-lab.xml", FROM_LAB),
        ("to.xsd", TO),
        ("to-lab.xml", TO_LAB),
    ] {
        r.add_document(&format!("{}{}", BASE, n), t.as_bytes().to_vec());
    }
    r
}

#[test]
fn generate_then_validate_round_trip() {
    let r = resolver();
    let cache = DocCache::new();
    let from = load_dts(&[format!("{}from.xsd", BASE)], &r, &cache);
    let to = load_dts(&[format!("{}to.xsd", BASE)], &r, &cache);
    assert!(!from.has_errors(), "{:?}", from.diags);
    let opts = GenerateOptions {
        report_uri: Some(format!("{}report.xml", BASE)),
        ..Default::default()
    };
    let rep = generate(&from, &to, &opts);
    let kinds = rep.kind_counts();
    assert_eq!(kinds.get("namespaceRename"), Some(&1), "{:?}", kinds);
    assert_eq!(kinds.get("conceptTypeChange"), Some(&1), "{:?}", kinds);
    assert_eq!(kinds.get("conceptLabelChange"), Some(&1), "{:?}", kinds);
    assert_eq!(kinds.get("conceptDelete"), Some(&1), "{:?}", kinds);
    assert_eq!(kinds.get("conceptAdd"), Some(&1), "{:?}", kinds);
    let xml = rep.to_xml();
    r.add_document(&format!("{}report.xml", BASE), xml.as_bytes().to_vec());
    let diags = validate_report(&format!("{}report.xml", BASE), &r, &cache);
    assert!(diags.iter().all(|d| !d.is_error()), "{:?}\n{}", diags, xml);
    // the events read back from the written report
    let doc = crossfoot_core::xml::parse_str("x", &xml).unwrap();
    let ev = report_events(&doc);
    assert_eq!(ev.len(), rep.events.len());
}

#[test]
fn invalid_report_is_flagged() {
    let r = resolver();
    let cache = DocCache::new();
    let report = r#"<ver:report xmlns:ver="http://xbrl.org/2010/versioning-base" xmlns:vercb="http://xbrl.org/2010/versioning-concept-basic"
        xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:a="http://example.com/2020" xmlns:b="http://example.com/2021">
      <ver:fromDTS><link:schemaRef xlink:type="simple" xlink:href="from.xsd"/></ver:fromDTS>
      <ver:toDTS><link:schemaRef xlink:type="simple" xlink:href="to.xsd"/></ver:toDTS>
      <ver:assignment id="t"><ver:technicalCategory/></ver:assignment>
      <ver:action><ver:assignmentRef ref="nope"/>
        <ver:namespaceRename><ver:fromURI value="http://example.com/none"/><ver:toURI value="http://example.com/2021"/></ver:namespaceRename>
        <vercb:conceptDelete><vercb:fromConcept name="a:Missing"/></vercb:conceptDelete>
      </ver:action>
    </ver:report>"#;
    r.add_document(&format!("{}bad.xml", BASE), report.as_bytes().to_vec());
    let diags = validate_report(&format!("{}bad.xml", BASE), &r, &cache);
    let codes: Vec<&str> = diags.iter().map(|d| &*d.code).collect();
    assert!(codes.contains(&"vere:invalidAssignmentRef"), "{:?}", codes);
    assert!(
        codes.contains(&"vere:invalidNamespaceMapping"),
        "{:?}",
        codes
    );
    assert!(
        codes.contains(&"vercbe:invalidConceptReference"),
        "{:?}",
        codes
    );
}
