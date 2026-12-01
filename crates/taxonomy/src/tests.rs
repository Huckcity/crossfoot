use super::*;
use crossfoot_core::resolve::DocCache;
use crossfoot_core::StdResolver;

const BASE: &str = "http://test.example/t/";

fn schema(year: &str, extra: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xbrli="http://www.xbrl.org/2003/instance"
  xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink"
  xmlns:xbrldt="http://xbrl.org/2005/xbrldt" xmlns:acme="http://acme.example/{year}/core"
  targetNamespace="http://acme.example/{year}/core" elementFormDefault="qualified">
  <xs:annotation><xs:appinfo>
    <link:roleType roleURI="http://acme.example/role/{year}/BalanceSheet" id="BalanceSheet">
      <link:definition>Balance sheet</link:definition>
      <link:usedOn>link:presentationLink</link:usedOn><link:usedOn>link:calculationLink</link:usedOn><link:usedOn>link:definitionLink</link:usedOn>
    </link:roleType>
    <link:linkbaseRef xlink:type="simple" xlink:href="lb-{year}.xml" xlink:arcrole="http://www.w3.org/1999/xlink/properties/linkbase"/>
  </xs:appinfo></xs:annotation>
  <xs:import namespace="http://www.xbrl.org/2003/instance" schemaLocation="http://www.xbrl.org/2003/xbrl-instance-2003-12-31.xsd"/>
  <xs:import namespace="http://xbrl.org/2005/xbrldt" schemaLocation="http://www.xbrl.org/2005/xbrldt-2005.xsd"/>
  <xs:element name="BalanceSheetHeading" id="acme_BalanceSheetHeading" type="xbrli:stringItemType" substitutionGroup="xbrli:item" abstract="true" xbrli:periodType="duration" nillable="true"/>
  <xs:element name="TotalAssets" id="acme_TotalAssets" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant" xbrli:balance="debit" nillable="true"/>
  <xs:element name="CashAndCashEquivalents" id="acme_CashAndCashEquivalents" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant" xbrli:balance="debit" nillable="true"/>
  <xs:element name="Inventories" id="acme_Inventories" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant" xbrli:balance="debit" nillable="true"/>
  <xs:element name="SegmentsTable" id="acme_SegmentsTable" type="xbrli:stringItemType" substitutionGroup="xbrldt:hypercubeItem" abstract="true" xbrli:periodType="duration" nillable="true"/>
  <xs:element name="SegmentAxis" id="acme_SegmentAxis" type="xbrli:stringItemType" substitutionGroup="xbrldt:dimensionItem" abstract="true" xbrli:periodType="duration" nillable="true"/>
  <xs:element name="AllSegments" id="acme_AllSegments" type="xbrli:stringItemType" substitutionGroup="xbrli:item" abstract="true" xbrli:periodType="duration" nillable="true"/>
  <xs:element name="Retail" id="acme_Retail" type="xbrli:stringItemType" substitutionGroup="xbrli:item" abstract="true" xbrli:periodType="duration" nillable="true"/>
  {extra}
</xs:schema>"#
    )
}

fn linkbase(year: &str, cash_label: &str, extra_pres: &str, inv_weight: &str) -> String {
    let s = format!("tax-{}.xsd", year);
    format!(
        r#"<?xml version="1.0"?>
<link:linkbase xmlns:link="http://www.xbrl.org/2003/linkbase" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:xbrldt="http://xbrl.org/2005/xbrldt">
  <link:roleRef roleURI="http://acme.example/role/{year}/BalanceSheet" xlink:type="simple" xlink:href="{s}#BalanceSheet"/>
  <link:arcroleRef arcroleURI="http://xbrl.org/int/dim/arcrole/all" xlink:type="simple" xlink:href="http://www.xbrl.org/2005/xbrldt-2005.xsd#all"/>
  <link:arcroleRef arcroleURI="http://xbrl.org/int/dim/arcrole/hypercube-dimension" xlink:type="simple" xlink:href="http://www.xbrl.org/2005/xbrldt-2005.xsd#hypercube-dimension"/>
  <link:arcroleRef arcroleURI="http://xbrl.org/int/dim/arcrole/dimension-domain" xlink:type="simple" xlink:href="http://www.xbrl.org/2005/xbrldt-2005.xsd#dimension-domain"/>
  <link:arcroleRef arcroleURI="http://xbrl.org/int/dim/arcrole/domain-member" xlink:type="simple" xlink:href="http://www.xbrl.org/2005/xbrldt-2005.xsd#domain-member"/>
  <link:labelLink xlink:type="extended" xlink:role="http://www.xbrl.org/2003/role/link">
    <link:loc xlink:type="locator" xlink:href="{s}#acme_CashAndCashEquivalents" xlink:label="c"/>
    <link:label xlink:type="resource" xlink:label="cl" xlink:role="http://www.xbrl.org/2003/role/label" xml:lang="en">{cash_label}</link:label>
    <link:label xlink:type="resource" xlink:label="cl" xlink:role="http://www.xbrl.org/2003/role/label" xml:lang="fr">Trésorerie</link:label>
    <link:labelArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/concept-label" xlink:from="c" xlink:to="cl"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_TotalAssets" xlink:label="t"/>
    <link:label xlink:type="resource" xlink:label="tl" xlink:role="http://www.xbrl.org/2003/role/label" xml:lang="en">Total assets</link:label>
    <link:labelArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/concept-label" xlink:from="t" xlink:to="tl"/>
  </link:labelLink>
  <link:presentationLink xlink:type="extended" xlink:role="http://acme.example/role/{year}/BalanceSheet">
    <link:loc xlink:type="locator" xlink:href="{s}#acme_BalanceSheetHeading" xlink:label="h"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_TotalAssets" xlink:label="t"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_CashAndCashEquivalents" xlink:label="c"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_Inventories" xlink:label="i"/>
    <link:presentationArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/parent-child" xlink:from="h" xlink:to="t" order="1"/>
    <link:presentationArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/parent-child" xlink:from="t" xlink:to="c" order="1"/>
    {extra_pres}
  </link:presentationLink>
  <link:calculationLink xlink:type="extended" xlink:role="http://acme.example/role/{year}/BalanceSheet">
    <link:loc xlink:type="locator" xlink:href="{s}#acme_TotalAssets" xlink:label="t"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_CashAndCashEquivalents" xlink:label="c"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_Inventories" xlink:label="i"/>
    <link:calculationArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/summation-item" xlink:from="t" xlink:to="c" order="1" weight="1"/>
    <link:calculationArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/summation-item" xlink:from="t" xlink:to="i" order="2" weight="{inv_weight}"/>
  </link:calculationLink>
  <link:definitionLink xlink:type="extended" xlink:role="http://acme.example/role/{year}/BalanceSheet">
    <link:loc xlink:type="locator" xlink:href="{s}#acme_TotalAssets" xlink:label="t"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_SegmentsTable" xlink:label="tb"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_SegmentAxis" xlink:label="ax"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_AllSegments" xlink:label="dm"/>
    <link:loc xlink:type="locator" xlink:href="{s}#acme_Retail" xlink:label="r"/>
    <link:definitionArc xlink:type="arc" xlink:arcrole="http://xbrl.org/int/dim/arcrole/all" xlink:from="t" xlink:to="tb" xbrldt:contextElement="segment" xbrldt:closed="true"/>
    <link:definitionArc xlink:type="arc" xlink:arcrole="http://xbrl.org/int/dim/arcrole/hypercube-dimension" xlink:from="tb" xlink:to="ax"/>
    <link:definitionArc xlink:type="arc" xlink:arcrole="http://xbrl.org/int/dim/arcrole/dimension-domain" xlink:from="ax" xlink:to="dm"/>
    <link:definitionArc xlink:type="arc" xlink:arcrole="http://xbrl.org/int/dim/arcrole/domain-member" xlink:from="dm" xlink:to="r"/>
  </link:definitionLink>
</link:linkbase>"#
    )
}

fn load(r: &StdResolver, year: &str) -> crossfoot_core::Dts {
    let cache = DocCache::new();
    let (dts, diags) = crossfoot_dts::discover(
        &[format!("{}tax-{}.xsd", BASE, year)],
        r,
        &cache,
        &Default::default(),
    );
    assert!(diags.iter().all(|d| !d.is_error()), "{:?}", diags);
    dts
}

fn resolver() -> StdResolver {
    let r = StdResolver::new();
    r.add_document(
        &format!("{}tax-2025.xsd", BASE),
        schema("2025", "").into_bytes(),
    );
    r.add_document(
        &format!("{}lb-2025.xml", BASE),
        linkbase("2025", "Cash and cash equivalents", "", "1").into_bytes(),
    );
    let extra = r#"<xs:element name="TradeReceivables" id="acme_TradeReceivables" type="xbrli:monetaryItemType" substitutionGroup="xbrli:item" xbrli:periodType="instant" xbrli:balance="debit" nillable="true"/>"#;
    r.add_document(&format!("{}tax-2026.xsd", BASE), schema("2026", extra).replace(r#"<xs:element name="Retail" id="acme_Retail" type="xbrli:stringItemType" substitutionGroup="xbrli:item" abstract="true" xbrli:periodType="duration" nillable="true"/>"#, "").replace(r#"<link:loc xlink:type="locator" xlink:href="tax-2026.xsd#acme_Retail" xlink:label="r"/>"#, "").into_bytes());
    let lb26 = linkbase(
        "2026",
        "Cash and cash equivalents at bank",
        r#"<link:presentationArc xlink:type="arc" xlink:arcrole="http://www.xbrl.org/2003/arcrole/parent-child" xlink:from="h" xlink:to="i" order="2"/>"#,
        "-1",
    )
    .replace(r#"    <link:loc xlink:type="locator" xlink:href="tax-2026.xsd#acme_Retail" xlink:label="r"/>
"#, "")
    .replace(r#"    <link:definitionArc xlink:type="arc" xlink:arcrole="http://xbrl.org/int/dim/arcrole/domain-member" xlink:from="dm" xlink:to="r"/>
"#, "");
    r.add_document(&format!("{}lb-2026.xml", BASE), lb26.into_bytes());
    r
}

#[test]
fn camel_case_words() {
    assert_eq!(
        camel_words("ProfitLossBeforeTax"),
        vec!["profit", "loss", "before", "tax"]
    );
    assert_eq!(camel_words("IFRSRevenue"), vec!["ifrs", "revenue"]);
}

#[test]
fn search_ranks_names_and_labels() {
    let r = resolver();
    let dts = load(&r, "2025");
    let t = Taxonomy::new(&dts);
    let hits = t.search("cash", 5, None);
    assert_eq!(hits[0].name, "acme:CashAndCashEquivalents");
    let hits = t.search("total assets", 5, None);
    assert_eq!(hits[0].name, "acme:TotalAssets", "{:?}", hits);
    // French label
    let hits = t.search("trésorerie", 5, Some("fr"));
    assert_eq!(hits[0].label.as_deref(), Some("Trésorerie"));
    assert!(t.search("zzzz", 5, None).is_empty());
}

#[test]
fn concept_detail_and_trees() {
    let r = resolver();
    let dts = load(&r, "2025");
    let t = Taxonomy::new(&dts);
    let q = t.resolve_name("acme:TotalAssets").unwrap();
    let d = t.concept(&q, None).unwrap();
    assert_eq!(d.balance.as_deref(), Some("debit"));
    assert_eq!(d.period_type.as_deref(), Some("instant"));
    assert!(d.outgoing.iter().any(|r| r.weight == Some(1.0)));
    assert!(d
        .incoming
        .iter()
        .any(|r| r.from == "acme:BalanceSheetHeading"));
    let role = t.find_role("Balance sheet").unwrap();
    let pre = t.tree(TreeKind::Presentation, &role, None);
    assert_eq!(pre.roots.len(), 1);
    assert_eq!(pre.roots[0].children[0].name, "acme:TotalAssets");
    let cal = t.tree(TreeKind::Calculation, &role, None);
    assert_eq!(cal.roots[0].children.len(), 2);
    let def = t.tree(TreeKind::Definition, &role, None);
    // TotalAssets -> table -> axis -> domain -> Retail
    let n = &def.roots[0];
    assert_eq!(n.name, "acme:TotalAssets");
    let leaf = &n.children[0].children[0].children[0].children[0];
    assert_eq!(leaf.name, "acme:Retail");
    assert!(pre.to_text().contains("Total assets"));
}

#[test]
fn diff_two_versions() {
    let r = resolver();
    let old = load(&r, "2025");
    let new = load(&r, "2026");
    let d = diff::diff(&old, &new, &["old".into()], &["new".into()], None);
    assert_eq!(d.namespace_renames.len(), 1);
    assert_eq!(d.summary.concepts_added, 1, "{:?}", d.concepts_added);
    assert_eq!(d.concepts_added[0].name, "acme:TradeReceivables");
    assert_eq!(d.summary.concepts_removed, 1);
    assert_eq!(d.concepts_removed[0].name, "acme:Retail");
    let cash = d
        .concepts_changed
        .iter()
        .find(|c| c.name.ends_with("CashAndCashEquivalents"))
        .unwrap();
    assert!(cash.changes.iter().any(|f| f.field == "label label [en]"));
    // presentation: Inventories added; calculation: weight change; definition: Retail member removed
    assert!(d
        .networks
        .iter()
        .any(|n| n.kind == TreeKind::Presentation && n.added.len() == 1));
    assert!(d
        .networks
        .iter()
        .any(|n| n.kind == TreeKind::Calculation && n.changed.iter().any(|c| c.field == "weight")));
    assert!(d
        .networks
        .iter()
        .any(|n| n.kind == TreeKind::Definition && n.removed.len() == 1));
    assert_eq!(
        d.summary.roles_added + d.summary.roles_removed,
        0,
        "dated role URIs are matched"
    );
    let html = diff::to_html(&d, "Acme 2025 → 2026");
    assert!(html.contains("TradeReceivables") && html.contains("</html>"));
    let text = diff::to_text(&d);
    assert!(text.contains("+ acme:TradeReceivables"));
    serde_json::to_string(&d).unwrap();
}

#[test]
fn dateless_uris() {
    assert_eq!(
        diff::dateless("https://xbrl.frc.org.uk/fr/2025-01-01/core"),
        "https://xbrl.frc.org.uk/fr/*/core"
    );
    assert_eq!(diff::dateless("http://a/2024/x"), "http://a/*/x");
    assert_eq!(
        diff::dateless("http://a/role-210000"),
        "http://a/role-210000"
    );
}

#[test]
fn citation_drops_release_parts() {
    let r = ReferenceInfo {
        role: "r".into(),
        parts: vec![
            ("Name".into(), "IAS".into()),
            ("Number".into(), "1".into()),
            ("IssueDate".into(), "2024-01-01".into()),
            ("URI".into(), "https://x".into()),
        ],
    };
    assert_eq!(r.citation(), "Name: IAS; Number: 1");
    assert!(r.one_line().contains("URI: https://x"));
}
