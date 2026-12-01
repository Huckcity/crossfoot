//! The public filter / XPath helpers on a small generated filing.

use std::sync::Arc;

use crossfoot_core::{FactId, QName};

const XSD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
  xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
  targetNamespace="http://example.com/t" elementFormDefault="qualified">
  <xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
  <xs:annotation><xs:appinfo>
    <link:linkbaseRef xlink:type="simple" xlink:href="t-formula.xml" xlink:arcrole="http://www.w3.org/1999/xlink/properties/linkbase"/>
  </xs:appinfo></xs:annotation>
  <xs:element name="A" id="t_A" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant"/>
  <xs:element name="B" id="t_B" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant"/>
</xs:schema>
"#;

const LB: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<link:linkbase xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
  xmlns:generic="http://xbrl.org/2008/generic" xmlns:variable="http://xbrl.org/2008/variable"
  xmlns:cf="http://xbrl.org/2008/filter/concept" xmlns:gf="http://xbrl.org/2008/filter/general"
  xmlns:t="http://example.com/t">
  <link:roleRef roleURI="http://www.xbrl.org/2008/role/link" xlink:type="simple" xlink:href="http://www.xbrl.org/2008/generic-link.xsd#standard-link-role"/>
  <generic:link xlink:type="extended" xlink:role="http://www.xbrl.org/2008/role/link">
    <variable:parameter xlink:type="resource" xlink:label="p" name="limit" select="150"/>
    <cf:conceptName xlink:type="resource" xlink:label="fa" id="fa"><cf:concept><cf:qname>t:A</cf:qname></cf:concept></cf:conceptName>
    <gf:general xlink:type="resource" xlink:label="big" id="big" test=". gt $limit"/>
  </generic:link>
</link:linkbase>
"#;

const INST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<xbrli:xbrl xmlns:xbrli="http://www.xbrl.org/2003/instance" xmlns:link="http://www.xbrl.org/2003/linkbase"
  xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:iso4217="http://www.xbrl.org/2003/iso4217" xmlns:t="http://example.com/t">
  <link:schemaRef xlink:type="simple" xlink:href="t.xsd"/>
  <xbrli:context id="c"><xbrli:entity><xbrli:identifier scheme="http://example.com">x</xbrli:identifier></xbrli:entity><xbrli:period><xbrli:instant>2024-12-31</xbrli:instant></xbrli:period></xbrli:context>
  <xbrli:unit id="u"><xbrli:measure>iso4217:EUR</xbrli:measure></xbrli:unit>
  <t:A contextRef="c" unitRef="u" decimals="0">100</t:A>
  <t:B contextRef="c" unitRef="u" decimals="0">200</t:B>
</xbrli:xbrl>
"#;

#[test]
fn filters_and_xpath_through_the_public_api() {
    let dir = std::env::temp_dir().join(format!("cf-formula-api-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.xsd"), XSD).unwrap();
    std::fs::write(dir.join("t-formula.xml"), LB).unwrap();
    std::fs::write(dir.join("t.xml"), INST).unwrap();
    let engine = crossfoot::Engine::new(Arc::new(crossfoot::default_resolver(&[])));
    let loaded = engine.load(&[crossfoot_core::resolve::path_to_uri(&dir.join("t.xml"))]);
    let dts = &loaded.dts;
    let inst = &loaded.instances[0];
    let res = |id: &str| {
        crossfoot_core::ResourceId(
            dts.resources
                .iter()
                .position(|r| r.id.as_deref() == Some(id))
                .unwrap() as u32,
        )
    };
    let ev = crossfoot_formula::Evaluator::new(dts, inst, &[]);
    let (a, b) = (FactId(0), FactId(1));
    assert!(ev.filter_matches(res("fa"), a).unwrap());
    assert!(!ev.filter_matches(res("fa"), b).unwrap());
    // the general filter sees the parameter $limit
    assert_eq!(
        ev.filter_facts(res("big"), &[a, b], false).unwrap(),
        vec![b]
    );
    assert_eq!(ev.filter_facts(res("big"), &[a, b], true).unwrap(), vec![a]);
    let node = dts.resource_node(res("big"));
    let v = ev
        .eval_strings(
            node,
            "string(xfi:period-instant(xfi:period(.)))",
            &[],
            Some(b),
        )
        .unwrap();
    assert_eq!(v, vec!["2025-01-01T00:00:00".to_string()]);
    let v = crossfoot_formula::eval_xpath(
        dts,
        Some(inst),
        node,
        "$x || '-' || count(//t:A)",
        &[(QName::new("", "x"), "y".into())],
        None,
    )
    .unwrap();
    assert_eq!(v, vec!["y-1".to_string()]);
    // parameters supplied by the caller override select
    let ev = crossfoot_formula::Evaluator::new(
        dts,
        inst,
        &[(
            "limit".into(),
            "{http://www.w3.org/2001/XMLSchema}integer".into(),
            "50".into(),
        )],
    );
    assert_eq!(
        ev.filter_facts(res("big"), &[a, b], false).unwrap(),
        vec![a, b]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
