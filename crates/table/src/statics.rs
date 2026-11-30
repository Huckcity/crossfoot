//! Static validation of table linkbases (`xbrlte:*` errors detectable without an instance).

use std::collections::{BTreeMap, BTreeSet};

use crossfoot_core::{ConceptKind, Diagnostic, Dts, Endpoint, Node, ResourceId};

use crate::aspects::Aspect;
use crate::defn::{self, DefKind, Model, FORMULA_NS, TABLE_NS, VARIABLE_NS};

const FILTER_NS: &[&str] = &[
    "http://xbrl.org/2008/filter/concept",
    "http://xbrl.org/2008/filter/period",
    "http://xbrl.org/2008/filter/entity",
    "http://xbrl.org/2008/filter/unit",
    "http://xbrl.org/2008/filter/dimension",
    "http://xbrl.org/2008/filter/general",
    "http://xbrl.org/2008/filter/value",
    "http://xbrl.org/2008/filter/match",
    "http://xbrl.org/2008/filter/tuple",
    "http://xbrl.org/2008/filter/boolean",
    "http://xbrl.org/2010/filter/aspect-cover",
    "http://xbrl.org/2010/filter/concept-relation",
    "http://xbrl.org/2008/filter/segment-scenario",
    "http://xbrl.org/2008/filter/relative",
];

fn el_of(dts: &Dts, e: &Endpoint) -> Option<(String, String)> {
    match e {
        Endpoint::Resource(r) => {
            let el = &dts.resource(*r).element;
            Some((el.ns.to_string(), el.local.to_string()))
        }
        Endpoint::Element(d, n) => {
            let node = dts.node(*d, *n);
            Some((node.ns().to_string(), node.local().to_string()))
        }
        Endpoint::Concept(_) => None,
    }
}

fn is_table(e: &Option<(String, String)>, locals: &[&str]) -> bool {
    matches!(e, Some((ns, l)) if ns == TABLE_NS && locals.contains(&l.as_str()))
}

const DEF_NODES: &[&str] = &[
    "ruleNode",
    "conceptRelationshipNode",
    "dimensionRelationshipNode",
    "aspectNode",
];

fn is_filter(e: &Option<(String, String)>) -> bool {
    matches!(e, Some((ns, _)) if FILTER_NS.contains(&ns.as_str()))
}

/// Aspects covered by the rules of a rule node / rule set element (without evaluation).
pub fn rule_aspects(n: Node<'_>) -> Vec<Aspect> {
    let mut out = Vec::new();
    for r in n.elements().filter(|e| e.ns() == FORMULA_NS) {
        let a = match r.local() {
            "concept" => Aspect::Concept,
            "entityIdentifier" => Aspect::Entity,
            "period" => Aspect::Period,
            "unit" => Aspect::Unit,
            "explicitDimension" | "typedDimension" => {
                match r
                    .att("dimension")
                    .and_then(|d| r.resolve_qname(d.trim(), true))
                {
                    Some(q) => Aspect::Dim(q),
                    None => continue,
                }
            }
            "occEmpty" | "occFragments" | "occXpath" => {
                if r.att("occ").map(|s| s.trim()) == Some("segment") {
                    Aspect::Segment
                } else {
                    Aspect::Scenario
                }
            }
            _ => continue,
        };
        out.push(a);
    }
    out
}

/// Aspects a definition node covers.
pub fn node_aspects(dts: &Dts, m: &Model, r: ResourceId) -> BTreeSet<Aspect> {
    let mut out = BTreeSet::new();
    let Some(dn) = m.nodes.get(&r) else {
        return out;
    };
    let n = dts.resource_node(r);
    match dn.kind {
        DefKind::Rule => {
            out.extend(rule_aspects(n));
            for rs in n.elements_named(TABLE_NS, "ruleSet") {
                out.extend(rule_aspects(rs));
            }
        }
        DefKind::ConceptRel => {
            out.insert(Aspect::Concept);
        }
        DefKind::DimRel => {
            if let Some(q) = n
                .first_element_named(TABLE_NS, "dimension")
                .and_then(|c| c.resolve_qname(c.string_value().trim(), true))
            {
                out.insert(Aspect::Dim(q));
            }
        }
        DefKind::Aspect => {
            if let Some(ae) = n.elements().find(|e| e.ns() == TABLE_NS) {
                match ae.local() {
                    "conceptAspect" => {
                        out.insert(Aspect::Concept);
                    }
                    "unitAspect" => {
                        out.insert(Aspect::Unit);
                    }
                    "entityIdentifierAspect" => {
                        out.insert(Aspect::Entity);
                    }
                    "periodAspect" => {
                        out.insert(Aspect::Period);
                    }
                    "dimensionAspect" => {
                        if let Some(q) = ae.resolve_qname(ae.string_value().trim(), true) {
                            out.insert(Aspect::Dim(q));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

fn subtree(m: &Model, r: ResourceId, out: &mut Vec<ResourceId>, depth: usize) {
    if out.contains(&r) || depth > 64 {
        return;
    }
    out.push(r);
    if let Some(dn) = m.nodes.get(&r) {
        for c in &dn.children {
            subtree(m, *c, out, depth + 1);
        }
    }
}

pub fn breakdown_aspects(dts: &Dts, m: &Model, b: ResourceId) -> BTreeSet<Aspect> {
    let mut nodes = Vec::new();
    if let Some(bd) = m.breakdowns.get(&b) {
        for c in &bd.children {
            subtree(m, *c, &mut nodes, 0);
        }
    }
    let mut out = BTreeSet::new();
    for n in nodes {
        out.extend(node_aspects(dts, m, n));
    }
    out
}

fn check_rules(dts: &Dts, n: Node<'_>, diags: &mut Vec<Diagnostic>) {
    let mut seen: BTreeMap<Aspect, usize> = BTreeMap::new();
    for a in rule_aspects(n) {
        *seen.entry(a).or_default() += 1;
    }
    if seen.values().any(|c| *c > 1) {
        diags.push(
            Diagnostic::error(
                "xbrlte:multipleValuesForAspect",
                "a rule set has several rules for one aspect",
            )
            .at(n),
        );
    }
    for r in n.elements() {
        if r.ns() == TABLE_NS && r.local() == "ruleSet" {
            continue;
        }
        if r.ns() != FORMULA_NS {
            diags.push(
                Diagnostic::error(
                    "xbrlte:unrecognisedAspectRule",
                    format!("unrecognised aspect rule {}", r.name()),
                )
                .at(r),
            );
            continue;
        }
        let incomplete = match r.local() {
            "concept" => {
                r.first_element_named(FORMULA_NS, "qname").is_none()
                    && r.first_element_named(FORMULA_NS, "qnameExpression")
                        .is_none()
            }
            "explicitDimension" => {
                r.first_element_named(FORMULA_NS, "member").is_none()
                    && r.first_element_named(FORMULA_NS, "omit").is_none()
            }
            "typedDimension" => !r
                .elements()
                .any(|c| matches!(c.local(), "xpath" | "value" | "omit")),
            "period" => !r
                .elements()
                .any(|c| matches!(c.local(), "forever" | "instant" | "duration")),
            "entityIdentifier" => r.att("scheme").is_none() || r.att("value").is_none(),
            "unit" => {
                !r.elements()
                    .any(|c| matches!(c.local(), "multiplyBy" | "divideBy"))
                    && !matches!(r.att("augment").map(|s| s.trim()), Some("true") | Some("1"))
            }
            _ => false,
        };
        if incomplete {
            diags.push(
                Diagnostic::error(
                    "xbrlte:incompleteAspectRule",
                    format!("incomplete {} rule", r.local()),
                )
                .at(r),
            );
        }
        match r.local() {
            "concept" => {
                if let Some(q) = r
                    .first_element_named(FORMULA_NS, "qname")
                    .and_then(|c| c.resolve_qname(c.string_value().trim(), true))
                {
                    let ok = dts
                        .concept(&q)
                        .map(|c| c.kind == ConceptKind::Item)
                        .unwrap_or(false);
                    if !ok {
                        diags.push(
                            Diagnostic::error(
                                "xbrlte:invalidQNameAspectValue",
                                format!("{} is not a primary item", q),
                            )
                            .at(r),
                        );
                    }
                }
            }
            "explicitDimension" => {
                if let Some(q) = r
                    .first_element_named(FORMULA_NS, "member")
                    .and_then(|m| m.first_element_named(FORMULA_NS, "qname"))
                    .and_then(|c| c.resolve_qname(c.string_value().trim(), true))
                {
                    let ok = dts
                        .concept(&q)
                        .map(|c| c.kind == ConceptKind::Item)
                        .unwrap_or(false);
                    if !ok {
                        diags.push(
                            Diagnostic::error(
                                "xbrlte:invalidQNameAspectValue",
                                format!("{} is not a domain member", q),
                            )
                            .at(r),
                        );
                    }
                }
            }
            "occFragments"
                if r.elements()
                    .any(|c| &*c.name().ns == crossfoot_core::ns::XBRLDI) =>
            {
                diags.push(
                    Diagnostic::error(
                        "xbrlfe:badSubsequentOCCValue",
                        "OCC fragment holds dimension content",
                    )
                    .at(r),
                );
            }
            _ => {}
        }
    }
}

pub fn validate(dts: &Dts) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    // arc endpoints
    for r in &dts.arcs {
        let (src, tgt): (&[&str], Option<&[&str]>) = match &*r.arcrole {
            defn::AR_TABLE_BREAKDOWN => (&["table"], Some(&["breakdown"])),
            defn::AR_BREAKDOWN_TREE => (&["breakdown"], Some(DEF_NODES)),
            defn::AR_NODE_SUBTREE => (DEF_NODES, Some(DEF_NODES)),
            defn::AR_ASPECT_FILTER => (&["aspectNode"], None),
            defn::AR_TABLE_FILTER => (&["table"], None),
            defn::AR_TABLE_PARAMETER => (&["table"], None),
            _ => continue,
        };
        let name = match &*r.arcrole {
            defn::AR_TABLE_BREAKDOWN => "tableBreakdown",
            defn::AR_BREAKDOWN_TREE => "breakdownTree",
            defn::AR_NODE_SUBTREE => "definitionNodeSubtree",
            defn::AR_ASPECT_FILTER => "aspectNodeFilter",
            defn::AR_TABLE_FILTER => "tableFilter",
            _ => "tableParameter",
        };
        let f = el_of(dts, &r.from);
        let t = el_of(dts, &r.to);
        if !is_table(&f, src) {
            diags.push(Diagnostic::error(
                &format!("xbrlte:{}SourceError", name),
                format!("{} arc from {:?}", name, f),
            ));
            continue;
        }
        let tgt_ok = match tgt {
            Some(t_locals) => is_table(&t, t_locals),
            None if name == "tableParameter" => {
                matches!(&t, Some((ns, l)) if ns == VARIABLE_NS && l == "parameter")
            }
            None => is_filter(&t),
        };
        if !tgt_ok {
            diags.push(Diagnostic::error(
                &format!("xbrlte:{}TargetError", name),
                format!("{} arc to {:?}", name, t),
            ));
            continue;
        }
        if name == "definitionNodeSubtree"
            && is_table(
                &f,
                &["conceptRelationshipNode", "dimensionRelationshipNode"],
            )
        {
            diags.push(Diagnostic::error(
                "xbrlte:prohibitedDefinitionNodeSubtreeSourceError",
                "relationship nodes cannot have definition node subtrees",
            ));
        }
    }
    if diags.iter().any(|d| d.is_error()) {
        return diags;
    }
    let m = defn::build(dts);
    // parameters
    for t in &m.tables {
        let mut names = BTreeSet::new();
        for (q, _) in &t.params {
            if !names.insert(q.clone()) {
                diags.push(Diagnostic::error(
                    "xbrlte:tableParameterNameClash",
                    format!("parameter name {} used twice", q),
                ));
            }
        }
    }
    // definition nodes
    let mut ids: Vec<&ResourceId> = m.nodes.keys().collect();
    ids.sort();
    for rid in ids {
        let dn = &m.nodes[rid];
        let n = dts.resource_node(*rid);
        let has_labels = !defn::labels(dts, *rid).is_empty();
        match dn.kind {
            DefKind::Rule => {
                if dn.is_abstract && dn.children.is_empty() {
                    diags.push(
                        Diagnostic::error(
                            "xbrlte:abstractRuleNodeNoChildren",
                            "abstract rule node without children",
                        )
                        .at(n),
                    );
                }
                if dn.merge {
                    if !dn.is_abstract {
                        diags.push(
                            Diagnostic::error(
                                "xbrlte:nonAbstractMergedRuleNode",
                                "merged rule node is not abstract",
                            )
                            .at(n),
                        );
                    }
                    if n.first_element_named(TABLE_NS, "ruleSet").is_some() {
                        diags.push(
                            Diagnostic::error(
                                "xbrlte:mergedRuleNodeWithTaggedRuleSet",
                                "merged rule node with rule sets",
                            )
                            .at(n),
                        );
                    }
                    if has_labels {
                        diags.push(
                            Diagnostic::error(
                                "xbrlte:invalidUseOfLabel",
                                "merged rule node with a label",
                            )
                            .at(n),
                        );
                    }
                }
                check_rules(dts, n, &mut diags);
                let mut tags = BTreeSet::new();
                let mut set_aspects: Vec<BTreeSet<Aspect>> = Vec::new();
                for rs in n.elements_named(TABLE_NS, "ruleSet") {
                    let tag = rs.att("tag").unwrap_or("").trim().to_string();
                    if !tags.insert(tag) {
                        diags.push(
                            Diagnostic::error(
                                "xbrlte:duplicateTag",
                                "two rule sets with the same tag",
                            )
                            .at(rs),
                        );
                    }
                    check_rules(dts, rs, &mut diags);
                    set_aspects.push(rule_aspects(rs).into_iter().collect());
                }
                if set_aspects.windows(2).any(|w| w[0] != w[1]) {
                    diags.push(
                        Diagnostic::error(
                            "xbrlte:constraintSetAspectMismatch",
                            "rule sets constrain different aspects",
                        )
                        .at(n),
                    );
                }
            }
            DefKind::ConceptRel | DefKind::DimRel => {
                if has_labels {
                    diags.push(
                        Diagnostic::error(
                            "xbrlte:invalidUseOfLabel",
                            "relationship node with a label",
                        )
                        .at(n),
                    );
                }
                let axis = n
                    .first_element_named(TABLE_NS, "formulaAxis")
                    .map(|c| c.string_value().trim().to_string());
                let gens = n
                    .first_element_named(TABLE_NS, "generations")
                    .and_then(|c| c.string_value().trim().parse::<i64>().ok());
                if let (Some(a), Some(g)) = (axis.as_deref(), gens) {
                    if matches!(a, "child" | "child-or-self" | "sibling" | "sibling-or-self")
                        && g > 1
                    {
                        diags.push(Diagnostic::error(
                            "xbrlte:relationshipNodeTooManyGenerations",
                            format!("formula axis {} with generations {}", a, g),
                        ));
                    }
                }
            }
            DefKind::Aspect => {
                if has_labels {
                    diags.push(
                        Diagnostic::error("xbrlte:invalidUseOfLabel", "aspect node with a label")
                            .at(n),
                    );
                }
                if let Some(ae) = n.first_element_named(TABLE_NS, "dimensionAspect") {
                    let ok = ae
                        .resolve_qname(ae.string_value().trim(), true)
                        .and_then(|q| dts.concept(&q).map(|c| c.kind == ConceptKind::Dimension))
                        .unwrap_or(false);
                    if !ok {
                        diags.push(
                            Diagnostic::error(
                                "xbrlte:invalidDimensionQNameOnAspectNode",
                                "aspect node dimension is not a dimension",
                            )
                            .at(ae),
                        );
                    }
                }
            }
        }
    }
    // aspect clashes and the concept aspect
    for t in &m.tables {
        let mut owner: BTreeMap<Aspect, usize> = BTreeMap::new();
        let mut clash = false;
        let mut concept = false;
        for (i, (_, b)) in t.breakdowns.iter().enumerate() {
            for a in breakdown_aspects(dts, &m, *b) {
                if a == Aspect::Concept {
                    concept = true;
                }
                if let Some(o) = owner.insert(a, i) {
                    if o != i {
                        clash = true;
                    }
                }
            }
        }
        if clash {
            diags.push(Diagnostic::error(
                "xbrlte:aspectClashBetweenBreakdowns",
                "an aspect is covered by several breakdowns",
            ));
        }
        let concept_filter = t
            .filters
            .iter()
            .any(|(f, _)| &*dts.resource(*f).element.ns == "http://xbrl.org/2008/filter/concept");
        if !concept && !concept_filter && !t.breakdowns.is_empty() {
            diags.push(Diagnostic::error(
                "xbrlte:tableMissingConceptAspect",
                "no breakdown covers the concept aspect",
            ));
        }
    }
    diags
}
