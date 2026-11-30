//! Unit tests for content models, element validation, compile checks and simple types,
//! using small inline schemas.

use std::sync::Arc;

use crossfoot_xml::{parse_str, Document, QName};

use crate::{SchemaSet, Value, XS};

const TNS: &str = "urn:t";

fn schema(body: &str) -> SchemaSet {
    let src = format!(
        r###"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:t="urn:t" xmlns:o="urn:o"
            targetNamespace="urn:t" elementFormDefault="qualified">{body}</xs:schema>"###
    );
    let doc = Arc::new(parse_str("file:///t.xsd", &src).expect("schema parses"));
    let mut set = SchemaSet::new();
    let errs = set.add_schema(doc);
    assert!(errs.is_empty(), "add_schema: {:?}", errs);
    let errs = set.compile();
    assert!(errs.is_empty(), "compile: {:?}", errs);
    set
}

fn instance(xml: &str) -> Document {
    let end = xml[1..].find([' ', '/', '>']).unwrap() + 1;
    let decls = r###" xmlns:t="urn:t" xmlns:o="urn:o" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""###;
    let src = format!(
        "<?xml version=\"1.0\"?>{}{}{}",
        &xml[..end],
        decls,
        &xml[end..]
    );
    parse_str("file:///i.xml", &src).expect("instance parses")
}

/// Validate `xml` (root element in the `t:` namespace) and return the error codes.
fn codes(set: &SchemaSet, xml: &str) -> Vec<String> {
    let doc = instance(xml);
    let root = doc.document_element().unwrap();
    set.validate_element(root, None)
        .into_iter()
        .map(|e| e.code)
        .collect()
}

fn ok(set: &SchemaSet, xml: &str) {
    let doc = instance(xml);
    let root = doc.document_element().unwrap();
    let errs = set.validate_element(root, None);
    assert!(
        errs.is_empty(),
        "expected valid: {xml}\n{:?}",
        errs.iter().map(|e| e.to_string()).collect::<Vec<_>>()
    );
}

fn bad(set: &SchemaSet, xml: &str, code: &str) {
    let c = codes(set, xml);
    assert!(
        c.iter().any(|x| x == code),
        "expected {code} for {xml}, got {c:?}"
    );
}

#[test]
fn sequence_and_occurrences() {
    let s = schema(
        r###"<xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element name="a" type="xs:int"/>
             <xs:element name="b" type="xs:string" minOccurs="0" maxOccurs="unbounded"/>
             <xs:element name="c" type="xs:string" minOccurs="2" maxOccurs="3"/>
           </xs:sequence></xs:complexType></xs:element>"###,
    );
    ok(&s, "<t:r><t:a>1</t:a><t:c/><t:c/></t:r>");
    ok(
        &s,
        "<t:r><t:a>1</t:a><t:b/><t:b/><t:b/><t:c/><t:c/><t:c/></t:r>",
    );
    bad(
        &s,
        "<t:r><t:a>1</t:a><t:c/></t:r>",
        "xmlSchema:missingParticlesError",
    );
    bad(
        &s,
        "<t:r><t:a>1</t:a><t:c/><t:c/><t:c/><t:c/></t:r>",
        "xmlSchema:elementUnexpected",
    );
    bad(
        &s,
        "<t:r><t:c/><t:a>1</t:a><t:c/></t:r>",
        "xmlSchema:elementUnexpected",
    );
    bad(
        &s,
        "<t:r><t:a>x</t:a><t:c/><t:c/></t:r>",
        "xmlSchema:valueError",
    );
    bad(
        &s,
        "<t:r>text<t:a>1</t:a><t:c/><t:c/></t:r>",
        "xmlSchema:elementUnexpected",
    );
    bad(
        &s,
        "<t:r><a>1</a><t:c/><t:c/></t:r>",
        "xmlSchema:elementUnexpected",
    );
}

#[test]
fn choice_nested_groups_and_refs() {
    let s = schema(
        r###"<xs:element name="x" type="xs:string"/>
           <xs:group name="g"><xs:sequence><xs:element name="p"/><xs:element name="q"/></xs:sequence></xs:group>
           <xs:element name="r"><xs:complexType>
             <xs:choice maxOccurs="unbounded">
               <xs:element ref="t:x"/>
               <xs:group ref="t:g"/>
               <xs:sequence><xs:element name="m"/><xs:element name="n" minOccurs="0"/></xs:sequence>
             </xs:choice></xs:complexType></xs:element>"###,
    );
    ok(&s, "<t:r><t:x/><t:p/><t:q/><t:m/><t:x/><t:m/><t:n/></t:r>");
    bad(&s, "<t:r/>", "xmlSchema:missingParticlesError");
    bad(&s, "<t:r><t:p/></t:r>", "xmlSchema:missingParticlesError");
    bad(&s, "<t:r><t:q/></t:r>", "xmlSchema:elementUnexpected");
    bad(&s, "<t:r><t:n/></t:r>", "xmlSchema:elementUnexpected");
}

#[test]
fn all_group() {
    let s = schema(
        r###"<xs:element name="r"><xs:complexType><xs:all>
             <xs:element name="a"/><xs:element name="b"/><xs:element name="c" minOccurs="0"/>
           </xs:all></xs:complexType></xs:element>
           <xs:element name="o"><xs:complexType><xs:all minOccurs="0">
             <xs:element name="a"/></xs:all></xs:complexType></xs:element>"###,
    );
    ok(&s, "<t:r><t:b/><t:a/></t:r>");
    ok(&s, "<t:r><t:c/><t:a/><t:b/></t:r>");
    bad(&s, "<t:r><t:a/></t:r>", "xmlSchema:missingParticlesError");
    bad(
        &s,
        "<t:r><t:a/><t:a/><t:b/></t:r>",
        "xmlSchema:elementUnexpected",
    );
    ok(&s, "<t:o/>");
    ok(&s, "<t:o><t:a/></t:o>");
}

#[test]
fn local_element_forms() {
    let s = schema(
        r###"<xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element name="q" form="qualified"/>
             <xs:element name="u" form="unqualified"/>
             <xs:element name="d"><xs:simpleType><xs:restriction base="xs:int"><xs:maxInclusive value="5"/></xs:restriction></xs:simpleType></xs:element>
           </xs:sequence></xs:complexType></xs:element>"###,
    );
    ok(&s, "<t:r><t:q/><u/><t:d>5</t:d></t:r>");
    bad(
        &s,
        "<t:r><t:q/><t:u/><t:d>5</t:d></t:r>",
        "xmlSchema:elementUnexpected",
    );
    bad(
        &s,
        "<t:r><t:q/><u/><t:d>6</t:d></t:r>",
        "xmlSchema:valueError",
    );
}

#[test]
fn substitution_groups_and_abstract() {
    let s = schema(
        r###"<xs:element name="head" type="xs:string" abstract="true"/>
           <xs:element name="m1" substitutionGroup="t:head"/>
           <xs:element name="m2" type="xs:int" substitutionGroup="t:m1"/>
           <xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element ref="t:head" maxOccurs="unbounded"/>
           </xs:sequence></xs:complexType></xs:element>"###,
    );
    ok(&s, "<t:r><t:m1>a</t:m1><t:m2>3</t:m2></t:r>");
    bad(&s, "<t:r><t:m2>a</t:m2></t:r>", "xmlSchema:valueError");
    bad(
        &s,
        "<t:r><t:head>a</t:head></t:r>",
        "xmlSchema:abstractElement",
    );
    bad(&s, "<t:head>a</t:head>", "xmlSchema:abstractElement");
    // m1 inherits the head's type (xs:string)
    assert_eq!(
        s.element(&QName::new(TNS, "m1")).unwrap().type_name,
        Some(QName::new(XS, "string"))
    );
}

#[test]
fn wildcards() {
    let s = schema(
        r###"<xs:element name="known" type="xs:int"/>
           <xs:element name="r"><xs:complexType><xs:sequence>
             <xs:any namespace="##other" processContents="skip" minOccurs="0"/>
             <xs:any namespace="##targetNamespace" processContents="strict" minOccurs="0"/>
             <xs:any namespace="urn:x ##local" processContents="lax" minOccurs="0" maxOccurs="unbounded"/>
           </xs:sequence></xs:complexType></xs:element>"###,
    );
    ok(
        &s,
        "<t:r><o:anything><o:deep/></o:anything><t:known>4</t:known><plain/><plain>x</plain></t:r>",
    );
    bad(
        &s,
        "<t:r><t:known>x</t:known></t:r>",
        "xmlSchema:valueError",
    );
    bad(&s, "<t:r><t:unknown/></t:r>", "xmlSchema:elementUndeclared");
    bad(&s, "<t:r><o:a/><o:b/></t:r>", "xmlSchema:elementUnexpected");
    // ##other excludes no-namespace elements
    let s2 = schema(
        r###"<xs:element name="r"><xs:complexType><xs:sequence>
             <xs:any namespace="##other" processContents="lax"/>
           </xs:sequence></xs:complexType></xs:element>"###,
    );
    bad(&s2, "<t:r><plain/></t:r>", "xmlSchema:elementUnexpected");
    ok(&s2, "<t:r><o:x/></t:r>");
}

#[test]
fn mixed_and_empty_content() {
    let s = schema(
        r###"<xs:element name="m"><xs:complexType mixed="true"><xs:sequence>
             <xs:element name="b" minOccurs="0" maxOccurs="unbounded"/></xs:sequence></xs:complexType></xs:element>
           <xs:element name="e"><xs:complexType><xs:attribute name="a"/></xs:complexType></xs:element>
           <xs:element name="me"><xs:complexType mixed="true"/></xs:element>"###,
    );
    ok(&s, "<t:m>some <t:b/> text <t:b/></t:m>");
    ok(&s, "<t:e a='1'/>");
    ok(&s, "<t:e> </t:e>");
    bad(&s, "<t:e>x</t:e>", "xmlSchema:elementUnexpected");
    bad(&s, "<t:e><t:b/></t:e>", "xmlSchema:elementUnexpected");
    ok(&s, "<t:me>text only</t:me>");
    bad(&s, "<t:me><t:b/></t:me>", "xmlSchema:elementUnexpected");
}

#[test]
fn simple_content_with_facets_and_attributes() {
    let s = schema(
        r###"<xs:complexType name="money"><xs:simpleContent><xs:extension base="xs:decimal">
             <xs:attribute name="cur" type="xs:token" use="required"/>
             <xs:attribute name="scale" type="xs:int" default="0"/>
           </xs:extension></xs:simpleContent></xs:complexType>
           <xs:complexType name="smallMoney"><xs:simpleContent><xs:restriction base="t:money">
             <xs:maxExclusive value="100"/><xs:fractionDigits value="2"/>
             <xs:attribute name="scale" use="prohibited"/>
           </xs:restriction></xs:simpleContent></xs:complexType>
           <xs:element name="amt" type="t:money"/>
           <xs:element name="small" type="t:smallMoney"/>"###,
    );
    ok(&s, "<t:amt cur='EUR' scale='2'>12.5</t:amt>");
    bad(&s, "<t:amt>12.5</t:amt>", "xmlSchema:attributesRequired");
    bad(
        &s,
        "<t:amt cur='EUR' scale='x'>12.5</t:amt>",
        "xmlSchema:valueError",
    );
    bad(
        &s,
        "<t:amt cur='EUR' other='1'>12.5</t:amt>",
        "xmlSchema:attributesExtraneous",
    );
    bad(
        &s,
        "<t:amt cur='EUR'><t:x/></t:amt>",
        "xmlSchema:elementUnexpected",
    );
    ok(&s, "<t:small cur='EUR'>99.99</t:small>");
    bad(
        &s,
        "<t:small cur='EUR'>100</t:small>",
        "xmlSchema:valueError",
    );
    bad(
        &s,
        "<t:small cur='EUR'>1.234</t:small>",
        "xmlSchema:valueError",
    );
    bad(
        &s,
        "<t:small cur='EUR' scale='1'>1</t:small>",
        "xmlSchema:attributesExtraneous",
    );
    // the compiled simple content carries the inherited facets
    assert!(s
        .validate_simple(&QName::new(TNS, "smallMoney"), "100", None)
        .is_err());
    assert!(s
        .validate_simple(&QName::new(TNS, "smallMoney"), " 99.5 ", None)
        .is_ok());
}

#[test]
fn attribute_groups_fixed_and_wildcards() {
    let s = schema(
        r###"<xs:attribute name="g" type="xs:boolean"/>
           <xs:attributeGroup name="ag">
             <xs:attribute name="id" type="xs:ID"/>
             <xs:attribute name="ver" type="xs:decimal" fixed="1.0"/>
             <xs:attribute ref="t:g"/>
           </xs:attributeGroup>
           <xs:element name="r"><xs:complexType>
             <xs:attributeGroup ref="t:ag"/>
             <xs:anyAttribute namespace="urn:o" processContents="lax"/>
           </xs:complexType></xs:element>
           <xs:element name="s"><xs:complexType>
             <xs:anyAttribute namespace="##targetNamespace" processContents="strict"/>
           </xs:complexType></xs:element>"###,
    );
    ok(&s, "<t:r id='a1' ver='1.00' t:g='true' o:free='anything'/>");
    bad(&s, "<t:r ver='2'/>", "xmlSchema:valueError");
    bad(&s, "<t:r t:g='maybe'/>", "xmlSchema:valueError");
    bad(&s, "<t:r id='1a'/>", "xmlSchema:valueError");
    bad(&s, "<t:r x='1'/>", "xmlSchema:attributesExtraneous");
    ok(&s, "<t:s t:g='1'/>");
    bad(&s, "<t:s t:g='2'/>", "xmlSchema:valueError");
    bad(
        &s,
        "<t:s t:undeclared='2'/>",
        "xmlSchema:attributesExtraneous",
    );
}

#[test]
fn complex_extension_and_restriction() {
    let s = schema(
        r###"<xs:complexType name="base"><xs:sequence>
             <xs:element name="a"/><xs:element name="b" minOccurs="0"/></xs:sequence>
             <xs:attribute name="k" type="xs:int"/></xs:complexType>
           <xs:complexType name="ext"><xs:complexContent><xs:extension base="t:base">
             <xs:sequence><xs:element name="c"/></xs:sequence>
             <xs:attribute name="z" type="xs:int"/></xs:extension></xs:complexContent></xs:complexType>
           <xs:complexType name="res"><xs:complexContent><xs:restriction base="t:base">
             <xs:sequence><xs:element name="a"/></xs:sequence></xs:restriction></xs:complexContent></xs:complexType>
           <xs:complexType name="abs" abstract="true"><xs:sequence><xs:element name="a"/></xs:sequence></xs:complexType>
           <xs:complexType name="conc"><xs:complexContent><xs:extension base="t:abs"/></xs:complexContent></xs:complexType>
           <xs:element name="e" type="t:ext"/>
           <xs:element name="rr" type="t:res"/>
           <xs:element name="b" type="t:base"/>
           <xs:element name="ab" type="t:abs"/>"###,
    );
    ok(&s, "<t:e k='1' z='2'><t:a/><t:b/><t:c/></t:e>");
    ok(&s, "<t:e><t:a/><t:c/></t:e>");
    bad(&s, "<t:e><t:a/></t:e>", "xmlSchema:missingParticlesError");
    bad(&s, "<t:e><t:c/><t:a/></t:e>", "xmlSchema:elementUnexpected");
    ok(&s, "<t:rr k='3'><t:a/></t:rr>");
    bad(
        &s,
        "<t:rr><t:a/><t:b/></t:rr>",
        "xmlSchema:elementUnexpected",
    );
    // xsi:type: derived type substitutes for the declared base
    ok(&s, "<t:b xsi:type='t:ext'><t:a/><t:c/></t:b>");
    bad(
        &s,
        "<t:b xsi:type='t:ext'><t:a/></t:b>",
        "xmlSchema:missingParticlesError",
    );
    bad(
        &s,
        "<t:rr xsi:type='t:ext'><t:a/><t:c/></t:rr>",
        "xmlSchema:xsiTypeNotDerived",
    );
    bad(
        &s,
        "<t:b xsi:type='t:nope'><t:a/></t:b>",
        "xmlSchema:typeNotFound",
    );
    bad(&s, "<t:ab><t:a/></t:ab>", "xmlSchema:abstractType");
    ok(&s, "<t:ab xsi:type='t:conc'><t:a/></t:ab>");
    bad(
        &s,
        "<t:ab xsi:type='t:base'><t:a/></t:ab>",
        "xmlSchema:xsiTypeNotDerived",
    );
}

#[test]
fn xsi_type_on_simple_types() {
    let s = schema(
        r###"<xs:simpleType name="small"><xs:restriction base="xs:integer"><xs:maxInclusive value="9"/></xs:restriction></xs:simpleType>
           <xs:element name="n" type="xs:integer"/>
           <xs:element name="any"/>"###,
    );
    ok(&s, "<t:n xsi:type='t:small'>9</t:n>");
    bad(
        &s,
        "<t:n xsi:type='t:small'>10</t:n>",
        "xmlSchema:valueError",
    );
    bad(
        &s,
        "<t:n xsi:type='xs:string'>10</t:n>",
        "xmlSchema:xsiTypeNotDerived",
    );
    // elements without a type are xs:anyType: anything goes, xsi:type allowed
    ok(&s, "<t:any a='1'>text<o:x><o:y/></o:x></t:any>");
    ok(&s, "<t:any xsi:type='xs:int'>5</t:any>");
    bad(
        &s,
        "<t:any xsi:type='xs:int'>five</t:any>",
        "xmlSchema:valueError",
    );
}

#[test]
fn nil_and_nillable() {
    let s = schema(
        r###"<xs:element name="v" type="xs:int" nillable="true"/>
           <xs:element name="w" type="xs:int"/>
           <xs:element name="c" nillable="true"><xs:complexType><xs:sequence><xs:element name="a"/></xs:sequence>
             <xs:attribute name="k" use="required"/></xs:complexType></xs:element>"###,
    );
    ok(&s, "<t:v xsi:nil='true'/>");
    ok(&s, "<t:v xsi:nil='false'>3</t:v>");
    bad(
        &s,
        "<t:v xsi:nil='true'>3</t:v>",
        "xmlSchema:nilElementHasContent",
    );
    bad(
        &s,
        "<t:w xsi:nil='true'/>",
        "xmlSchema:nilNonNillableElement",
    );
    bad(&s, "<t:v xsi:nil='yes'/>", "xmlSchema:valueError");
    ok(&s, "<t:c k='1' xsi:nil='true'/>");
    bad(&s, "<t:c xsi:nil='true'/>", "xmlSchema:attributesRequired");
}

#[test]
fn element_default_and_fixed() {
    let s = schema(
        r###"<xs:element name="d" type="xs:int" default="7"/>
           <xs:element name="f" type="xs:decimal" fixed="1.5"/>"###,
    );
    ok(&s, "<t:d/>");
    ok(&s, "<t:f/>");
    ok(&s, "<t:f>1.50</t:f>");
    bad(&s, "<t:f>2</t:f>", "xmlSchema:valueError");
}

#[test]
fn undeclared_root() {
    let s = schema(r###"<xs:element name="a"/>"###);
    bad(&s, "<t:zzz/>", "xmlSchema:elementUndeclared");
    // validating against an explicitly named declaration
    let doc = instance("<t:zzz/>");
    assert!(s
        .validate_element(doc.document_element().unwrap(), Some(&QName::new(TNS, "a")))
        .is_empty());
}

#[test]
fn compile_reports_unresolved_references() {
    let src = r###"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:t="urn:t" targetNamespace="urn:t">
        <xs:element name="a" type="t:missingType"/>
        <xs:element name="b" substitutionGroup="t:missingHead"/>
        <xs:complexType name="c"><xs:sequence>
          <xs:element ref="t:missingElement"/><xs:group ref="t:missingGroup"/></xs:sequence>
          <xs:attribute ref="t:missingAttr"/><xs:attributeGroup ref="t:missingAG"/>
          <xs:attribute ref="xml:lang"/></xs:complexType>
        <xs:simpleType name="d"><xs:restriction base="t:missingBase"/></xs:simpleType>
        <xs:simpleType name="e"><xs:list itemType="nope:x"/></xs:simpleType>
      </xs:schema>"###;
    let mut set = SchemaSet::new();
    set.add_schema(Arc::new(parse_str("file:///bad.xsd", src).unwrap()));
    let errs = set.compile();
    let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
    for needle in [
        "missingType",
        "missingHead",
        "missingElement",
        "missingGroup",
        "missingAttr",
        "missingAG",
        "missingBase",
        "nope:x",
    ] {
        assert!(
            msgs.iter().any(|m| m.contains(needle)),
            "no error for {needle}: {msgs:?}"
        );
    }
    assert!(
        !msgs.iter().any(|m| m.contains("lang")),
        "xml:lang must resolve: {msgs:?}"
    );
    assert_eq!(errs.len(), 8, "{msgs:?}");
}

// ---------------------------------------------------------------------------------------
// Simple types
// ---------------------------------------------------------------------------------------

fn v(set: &SchemaSet, ty: &str, lex: &str) -> bool {
    let q = if let Some(l) = ty.strip_prefix("xs:") {
        QName::new(XS, l)
    } else {
        QName::new(TNS, ty)
    };
    set.validate_simple(&q, lex, None).is_ok()
}

#[test]
fn builtin_lexical_spaces() {
    let s = SchemaSet::new();
    for (ty, good, badv) in [
        (
            "xs:float",
            vec!["1", "-1.5E3", ".5", "5.", "INF", "-INF", "NaN", "1e-50"],
            vec!["+INF", "1.5F", "e5", ".", "1E", "inf", ""],
        ),
        (
            "xs:decimal",
            vec!["+1.0", "-.5", "5.", "  12  "],
            vec!["1e3", ".", "1.2.3", "", "- 1"],
        ),
        (
            "xs:int",
            vec!["2147483647", "-2147483648", "+0"],
            vec!["2147483648", "1.0", ""],
        ),
        ("xs:unsignedByte", vec!["255", "0"], vec!["256", "-1"]),
        ("xs:boolean", vec!["true", "0", " 1 "], vec!["TRUE", "yes"]),
        (
            "xs:date",
            vec![
                "2000-02-29",
                "2000-01-01Z",
                "-0044-03-15",
                "10000-01-01+14:00",
            ],
            vec!["1999-02-29", "2000-1-01", "0000-01-01", "2000-01-01+15:00"],
        ),
        (
            "xs:time",
            vec!["24:00:00", "13:20:00.123-05:00"],
            vec!["24:00:01", "13:60:00", "1:00:00"],
        ),
        (
            "xs:duration",
            vec!["P1Y", "-PT1.5S", "P1DT2H", "PT0S"],
            vec!["P", "PT", "P1.5Y", "P1H", "1Y"],
        ),
        (
            "xs:gMonthDay",
            vec!["--02-29", "--12-31Z"],
            vec!["--02-30", "--13-01"],
        ),
        ("xs:hexBinary", vec!["", "0aFF"], vec!["0", "zz"]),
        (
            "xs:base64Binary",
            vec!["", "AAAA", "AA==", "AAA=", "QU JD"],
            vec!["A", "AB==", "AAB=", "A=AA", "AAAAA==="],
        ),
        (
            "xs:language",
            vec!["en", "en-GB", "i-klingon"],
            vec!["", "toolonglanguage", "en_GB"],
        ),
        ("xs:NCName", vec!["a.b-c", "_x"], vec!["a:b", "1a", ""]),
        ("xs:Name", vec!["a:b", ":x"], vec!["1a", "a b"]),
        ("xs:NMTOKENS", vec!["a b  c", "1"], vec!["", "a,b"]),
        (
            "xs:QName",
            vec!["p:local", "local"],
            vec!["p:", ":x", "a:b:c"],
        ),
        (
            "xs:anyURI",
            vec!["http://x/y?z#f", "rel/path", "", "a b"],
            vec![],
        ),
        ("xs:token", vec![" a  b "], vec![]),
    ] {
        for g in good {
            assert!(v(&s, ty, g), "{ty} should accept {g:?}");
        }
        for b in badv {
            assert!(!v(&s, ty, b), "{ty} should reject {b:?}");
        }
    }
    assert_eq!(
        s.validate_simple(&QName::new(XS, "token"), " a \n b ", None)
            .unwrap(),
        Value::String("a b".into())
    );
    assert_eq!(
        s.validate_simple(&QName::new(XS, "base64Binary"), "QUJD", None)
            .unwrap(),
        Value::Binary(b"ABC".to_vec())
    );
}

#[test]
fn derived_simple_types() {
    let s = schema(
        r###"<xs:simpleType name="code"><xs:restriction base="xs:string">
             <xs:pattern value="[A-Z]{2}\d"/><xs:pattern value="X+"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="code2"><xs:restriction base="t:code"><xs:maxLength value="3"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="ws"><xs:restriction base="xs:string"><xs:whiteSpace value="collapse"/><xs:length value="3"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="color"><xs:restriction base="xs:token">
             <xs:enumeration value="red"/><xs:enumeration value="green"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="dec"><xs:restriction base="xs:decimal"><xs:totalDigits value="3"/>
             <xs:minExclusive value="-1.5"/><xs:enumeration value="1"/><xs:enumeration value="0.25"/><xs:enumeration value="-1"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="ints"><xs:list itemType="xs:int"/></xs:simpleType>
           <xs:simpleType name="ints2"><xs:restriction base="t:ints"><xs:minLength value="2"/><xs:maxLength value="3"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="u"><xs:union memberTypes="xs:int t:color"/></xs:simpleType>
           <xs:simpleType name="u2"><xs:restriction base="t:u"><xs:enumeration value="5"/><xs:enumeration value="red"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="dt"><xs:restriction base="xs:dateTime"><xs:minInclusive value="2000-01-01T00:00:00Z"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="dur"><xs:restriction base="xs:duration"><xs:maxInclusive value="P1M"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="bin"><xs:restriction base="xs:hexBinary"><xs:length value="2"/></xs:restriction></xs:simpleType>
           <xs:simpleType name="fl"><xs:restriction base="xs:float"><xs:enumeration value="NaN"/><xs:enumeration value="1.0"/></xs:restriction></xs:simpleType>"###,
    );
    assert!(
        v(&s, "code", "AB1")
            && v(&s, "code", "XXXX")
            && !v(&s, "code", "ab1")
            && !v(&s, "code", "AB1 ")
    );
    assert!(v(&s, "code2", "XXX") && !v(&s, "code2", "XXXX"));
    assert!(v(&s, "ws", "  a b ") && !v(&s, "ws", "abcd"));
    assert!(v(&s, "color", " red ") && !v(&s, "color", "blue"));
    assert!(
        v(&s, "dec", "1.0") && v(&s, "dec", ".250") && v(&s, "dec", "-1") && !v(&s, "dec", "2")
    );
    assert!(
        v(&s, "ints2", " 1  2 ")
            && !v(&s, "ints2", "1")
            && !v(&s, "ints2", "1 2 3 4")
            && !v(&s, "ints2", "1 x")
    );
    assert_eq!(
        s.validate_simple(&QName::new(TNS, "ints"), "1 2", None)
            .unwrap(),
        Value::List(vec![
            Value::Decimal(crate::Decimal::from_i64(1)),
            Value::Decimal(crate::Decimal::from_i64(2))
        ])
    );
    assert!(v(&s, "u", "7") && v(&s, "u", "green") && !v(&s, "u", "blue"));
    assert!(v(&s, "u2", "5") && v(&s, "u2", "red") && !v(&s, "u2", "green") && !v(&s, "u2", "6"));
    assert!(v(&s, "dt", "2000-01-01T01:00:00+01:00") && !v(&s, "dt", "1999-12-31T23:59:59Z"));
    // untimezoned values within ±14h of the bound are incomparable, hence invalid
    assert!(!v(&s, "dt", "2000-01-01T05:00:00") && v(&s, "dt", "2000-01-02T00:00:00"));
    assert!(
        v(&s, "dur", "P27D")
            && v(&s, "dur", "P1M")
            && !v(&s, "dur", "P32D")
            && !v(&s, "dur", "P30D")
    );
    assert!(v(&s, "bin", "abCD") && !v(&s, "bin", "ab"));
    assert!(v(&s, "fl", "NaN") && v(&s, "fl", "1") && !v(&s, "fl", "2"));
}
