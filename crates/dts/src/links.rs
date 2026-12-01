//! XLink / XBRL 2.1 linkbase constraints (§3.5, §4.3, §4.11, §5.2): simple links, roleRef /
//! arcroleRef, extended-link roles, arcroles, locators, resources and arcs.
//!
//! The same checker serves linkbases (standalone or embedded in schemas) and the `xbrli:xbrl`
//! element of an instance (its roleRefs, arcroleRefs and footnote links).

use crate::fx::{FxHashMap as HashMap, FxHashSet as HashSet};

use crossfoot_core::xml::{resolve_uri, Node};
use crossfoot_core::xsd::XS;
use crossfoot_core::{ns, ConceptKind, Diagnostic, DocId, DocKind, Dts, QName};

use crate::linkbase::{resolve_fragment, resolve_href};

pub const LINKBASE_ARCROLE: &str = "http://www.w3.org/1999/xlink/properties/linkbase";

pub const STANDARD_LABEL_ROLES: &[&str] = &[
    "http://www.xbrl.org/2003/role/label",
    "http://www.xbrl.org/2003/role/terseLabel",
    "http://www.xbrl.org/2003/role/verboseLabel",
    "http://www.xbrl.org/2003/role/positiveLabel",
    "http://www.xbrl.org/2003/role/positiveTerseLabel",
    "http://www.xbrl.org/2003/role/positiveVerboseLabel",
    "http://www.xbrl.org/2003/role/negativeLabel",
    "http://www.xbrl.org/2003/role/negativeTerseLabel",
    "http://www.xbrl.org/2003/role/negativeVerboseLabel",
    "http://www.xbrl.org/2003/role/zeroLabel",
    "http://www.xbrl.org/2003/role/zeroTerseLabel",
    "http://www.xbrl.org/2003/role/zeroVerboseLabel",
    "http://www.xbrl.org/2003/role/totalLabel",
    "http://www.xbrl.org/2003/role/periodStartLabel",
    "http://www.xbrl.org/2003/role/periodEndLabel",
    "http://www.xbrl.org/2003/role/documentation",
    "http://www.xbrl.org/2003/role/definitionGuidance",
    "http://www.xbrl.org/2003/role/disclosureGuidance",
    "http://www.xbrl.org/2003/role/presentationGuidance",
    "http://www.xbrl.org/2003/role/measurementGuidance",
    "http://www.xbrl.org/2003/role/commentaryGuidance",
    "http://www.xbrl.org/2003/role/exampleGuidance",
];

pub const STANDARD_REFERENCE_ROLES: &[&str] = &[
    "http://www.xbrl.org/2003/role/reference",
    "http://www.xbrl.org/2003/role/definitionRef",
    "http://www.xbrl.org/2003/role/disclosureRef",
    "http://www.xbrl.org/2003/role/mandatoryDisclosureRef",
    "http://www.xbrl.org/2003/role/recommendedDisclosureRef",
    "http://www.xbrl.org/2003/role/unspecifiedDisclosureRef",
    "http://www.xbrl.org/2003/role/presentationRef",
    "http://www.xbrl.org/2003/role/measurementRef",
    "http://www.xbrl.org/2003/role/commentaryRef",
    "http://www.xbrl.org/2003/role/exampleRef",
];

pub const STANDARD_LINKBASE_REF_ROLES: &[&str] = &[
    "http://www.xbrl.org/2003/role/calculationLinkbaseRef",
    "http://www.xbrl.org/2003/role/definitionLinkbaseRef",
    "http://www.xbrl.org/2003/role/labelLinkbaseRef",
    "http://www.xbrl.org/2003/role/presentationLinkbaseRef",
    "http://www.xbrl.org/2003/role/referenceLinkbaseRef",
];

const LINK_ROLE: &str = "http://www.xbrl.org/2003/role/link";
const FOOTNOTE_ROLE: &str = "http://www.xbrl.org/2003/role/footnote";

pub fn is_standard_role(r: &str) -> bool {
    r == LINK_ROLE
        || r == FOOTNOTE_ROLE
        || STANDARD_LABEL_ROLES.contains(&r)
        || STANDARD_REFERENCE_ROLES.contains(&r)
        || STANDARD_LINKBASE_REF_ROLES.contains(&r)
}

pub const STANDARD_ARCROLES: &[&str] = &[
    "http://www.xbrl.org/2003/arcrole/essence-alias",
    "http://www.xbrl.org/2003/arcrole/general-special",
    "http://www.xbrl.org/2003/arcrole/requires-element",
    "http://www.xbrl.org/2003/arcrole/similar-tuples",
    LINKBASE_ARCROLE,
    "http://www.xbrl.org/2003/arcrole/concept-label",
    "http://www.xbrl.org/2003/arcrole/concept-reference",
    "http://www.xbrl.org/2003/arcrole/fact-footnote",
    "http://www.xbrl.org/2003/arcrole/parent-child",
    "http://www.xbrl.org/2003/arcrole/summation-item",
];

pub fn is_standard_arcrole(a: &str) -> bool {
    STANDARD_ARCROLES.contains(&a)
}

/// The arc element a standard arcrole belongs on.
pub fn standard_arcrole_arc(a: &str) -> Option<&'static str> {
    Some(match a {
        "http://www.xbrl.org/2003/arcrole/concept-label" => "labelArc",
        "http://www.xbrl.org/2003/arcrole/concept-reference" => "referenceArc",
        "http://www.xbrl.org/2003/arcrole/fact-footnote" => "footnoteArc",
        "http://www.xbrl.org/2003/arcrole/parent-child" => "presentationArc",
        "http://www.xbrl.org/2003/arcrole/summation-item" => "calculationArc",
        "http://www.xbrl.org/2003/arcrole/general-special"
        | "http://www.xbrl.org/2003/arcrole/essence-alias"
        | "http://www.xbrl.org/2003/arcrole/similar-tuples"
        | "http://www.xbrl.org/2003/arcrole/requires-element" => "definitionArc",
        _ => return None,
    })
}

pub const STANDARD_EXT_LINKS: &[&str] = &[
    "definitionLink",
    "calculationLink",
    "presentationLink",
    "labelLink",
    "referenceLink",
    "footnoteLink",
];
const STANDARD_ARCS: &[&str] = &[
    "definitionArc",
    "calculationArc",
    "presentationArc",
    "labelArc",
    "referenceArc",
    "footnoteArc",
];

fn is_std_ext_link(n: Node<'_>) -> bool {
    n.ns() == ns::LINK && STANDARD_EXT_LINKS.contains(&n.local())
}
fn is_std_resource_or_ext_link(n: Node<'_>) -> bool {
    n.ns() == ns::LINK
        && (STANDARD_EXT_LINKS.contains(&n.local())
            || matches!(n.local(), "label" | "footnote" | "reference"))
}
fn is_std_arc(n: Node<'_>) -> bool {
    n.ns() == ns::LINK && STANDARD_ARCS.contains(&n.local())
}
fn is_generic_link(n: Node<'_>) -> bool {
    n.is(ns::GENERIC, "link")
}
fn is_generic_arc(n: Node<'_>) -> bool {
    n.is(ns::GENERIC, "arc")
}

/// An absolute URI: has a scheme.
pub fn is_absolute_uri(s: &str) -> bool {
    crossfoot_core::xml::has_scheme(s.trim())
}

/// XPointer schemes in a fragment (`element(...)xpointer(...)` → `["element","xpointer"]`).
pub fn xpointer_schemes(frag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = frag.trim();
    while let Some(open) = rest.find('(') {
        out.push(rest[..open].trim().to_string());
        let mut depth = 0;
        let mut close = None;
        for (i, c) in rest[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                '^' => {}
                _ => {}
            }
        }
        match close {
            Some(c) => rest = &rest[c + 1..],
            None => break,
        }
    }
    out
}

/// Where a link container lives.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Container {
    /// `link:linkbase` (standalone document or embedded in a schema).
    Linkbase,
    /// `xbrli:xbrl` of an XML instance.
    Instance,
}

pub struct LinkChecker<'a> {
    pub dts: &'a Dts,
    pub diags: Vec<Diagnostic>,
}

fn err(code: &str, msg: impl Into<String>, n: Node<'_>) -> Diagnostic {
    Diagnostic::error(code, msg).at(n)
}

impl<'a> LinkChecker<'a> {
    pub fn new(dts: &'a Dts) -> Self {
        LinkChecker {
            dts,
            diags: Vec::new(),
        }
    }

    fn push(&mut self, d: Diagnostic) {
        self.diags.push(d);
    }

    /// Check the href's XPointer schemes (§3.5.4: only shorthand and element()).
    fn check_href_scheme(&mut self, n: Node<'_>, href: &str) {
        if let Some(i) = href.find('#') {
            let frag = &href[i + 1..];
            if frag.contains('(') {
                for s in xpointer_schemes(frag) {
                    if s != "element" {
                        self.push(err(
                            "xbrl.3.5.4:hrefScheme",
                            format!("href {} uses unsupported XPointer scheme {}", href, s),
                            n,
                        ));
                        break;
                    }
                }
            }
        }
    }

    /// Simple-link checks shared by schemaRef, linkbaseRef, roleRef and arcroleRef (§3.5.1).
    pub fn check_simple_link(&mut self, n: Node<'_>) {
        if n.attr(ns::XLINK, "type") != Some("simple") {
            self.push(err(
                "xbrl.3.5.1.1:simpleLinkType",
                format!("{} must have xlink:type=\"simple\"", n.name().lexical()),
                n,
            ));
        }
        match n.attr(ns::XLINK, "href") {
            None => self.push(err(
                "xbrl.3.5.1.2:simpleLinkHref",
                format!("{} is missing xlink:href", n.name().lexical()),
                n,
            )),
            Some(h) if h.trim().is_empty() || h.contains("xpointer(") => self.push(err(
                "xbrl.3.5.1.2:simpleLinkHref",
                format!("{} has an invalid xlink:href {}", n.name().lexical(), h),
                n,
            )),
            Some(h) => self.check_href_scheme(n, h),
        }
        if n.attr(ns::XLINK, "role") == Some("") {
            self.push(err(
                "xbrl.3.5.1.3:emptySimpleLinkRole",
                "simple link role is empty",
                n,
            ));
        }
        if n.attr(ns::XLINK, "arcrole") == Some("") {
            self.push(err(
                "xbrl.3.5.1.4:emptyXlinkArcrole",
                "simple link arcrole is empty",
                n,
            ));
        }
    }

    /// `link:linkbaseRef` (§4.3): arcrole, role, and the target must be a linkbase whose
    /// extended links match the role.
    pub fn check_linkbase_ref(&mut self, n: Node<'_>) {
        self.check_simple_link(n);
        if n.attr(ns::XLINK, "arcrole") != Some(LINKBASE_ARCROLE) {
            self.push(err(
                "xbrl.4.3.3:linkbaseRefArcrole",
                "linkbaseRef must have the linkbase arcrole",
                n,
            ));
        }
        let role = n.attr(ns::XLINK, "role").map(str::trim);
        if let Some(r) = role {
            if is_standard_role(r) && !STANDARD_LINKBASE_REF_ROLES.contains(&r) {
                self.push(err(
                    "xbrl.4.3.4:linkbaseRefRole",
                    format!("standard role {} is not allowed on linkbaseRef", r),
                    n,
                ));
            }
        }
        let Some(h) = n.attr(ns::XLINK, "href") else {
            return;
        };
        let href = resolve_uri(&n.base_uri(), h);
        let target = resolve_href(self.dts, &href);
        let Some((d, t)) = target else { return }; // unresolvable: reported by discovery
        let tnode = self.dts.node(d, t);
        if !tnode.is(ns::LINK, "linkbase") {
            self.push(err(
                "xbrl.4.3.2:linkbaseRefHref",
                format!(
                    "linkbaseRef {} does not identify a link:linkbase element",
                    h
                ),
                n,
            ));
            return;
        }
        let expected = match role {
            Some("http://www.xbrl.org/2003/role/calculationLinkbaseRef") => Some("calculationLink"),
            Some("http://www.xbrl.org/2003/role/definitionLinkbaseRef") => Some("definitionLink"),
            Some("http://www.xbrl.org/2003/role/presentationLinkbaseRef") => {
                Some("presentationLink")
            }
            Some("http://www.xbrl.org/2003/role/labelLinkbaseRef") => Some("labelLink"),
            Some("http://www.xbrl.org/2003/role/referenceLinkbaseRef") => Some("referenceLink"),
            _ => None,
        };
        if let Some(exp) = expected {
            for l in tnode.elements() {
                if l.attr(ns::XLINK, "type") == Some("extended") && !l.is(ns::LINK, exp) {
                    self.push(err(
                        "xbrl.4.3.4:linkbaseRefLinks",
                        format!(
                            "linkbaseRef {} with role {} targets a linkbase containing {}",
                            h,
                            role.unwrap_or(""),
                            l.name().lexical()
                        ),
                        n,
                    ));
                    break;
                }
            }
        }
    }

    /// `link:schemaRef` (§4.2.2): must identify an xs:schema.
    pub fn check_schema_ref(&mut self, n: Node<'_>) {
        self.check_simple_link(n);
        let Some(h) = n.attr(ns::XLINK, "href") else {
            return;
        };
        let href = resolve_uri(&n.base_uri(), h);
        if let Some((d, t)) = resolve_href(self.dts, &href) {
            if !self.dts.node(d, t).is(XS, "schema") {
                self.push(err(
                    "xbrl.4.2.2:schemaRefHref",
                    format!("schemaRef {} does not identify an xsd:schema element", h),
                    n,
                ));
            }
        }
    }

    /// Check a link container: its roleRefs / arcroleRefs, simple links and extended links.
    pub fn check_container(&mut self, container: Node<'_>, kind: Container) {
        let mut role_refs: HashMap<String, ()> = HashMap::default();
        let mut arcrole_refs: HashMap<String, ()> = HashMap::default();
        for c in container.elements() {
            if c.ns() != ns::LINK {
                continue;
            }
            let (is_role, uri_attr) = match c.local() {
                "roleRef" => (true, "roleURI"),
                "arcroleRef" => (false, "arcroleURI"),
                _ => continue,
            };
            self.check_simple_link(c);
            let sect = if is_role {
                "xbrl.3.5.2.4.5"
            } else {
                "xbrl.3.5.2.5.5"
            };
            let what = c.local();
            let uri = c.att(uri_attr).unwrap_or("").trim().to_string();
            let refs = if is_role {
                &mut role_refs
            } else {
                &mut arcrole_refs
            };
            if uri.is_empty() {
                self.diags.push(err(
                    &format!("{}:{}Missing", sect, what),
                    format!("{} has no {}", what, uri_attr),
                    c,
                ));
                continue;
            }
            if refs.contains_key(&uri) {
                self.diags.push(err(
                    &format!("{}:{}Duplicate", sect, what),
                    format!("{} is duplicated for {}", what, uri),
                    c,
                ));
                continue;
            }
            refs.insert(uri.clone(), ());
            let defs: Vec<(DocId, crossfoot_core::NodeId)> = if is_role {
                self.dts
                    .role_types
                    .get(uri.as_str())
                    .map(|v| v.iter().map(|r| (r.doc, r.node)).collect())
                    .unwrap_or_default()
            } else {
                self.dts
                    .arcrole_types
                    .get(uri.as_str())
                    .map(|v| v.iter().map(|r| (r.doc, r.node)).collect())
                    .unwrap_or_default()
            };
            if defs.is_empty() {
                self.diags.push(err(
                    &format!("{}:{}NotDefined", sect, what),
                    format!("{} {} is not defined in the DTS", what, uri),
                    c,
                ));
                continue;
            }
            if let Some(h) = c.attr(ns::XLINK, "href") {
                let href = resolve_uri(&c.base_uri(), h);
                let t = resolve_href(self.dts, &href);
                if !t.map(|t| defs.contains(&t)).unwrap_or(false) {
                    self.diags.push(err(
                        &format!("{}:{}Mismatch", sect, what),
                        format!(
                            "{} {} href {} does not identify its definition",
                            what, uri, h
                        ),
                        c,
                    ));
                }
            }
        }
        for c in container.elements() {
            if c.ns() == ns::LINK {
                match c.local() {
                    "linkbaseRef" if kind == Container::Instance => self.check_linkbase_ref(c),
                    "schemaRef" if kind == Container::Instance => self.check_schema_ref(c),
                    _ => {}
                }
            }
            if c.attr(ns::XLINK, "type") == Some("extended") {
                self.check_extended_link(c, kind, &role_refs, &arcrole_refs);
            }
        }
    }

    fn check_role(&mut self, n: Node<'_>, role: &str, role_refs: &HashMap<String, ()>) {
        let std_el = is_std_resource_or_ext_link(n);
        let generic = is_generic_link(n);
        let ext = n.attr(ns::XLINK, "type") == Some("extended");
        if role.is_empty() {
            if ext && std_el {
                self.push(err(
                    "xbrl.3.5.3.3:emptyStdExtLinkRole",
                    "standard extended link role is empty",
                    n,
                ));
            }
            return;
        }
        if !is_absolute_uri(role) {
            if std_el {
                self.push(err(
                    "xbrl.3.5.2.4:roleNotAbsolute",
                    format!("role {} is not absolute", role),
                    n,
                ));
            } else if generic {
                self.push(err(
                    "xbrlgene:nonAbsoluteLinkRoleURI",
                    format!("generic link role {} is not absolute", role),
                    n,
                ));
            }
            return;
        }
        if is_standard_role(role) {
            if n.ns() == ns::LINK {
                let (code, allowed): (&str, &[&str]) = match n.local() {
                    "definitionLink" | "calculationLink" | "presentationLink" | "labelLink"
                    | "referenceLink" | "footnoteLink" => ("xbrl.3.5.3", &[LINK_ROLE]),
                    "label" => ("xbrl.5.2.2.2.2", STANDARD_LABEL_ROLES),
                    "reference" => ("xbrl.5.2.3.2.1", STANDARD_REFERENCE_ROLES),
                    "footnote" => ("xbrl.4.11.1.2", &[FOOTNOTE_ROLE]),
                    "linkbaseRef" => ("xbrl.4.3.4", STANDARD_LINKBASE_REF_ROLES),
                    "loc" => ("xbrl.3.5.3.7", &[]),
                    _ => ("xbrl.5.1.3", &[]),
                };
                if !allowed.contains(&role) {
                    self.push(err(
                        code,
                        format!(
                            "standard role {} is not defined for {}",
                            role,
                            n.name().lexical()
                        ),
                        n,
                    ));
                }
            }
            return;
        }
        // custom role
        if !std_el && !generic {
            return;
        }
        if !role_refs.contains_key(role) {
            if std_el {
                self.push(err(
                    "xbrl.3.5.2.4:missingRoleRef",
                    format!("role {} is missing a roleRef", role),
                    n,
                ));
            } else {
                self.push(err(
                    "xbrlgene:missingRoleRefForLinkRole",
                    format!("generic link role {} is missing a roleRef", role),
                    n,
                ));
            }
        }
        let used_ok = self
            .dts
            .role_types
            .get(role)
            .and_then(|v| v.first())
            .map(|rt| rt.used_on.iter().any(|q| q == n.name()))
            .unwrap_or(false);
        if !used_ok {
            if std_el {
                self.push(err(
                    "xbrl.5.1.3.4:custRoleUsedOn",
                    format!(
                        "role {} is not declared usedOn {}",
                        role,
                        n.name().lexical()
                    ),
                    n,
                ));
            } else {
                self.push(err(
                    "xbrlgene:missingLinkRoleUsedOnValue",
                    format!(
                        "generic link role {} is not declared usedOn {}",
                        role,
                        n.name().lexical()
                    ),
                    n,
                ));
            }
        }
    }

    fn check_arcrole(
        &mut self,
        arc: Node<'_>,
        link: Node<'_>,
        arcrole: &str,
        arcrole_refs: &HashMap<String, ()>,
    ) {
        let std = is_std_arc(arc) && is_std_resource_or_ext_link(link);
        let generic = is_generic_arc(arc);
        if arcrole.is_empty() || !is_absolute_uri(arcrole) {
            if std {
                self.push(err(
                    "xbrl.3.5.2.5:arcroleNotAbsolute",
                    format!("arcrole {} is not absolute", arcrole),
                    arc,
                ));
            } else if generic {
                self.push(err(
                    "xbrlgene:nonAbsoluteArcRoleURI",
                    format!("generic arc arcrole {} is not absolute", arcrole),
                    arc,
                ));
            }
            return;
        }
        if !is_standard_arcrole(arcrole) {
            if !arcrole_refs.contains_key(arcrole) {
                if std {
                    self.push(err(
                        "xbrl.3.5.2.5:missingArcroleRef",
                        format!("arcrole {} is missing an arcroleRef", arcrole),
                        arc,
                    ));
                } else if generic {
                    self.push(err(
                        "xbrlgene:missingRoleRefForArcRole",
                        format!("generic arc arcrole {} is missing an arcroleRef", arcrole),
                        arc,
                    ));
                }
            }
            let used_ok = self
                .dts
                .arcrole_types
                .get(arcrole)
                .and_then(|v| v.first())
                .map(|rt| rt.used_on.iter().any(|q| q == arc.name()))
                .unwrap_or(false);
            if !used_ok {
                if std {
                    self.push(err(
                        "xbrl.5.1.4.5:custArcroleUsedOn",
                        format!(
                            "arcrole {} is not declared usedOn {}",
                            arcrole,
                            arc.name().lexical()
                        ),
                        arc,
                    ));
                } else if generic {
                    self.push(err(
                        "xbrlgene:missingArcRoleUsedOnValue",
                        format!(
                            "generic arc arcrole {} is not declared usedOn {}",
                            arcrole,
                            arc.name().lexical()
                        ),
                        arc,
                    ));
                }
            }
        } else if is_std_arc(arc) {
            if let Some(el) = standard_arcrole_arc(arcrole) {
                if el != arc.local() {
                    self.push(err(
                        "xbrl.5.1.4.5:custArcroleUsedOn",
                        format!(
                            "standard arcrole {} used on {}",
                            arcrole,
                            arc.name().lexical()
                        ),
                        arc,
                    ));
                }
            }
        }
    }

    fn check_extended_link(
        &mut self,
        link: Node<'_>,
        kind: Container,
        role_refs: &HashMap<String, ()>,
        arcrole_refs: &HashMap<String, ()>,
    ) {
        let std_link = is_std_ext_link(link);
        match link.attr(ns::XLINK, "role") {
            Some(r) => self.check_role(link, r.trim(), role_refs),
            None => {
                if std_link {
                    self.push(err(
                        "xbrl.3.5.3.3:extLinkRoleMissing",
                        format!("{} is missing xlink:role", link.name().lexical()),
                        link,
                    ));
                }
            }
        }
        // labels of locators / resources
        let mut loc_labels: HashMap<&str, Vec<Node<'_>>> = HashMap::default();
        let mut res_labels: HashMap<&str, Vec<Node<'_>>> = HashMap::default();
        let mut arcs: Vec<Node<'_>> = Vec::new();
        let mut loc_targets: Vec<(Node<'_>, &str)> = Vec::new();
        for c in link.elements() {
            let t = c.attr(ns::XLINK, "type");
            match t {
                Some("locator") => {
                    if std_link && !c.is(ns::LINK, "loc") {
                        let sect = link_section(link.local());
                        self.push(err(
                            &format!("xbrl.{}:customLocator", sect),
                            format!(
                                "{} is a custom locator in a standard {}",
                                c.name().lexical(),
                                link.local()
                            ),
                            c,
                        ));
                    }
                    if c.is(ns::LINK, "loc") {
                        if let Some(r) = c.attr(ns::XLINK, "role") {
                            self.check_role(c, r.trim(), role_refs);
                        }
                    }
                    match c.attr(ns::XLINK, "label") {
                        Some(l) => loc_labels.entry(l).or_default().push(c),
                        None => self.push(err(
                            "xbrl.3.5.3.7.3:linkLocLabel",
                            "locator is missing xlink:label",
                            c,
                        )),
                    }
                    match c.attr(ns::XLINK, "href") {
                        None => self.push(err(
                            "xbrl.3.5.3.7.2:linkLocHref",
                            "locator is missing xlink:href",
                            c,
                        )),
                        Some(h) => {
                            self.check_href_scheme(c, h);
                            if c.is(ns::LINK, "loc") && link.ns() == ns::LINK {
                                loc_targets.push((c, h));
                            }
                        }
                    }
                }
                Some("resource") => {
                    match c.attr(ns::XLINK, "label") {
                        Some(l) if !l.is_empty() => res_labels.entry(l).or_default().push(c),
                        _ => self.push(err(
                            "xbrl.3.5.3.8.2:resourceLabel",
                            format!("{} is missing xlink:label", c.name().lexical()),
                            c,
                        )),
                    }
                    if let Some(r) = c.attr(ns::XLINK, "role") {
                        self.check_role(c, r.trim(), role_refs);
                    }
                    if c.ns() == ns::LINK {
                        match c.local() {
                            "label" if c.lang().is_none() => {
                                self.push(err(
                                    "xbrl.5.2.2.2.1:labelLang",
                                    "label is missing xml:lang",
                                    c,
                                ));
                            }
                            "footnote" if c.lang().is_none() => {
                                self.push(err(
                                    "xbrl.4.11.1.2.1:footnoteLang",
                                    "footnote is missing xml:lang",
                                    c,
                                ));
                            }
                            _ => {}
                        }
                    }
                    if std_link {
                        let ok = match link.local() {
                            "labelLink" => c.is(ns::LINK, "label"),
                            "referenceLink" => c.is(ns::LINK, "reference"),
                            "footnoteLink" => c.is(ns::LINK, "footnote"),
                            _ => false,
                        };
                        if !ok {
                            self.push(err(
                                "xbrl.5.2:resourceInStandardLink",
                                format!(
                                    "resource {} is not allowed in {}",
                                    c.name().lexical(),
                                    link.local()
                                ),
                                c,
                            ));
                        }
                    }
                }
                Some("arc") => arcs.push(c),
                Some("title") | None => {
                    if t.is_none()
                        && !(c.ns() == ns::LINK && c.local() == "documentation")
                        && std_link
                    {
                        self.push(err(
                            "xbrl.3.5.3.8.1:resourceType",
                            format!(
                                "{} in an extended link has no xlink:type",
                                c.name().lexical()
                            ),
                            c,
                        ));
                    }
                }
                Some(other) => {
                    if !matches!(other, "simple" | "extended" | "none") {
                        self.push(err(
                            "xlink:type",
                            format!("invalid xlink:type {}", other),
                            c,
                        ));
                    } else if std_link {
                        self.push(err(
                            "xbrl.3.5.3.8.1:resourceType",
                            format!(
                                "{} has xlink:type {} inside an extended link",
                                c.name().lexical(),
                                other
                            ),
                            c,
                        ));
                    }
                }
            }
        }
        let mut from_to: HashSet<(&str, &str)> = HashSet::default();
        // locators that are the target of (prohibiting) label / reference arcs must
        // identify a label / reference resource (§5.2.2.3, §5.2.3.3)
        let mut remote_res: HashSet<&str> = HashSet::default();
        for arc in arcs {
            let from = arc.attr(ns::XLINK, "from");
            let to = arc.attr(ns::XLINK, "to");
            match arc.attr(ns::XLINK, "arcrole") {
                Some(a) => self.check_arcrole(arc, link, a.trim(), arcrole_refs),
                None => {
                    if is_std_arc(arc) {
                        self.push(err(
                            "xbrl.3.5.3.9.4:arcroleMissing",
                            format!("{} is missing xlink:arcrole", arc.name().lexical()),
                            arc,
                        ));
                    }
                }
            }
            if std_link {
                let exp = match link.local() {
                    "labelLink" => "labelArc",
                    "referenceLink" => "referenceArc",
                    "presentationLink" => "presentationArc",
                    "calculationLink" => "calculationArc",
                    "definitionLink" => "definitionArc",
                    _ => "footnoteArc",
                };
                if !arc.is(ns::LINK, exp)
                    && !self
                        .dts
                        .schemas
                        .in_substitution_group(arc.name(), &QName::new(ns::LINK, exp))
                {
                    self.push(err(
                        "xbrl.5.2:arcInStandardLink",
                        format!(
                            "arc {} is not allowed in {}",
                            arc.name().lexical(),
                            link.local()
                        ),
                        arc,
                    ));
                }
            }
            let (Some(from), Some(to)) = (from, to) else {
                let which = if from.is_none() { "arcFrom" } else { "arcTo" };
                self.push(err(
                    &format!("xbrl.3.5.3.9.2:{}", which),
                    format!("{} is missing xlink:from or xlink:to", arc.name().lexical()),
                    arc,
                ));
                continue;
            };
            if !from_to.insert((from, to)) {
                self.push(err(
                    "xlink:dupArcs",
                    format!(
                        "duplicate arcs from {} to {} in one extended link",
                        from, to
                    ),
                    arc,
                ));
            }
            let from_ok = loc_labels.contains_key(from) || res_labels.contains_key(from);
            let to_ok = loc_labels.contains_key(to) || res_labels.contains_key(to);
            if !from_ok {
                self.push(err(
                    "xbrl.3.5.3.9.2:arcResource",
                    format!("arc from label {} has no locator or resource", from),
                    arc,
                ));
            }
            if !to_ok {
                self.push(err(
                    "xbrl.3.5.3.9.3:arcResource",
                    format!("arc to label {} has no locator or resource", to),
                    arc,
                ));
            }
            let arcrole = arc.attr(ns::XLINK, "arcrole").unwrap_or("").trim();
            if arc.is(ns::LINK, "footnoteArc") && arcrole == crossfoot_core::arcrole::FACT_FOOTNOTE
            {
                if !loc_labels.contains_key(from) {
                    self.push(err(
                        "xbrl.4.11.1.3.1:factFootnoteArcFrom",
                        format!("fact-footnote arc from {} is not a locator", from),
                        arc,
                    ));
                }
                let to_is_footnote = res_labels
                    .get(to)
                    .map(|v| v.iter().all(|r| r.is(ns::LINK, "footnote")))
                    .unwrap_or(false);
                if !to_is_footnote {
                    self.push(err(
                        "xbrl.4.11.1.3.1:factFootnoteArcTo",
                        format!("fact-footnote arc to {} is not a footnote", to),
                        arc,
                    ));
                }
            }
            // labelArc / referenceArc to a remote resource must be prohibiting (§5.2.2.3, §5.2.3.3)
            if arc.ns() == ns::LINK
                && matches!(arc.local(), "labelArc" | "referenceArc")
                && loc_labels.contains_key(to)
            {
                remote_res.insert(to);
            }
            if arc.ns() == ns::LINK
                && matches!(arc.local(), "labelArc" | "referenceArc")
                && loc_labels.contains_key(to)
                && arc.att("use").map(str::trim) != Some("prohibited")
            {
                let code = if arc.local() == "labelArc" {
                    "xbrl.5.2.2.3:labelArcRemoteResource"
                } else {
                    "xbrl.5.2.3.3:referenceArcRemoteResource"
                };
                self.push(err(
                    code,
                    format!(
                        "{} to remote resource {} must be prohibiting",
                        arc.local(),
                        to
                    ),
                    arc,
                ));
            }
            for (name, v) in [
                ("show", arc.attr(ns::XLINK, "show")),
                ("actuate", arc.attr(ns::XLINK, "actuate")),
            ] {
                if let Some(v) = v {
                    let ok = match name {
                        "show" => matches!(v, "new" | "replace" | "embed" | "other" | "none"),
                        _ => matches!(v, "onLoad" | "onRequest" | "other" | "none"),
                    };
                    if !ok {
                        self.push(err(
                            &format!("xlink:{}", name),
                            format!("invalid xlink:{} {}", name, v),
                            arc,
                        ));
                    }
                }
            }
        }
        for (loc, h) in loc_targets {
            let remote = loc
                .attr(ns::XLINK, "label")
                .map(|l| remote_res.contains(l))
                .unwrap_or(false);
            self.check_loc_target(loc, link, h, kind, remote);
        }
    }

    /// Locator targets per link type (§5.2.x.1, §4.11.1.1).
    fn check_loc_target(
        &mut self,
        loc: Node<'_>,
        link: Node<'_>,
        h: &str,
        kind: Container,
        remote_resource: bool,
    ) {
        let href = resolve_uri(&loc.base_uri(), h);
        let sect = link_section(link.local());
        if kind == Container::Instance || link.local() == "footnoteLink" {
            // must be an item or tuple in the same instance document
            let (uri, frag) = match href.find('#') {
                Some(i) => (&href[..i], &href[i + 1..]),
                None => (href.as_str(), ""),
            };
            let same_doc = uri == &*loc.doc.uri || uri.is_empty();
            let target = if same_doc {
                if frag.is_empty() {
                    loc.doc.document_element().map(|n| n.id)
                } else {
                    resolve_fragment(loc.doc, frag)
                }
            } else {
                None
            };
            let ok = match target {
                Some(t) => {
                    let tn = loc.doc.node(t);
                    let in_root = tn.parent_element().is_some();
                    in_root
                        && self
                            .dts
                            .concept(tn.name())
                            .map(|c| {
                                matches!(
                                    c.kind,
                                    ConceptKind::Item
                                        | ConceptKind::Tuple
                                        | ConceptKind::Hypercube
                                        | ConceptKind::Dimension
                                )
                            })
                            .unwrap_or(false)
                }
                None => false,
            };
            if !ok {
                if !same_doc {
                    self.push(err(
                        "xbrl.4.11.1.1:instanceLoc",
                        format!(
                            "footnote locator href {} is not an element in the same instance",
                            h
                        ),
                        loc,
                    ));
                } else {
                    self.push(err(
                        "xbrl.4.11.1.1:footnoteLinkLocTarget",
                        format!(
                            "footnoteLink locator href {} must identify an item or tuple",
                            h
                        ),
                        loc,
                    ));
                }
            }
            return;
        }
        let Some((d, t)) = resolve_href(self.dts, &href) else {
            return;
        };
        let tn = self.dts.node(d, t);
        let doc_kind = self.dts.doc(d).kind;
        if !matches!(doc_kind, DocKind::Schema | DocKind::Linkbase) {
            self.push(err(
                "xbrl.3.5.3.7.2:instanceLocInDTS",
                format!(
                    "locator href {} does not identify an element in a DTS schema or linkbase",
                    h
                ),
                loc,
            ));
            return;
        }
        let ok = match link.local() {
            "labelLink" if remote_resource => tn.is(ns::LINK, "label"),
            "referenceLink" if remote_resource => tn.is(ns::LINK, "reference"),
            "labelLink" => tn.is(XS, "element") || tn.is(ns::LINK, "label"),
            "referenceLink" => tn.is(XS, "element") || tn.is(ns::LINK, "reference"),
            "calculationLink" | "definitionLink" | "presentationLink" => tn.is(XS, "element"),
            _ => true,
        };
        if !ok {
            self.push(err(
                &format!("xbrl.{}:{}LocTarget", sect, link.local()),
                format!(
                    "{} locator href {} must identify a concept{}",
                    link.local(),
                    h,
                    if link.local() == "labelLink" {
                        " or label"
                    } else if link.local() == "referenceLink" {
                        " or reference"
                    } else {
                        ""
                    }
                ),
                loc,
            ));
        }
    }
}

pub fn link_section(local: &str) -> &'static str {
    match local {
        "labelLink" => "5.2.2.1",
        "referenceLink" => "5.2.3.1",
        "calculationLink" => "5.2.5.1",
        "definitionLink" => "5.2.6.1",
        "presentationLink" => "5.2.4.1",
        "footnoteLink" => "4.11.1.1",
        _ => "3.5.3",
    }
}

/// Check the link structures of an XML instance's `xbrli:xbrl` element (roleRefs,
/// arcroleRefs, schemaRefs, linkbaseRefs, footnote links).
pub fn check_instance_links(dts: &Dts, root: Node<'_>) -> Vec<Diagnostic> {
    let mut c = LinkChecker::new(dts);
    c.check_container(root, Container::Instance);
    c.diags
}
