//! The taxonomy browser exports: missing-document loop, search, concept, roles, tree.

use crossfoot_wasm::Session;

const SCHEMA: &str = r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
  xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:t="http://t.example/2025"
  targetNamespace="http://t.example/2025" elementFormDefault="qualified">
  <xs:annotation><xs:appinfo>
    <link:linkbaseRef xlink:type="simple" xlink:href="pre.xml" xlink:arcrole="http://www.w3.org/1999/xlink/properties/linkbase"/>
  </xs:appinfo></xs:annotation>
  <xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
  <xs:element name="Heading" id="t_Heading" type="xbrli:stringItemType" substitutionGroup="xbrli:item" abstract="true" xbrli:periodType="duration"/>
  <xs:element name="Revenue" id="t_Revenue" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="duration" xbrli:balance="credit"/>
</xs:schema>"#;

const PRE: &str = r#"<?xml version="1.0"?>
<link:linkbase xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink">
  <link:presentationLink xlink:type="extended" xlink:role="http://www.xbrl.org/2003/role/link">
    <link:loc xlink:type="locator" xlink:href="t.xsd#t_Heading" xlink:label="h"/>
    <link:loc xlink:type="locator" xlink:href="t.xsd#t_Revenue" xlink:label="r"/>
    <link:presentationArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/parent-child" xlink:from="h" xlink:to="r" order="1"/>
  </link:presentationLink>
</link:linkbase>"#;

#[test]
fn browse_a_taxonomy() {
    let s = Session::new();
    s.add_document("https://t.example/t.xsd", SCHEMA.as_bytes());
    let entries = r#"["https://t.example/t.xsd"]"#;
    let missing: Vec<String> = serde_json::from_str(&s.taxonomy_missing(entries)).unwrap();
    assert_eq!(missing, vec!["https://t.example/pre.xml".to_string()]);
    s.add_document("https://t.example/pre.xml", PRE.as_bytes());
    assert_eq!(s.taxonomy_missing(entries), "[]");
    let b = s.open_taxonomy(entries);
    assert!(b.concept_count() >= 2);
    let hits: serde_json::Value = serde_json::from_str(&b.search("revenue", 5, "")).unwrap();
    assert_eq!(hits[0]["name"], "t:Revenue");
    let c: serde_json::Value = serde_json::from_str(&b.concept("t:Revenue", "en")).unwrap();
    assert_eq!(c["balance"], "credit");
    assert_eq!(b.concept("t:Nope", ""), "null");
    let roles: serde_json::Value = serde_json::from_str(&b.roles()).unwrap();
    assert_eq!(roles[0]["presentation"], 1);
    let tree: serde_json::Value =
        serde_json::from_str(&b.tree("presentation", "http://www.xbrl.org/2003/role/link", ""))
            .unwrap();
    assert_eq!(tree["roots"][0]["children"][0]["name"], "t:Revenue");
    drop(b);
}
