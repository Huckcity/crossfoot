//! XBRL 2.1 instance validation (§4). Owned by the XBRL 2.1 workstream.

use std::collections::{HashMap, HashSet};

use crossfoot_core::xml::Node;
use crossfoot_core::{
    arcrole, ns, ConceptKind, Diagnostic, Dts, Endpoint, FactId, FactKind, Instance,
    InstanceSource, Period, QName,
};

use crate::equal::{context_key, fact_value_key, unit_key};
use crossfoot_dts::schema_util::attribute_info;

fn at(d: Diagnostic, n: Option<Node<'_>>) -> Diagnostic {
    match n {
        Some(n) => d.at(n),
        None => d,
    }
}

fn is_decimals_lexical(v: &str) -> bool {
    let v = v.trim();
    if v == "INF" {
        return true;
    }
    let b = v.strip_prefix(['-', '+']).unwrap_or(v);
    !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit())
}

fn is_precision_lexical(v: &str) -> bool {
    let v = v.trim();
    if v == "INF" {
        return true;
    }
    let b = v.strip_prefix('+').unwrap_or(v);
    !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit())
}

/// Validate an instance against its DTS under XBRL 2.1 (contexts, units, item/tuple
/// constraints, periodType, decimals/precision, footnotes, required elements...).
pub fn validate(dts: &Dts, inst: &Instance) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let is_xml = matches!(inst.source, InstanceSource::Xml);
    if is_xml {
        if let Some(root) = inst.docs.first().and_then(|d| d.document_element()) {
            if root.is(ns::XBRLI, "xbrl") {
                check_root(dts, root, &mut out);
            }
        }
    }
    check_contexts(dts, inst, is_xml, &mut out);
    check_units(inst, &mut out);
    check_facts(dts, inst, is_xml, &mut out);
    check_essence_alias(dts, inst, &mut out);
    check_requires_element(dts, inst, &mut out);
    check_explicit_member_values(inst, &mut out);
    out.extend(crate::enumerations::validate_facts(dts, inst));
    out
}

/// `xbrldi:explicitMember` content and `@dimension` are xs:QName: an empty or unresolvable
/// value is a schema value error (checked for every context, used or not, as Arelle does).
fn check_explicit_member_values(inst: &Instance, out: &mut Vec<Diagnostic>) {
    let mut seen = std::collections::HashSet::new();
    for ctx in inst.contexts.values() {
        for fr in [ctx.segment, ctx.scenario].into_iter().flatten() {
            if !seen.insert((fr.doc, fr.node)) {
                continue;
            }
            let el = inst.node(fr);
            for m in el.elements() {
                if !m.is(ns::XBRLDI, "explicitMember") {
                    continue;
                }
                let v = m.string_value();
                if m.resolve_qname(v.trim(), true).is_none() {
                    out.push(
                        Diagnostic::error(
                            "xmlSchema:valueError",
                            format!("xbrldi:explicitMember value '{}' is not a valid QName (context {})", v.trim(), ctx.id),
                        )
                        .at(m),
                    );
                }
            }
        }
    }
}

fn check_root(dts: &Dts, root: Node<'_>, out: &mut Vec<Diagnostic>) {
    // §4.7 element order: schemaRef, linkbaseRef, roleRef, arcroleRef, then the rest
    let mut order = 0;
    let mut schema_refs = 0;
    for n in root.elements() {
        let seq = if n.ns() == ns::LINK {
            match n.local() {
                "schemaRef" => 1,
                "linkbaseRef" => 2,
                "roleRef" => 3,
                "arcroleRef" => 4,
                _ => 9,
            }
        } else {
            9
        };
        if seq == 1 {
            schema_refs += 1;
        }
        if seq < order {
            out.push(
                Diagnostic::error(
                    "xbrl.4.7:instanceElementOrder",
                    format!("element {} is out of order", n.name().lexical()),
                )
                .at(n),
            );
        } else {
            order = seq;
        }
    }
    if schema_refs == 0 {
        out.push(
            Diagnostic::error(
                "xbrl.4.2:schemaRefMissing",
                "instance has no link:schemaRef",
            )
            .at(root),
        );
    }
    out.extend(crossfoot_dts::links::check_instance_links(dts, root));
    // id uniqueness across the instance document
    let mut seen: HashSet<&str> = HashSet::new();
    for n in root.descendant_elements() {
        for (code, msg) in crossfoot_dts::schema_util::lax_attribute_errors(dts, n) {
            out.push(Diagnostic::error(&code, msg).at(n));
        }
        if n.ns() != ns::XBRLI
            && n.ns() != ns::XBRLDI
            && n.ancestors()
                .any(|a| a.is(ns::XBRLI, "segment") || a.is(ns::XBRLI, "scenario"))
        {
            if let Some((code, msg)) = crossfoot_dts::schema_util::lax_element_error(dts, n) {
                out.push(Diagnostic::error(&code, msg).at(n));
            }
        }
        if let Some(id) = n.att("id") {
            if !seen.insert(id.trim()) {
                out.push(
                    Diagnostic::error(
                        "xmlSchema:duplicateId",
                        format!("id {} is not unique in the instance", id),
                    )
                    .at(n),
                );
            }
        }
    }
    // full schema validity of the instance (XML Schema stream)
    for e in dts.schemas.validate_element(root, None) {
        out.push(crate::xsd_diag(e));
    }
}

fn check_segment_content(
    dts: &Dts,
    el: Node<'_>,
    ctx_id: &str,
    which: &str,
    sect: &str,
    out: &mut Vec<Diagnostic>,
) {
    let mut any = false;
    for c in el.elements() {
        any = true;
        for n in std::iter::once(c).chain(c.descendant_elements()) {
            if n.ns() == ns::XBRLI {
                out.push(
                    Diagnostic::error(
                        &format!("xbrl.{}:{}XbrliElement", sect, which),
                        format!(
                            "context {} {} contains xbrli element {}",
                            ctx_id,
                            which,
                            n.name().lexical()
                        ),
                    )
                    .at(n),
                );
            } else if let Some(c) = dts.concept(n.name()) {
                if matches!(
                    c.kind,
                    ConceptKind::Item
                        | ConceptKind::Tuple
                        | ConceptKind::Hypercube
                        | ConceptKind::Dimension
                ) {
                    out.push(
                        Diagnostic::error(
                            &format!("xbrl.{}:{}ItemOrTuple", sect, which),
                            format!(
                                "context {} {} contains item or tuple {}",
                                ctx_id,
                                which,
                                n.name().lexical()
                            ),
                        )
                        .at(n),
                    );
                }
            }
        }
    }
    if !any {
        out.push(
            Diagnostic::error(
                &format!("xbrl.{}:{}Empty", sect, which),
                format!("context {} {} is empty", ctx_id, which),
            )
            .at(el),
        );
    }
}

fn check_contexts(dts: &Dts, inst: &Instance, _is_xml: bool, out: &mut Vec<Diagnostic>) {
    for c in inst.contexts.values() {
        let node = c
            .node
            .filter(|f| (f.doc as usize) < inst.docs.len())
            .map(|f| inst.node(f));
        if let Period::Duration { start, end } = &c.period {
            if (start.secs, start.nanos) >= (end.secs, end.nanos) {
                out.push(at(
                    Diagnostic::error(
                        "xbrl.4.7.2:periodStartBeforeEnd",
                        format!("context {} startDate is not before endDate", c.id),
                    ),
                    node,
                ));
            }
        }
        if c.entity_scheme.trim().is_empty() {
            out.push(at(
                Diagnostic::error(
                    "xbrl.4.7.3.1:identifierScheme",
                    format!("context {} identifier has an empty scheme", c.id),
                ),
                node,
            ));
        }
        if let Some(f) = c.segment {
            if (f.doc as usize) < inst.docs.len() {
                check_segment_content(dts, inst.node(f), &c.id, "segment", "4.7.3.2", out);
            }
        }
        if let Some(f) = c.scenario {
            if (f.doc as usize) < inst.docs.len() {
                check_segment_content(dts, inst.node(f), &c.id, "scenario", "4.7.4", out);
            }
        }
    }
}

fn check_units(inst: &Instance, out: &mut Vec<Diagnostic>) {
    for u in inst.units.values() {
        let node = u
            .node
            .filter(|f| (f.doc as usize) < inst.docs.len())
            .map(|f| inst.node(f));
        for m in u.numerator.iter().chain(u.denominator.iter()) {
            if &*m.ns == ns::XBRLI && !matches!(&*m.local, "pure" | "shares") {
                out.push(at(
                    Diagnostic::error(
                        "xbrl.4.8.2:measureElement",
                        format!("unit {} has illegal measure {}", u.id, m.lexical()),
                    ),
                    node,
                ));
            }
        }
        for m in &u.numerator {
            if u.denominator.contains(m) {
                out.push(at(
                    Diagnostic::error(
                        "xbrl.4.8.4:measureBothNumDenom",
                        format!(
                            "unit {} measure {} is both numerator and denominator",
                            u.id,
                            m.lexical()
                        ),
                    ),
                    node,
                ));
            }
        }
        if let Some(n) = node {
            for m in n
                .descendant_elements()
                .filter(|m| m.is(ns::XBRLI, "measure"))
            {
                let txt = m.string_value();
                if m.resolve_qname(&txt, true).is_none() {
                    out.push(
                        Diagnostic::error(
                            "xmlSchema:valueError",
                            format!("unit {} measure {} is not a valid QName", u.id, txt.trim()),
                        )
                        .at(m),
                    );
                }
            }
            if let Some(d) = n.first_element_named(ns::XBRLI, "divide") {
                for part in ["unitNumerator", "unitDenominator"] {
                    let has = d
                        .first_element_named(ns::XBRLI, part)
                        .map(|p| p.elements_named(ns::XBRLI, "measure").next().is_some())
                        .unwrap_or(false);
                    if !has {
                        out.push(
                            Diagnostic::error(
                                "xmlSchema:elementMissing",
                                format!("unit {} divide has no {} measure", u.id, part),
                            )
                            .at(d),
                        );
                    }
                }
            } else if u.numerator.is_empty()
                && n.elements_named(ns::XBRLI, "measure").next().is_none()
            {
                out.push(
                    Diagnostic::error(
                        "xmlSchema:elementMissing",
                        format!("unit {} has no measure", u.id),
                    )
                    .at(n),
                );
            }
        }
    }
}

fn is_iso4217_code(l: &str) -> bool {
    l.len() == 3 && l.bytes().all(|b| b.is_ascii_uppercase())
}

fn check_facts(dts: &Dts, inst: &Instance, is_xml: bool, out: &mut Vec<Diagnostic>) {
    let top: HashSet<FactId> = inst.top_level.iter().copied().collect();
    let xbrl_attr_ns = [ns::XBRLI, ns::LINK, ns::XLINK, ns::XL];
    for (i, f) in inst.facts.iter().enumerate() {
        let id = FactId(i as u32);
        let node = f
            .node
            .filter(|fr| (fr.doc as usize) < inst.docs.len())
            .map(|fr| inst.node(fr));
        let xml_node = if is_xml { node } else { None };
        let name = f.concept.lexical();
        let Some(c) = dts.concept(&f.concept) else {
            out.push(at(
                Diagnostic::error(
                    "xbrl.4.6:undeclaredElement",
                    format!("{} is not declared in the DTS", f.concept),
                ),
                node,
            ));
            continue;
        };
        if c.kind == ConceptKind::Other {
            if top.contains(&id) || f.parent.is_some() {
                out.push(at(
                    Diagnostic::error(
                        "xbrl.4.6:notItemOrTuple",
                        format!("{} is not an item or tuple", name),
                    ),
                    node,
                ));
            }
            continue;
        }
        if c.is_abstract {
            out.push(at(
                Diagnostic::error(
                    "xmlSchema:abstractElement",
                    format!("{} is abstract and cannot appear in an instance", name),
                ),
                node,
            ));
        }
        if f.is_nil && !c.nillable {
            out.push(at(
                Diagnostic::error(
                    "xmlSchema:nilNotAllowed",
                    format!("{} is not nillable", name),
                ),
                node,
            ));
        }
        // raw attributes (XML instance) or the parsed ones (inline)
        let raw_dec = xml_node.and_then(|n| n.att("decimals"));
        let raw_prec = xml_node.and_then(|n| n.att("precision"));
        if let Some(d) = raw_dec {
            if !is_decimals_lexical(d) {
                out.push(at(
                    Diagnostic::error(
                        "xbrl.4.6.5:decimals",
                        format!("fact {} decimals {} is invalid", name, d),
                    ),
                    node,
                ));
            }
        }
        if let Some(p) = raw_prec {
            if !is_precision_lexical(p) {
                out.push(at(
                    Diagnostic::error(
                        "xbrl.4.6.4:precision",
                        format!("fact {} precision {} is invalid", name, p),
                    ),
                    node,
                ));
            }
        }
        match f.kind {
            FactKind::Tuple => {
                if let Some(n) = xml_node {
                    if n.att("contextRef").is_some() {
                        out.push(
                            Diagnostic::error(
                                "xbrl.4.6.1:tupleContextRef",
                                format!("tuple {} must not have a contextRef", name),
                            )
                            .at(n),
                        );
                    }
                    if n.att("unitRef").is_some() {
                        out.push(
                            Diagnostic::error(
                                "xbrl.4.6.2:tupleUnitRef",
                                format!("tuple {} must not have a unitRef", name),
                            )
                            .at(n),
                        );
                    }
                    if raw_dec.is_some() || raw_prec.is_some() {
                        out.push(
                            Diagnostic::error(
                                "xbrl.4.6.3:tuplePrecisionDecimals",
                                format!("tuple {} must not have decimals or precision", name),
                            )
                            .at(n),
                        );
                    }
                    for a in n.attributes() {
                        if xbrl_attr_ns.contains(&&*a.name.ns) {
                            out.push(
                                Diagnostic::error(
                                    "xbrl.4.9:tupleAttribute",
                                    format!(
                                        "tuple {} must not have attribute {}",
                                        name,
                                        a.name.lexical()
                                    ),
                                )
                                .at(n),
                            );
                        }
                    }
                    if f.is_nil && n.elements().next().is_some() {
                        out.push(
                            Diagnostic::error(
                                "xmlSchema:nilContent",
                                format!("nil tuple {} has content", name),
                            )
                            .at(n),
                        );
                    }
                }
            }
            FactKind::Item => {
                // context
                let ctx = match &f.context {
                    None => {
                        out.push(at(
                            Diagnostic::error(
                                "xbrl.4.6.1:itemContextRef",
                                format!("item {} has no contextRef", name),
                            ),
                            node,
                        ));
                        None
                    }
                    Some(cr) => match inst.contexts.get(cr) {
                        Some(ctx) => Some(ctx),
                        None => {
                            out.push(at(
                                Diagnostic::error(
                                    "xbrl.4.6.1:itemContextRef",
                                    format!("item {} refers to missing context {}", name, cr),
                                ),
                                node,
                            ));
                            None
                        }
                    },
                };
                if let (Some(ctx), Some(pt)) = (ctx, c.period_type) {
                    let ok = matches!(
                        (pt, &ctx.period),
                        (crossfoot_core::PeriodType::Instant, Period::Instant(_))
                            | (
                                crossfoot_core::PeriodType::Duration,
                                Period::Duration { .. } | Period::Forever
                            )
                    );
                    if !ok {
                        out.push(at(
                            Diagnostic::error(
                                "xbrl.4.7.2:contextPeriodType",
                                format!(
                                    "item {} periodType conflicts with context {}",
                                    name, ctx.id
                                ),
                            ),
                            node,
                        ));
                    }
                }
                // unit
                if c.is_numeric {
                    match f.unit.as_ref().map(|u| (u, inst.units.get(u))) {
                        None => out.push(at(
                            Diagnostic::error(
                                "xbrl.4.6.2:numericUnit",
                                format!("numeric item {} has no unitRef", name),
                            ),
                            node,
                        )),
                        Some((u, None)) => out.push(at(
                            Diagnostic::error(
                                "xbrl.4.6.2:numericUnit",
                                format!("numeric item {} refers to missing unit {}", name, u),
                            ),
                            node,
                        )),
                        Some((_, Some(unit))) => {
                            if c.is_monetary {
                                if unit.numerator.len() != 1 || !unit.denominator.is_empty() {
                                    out.push(at(Diagnostic::error("xbrl.4.8.2:monetaryFactUnit-notSingleMeasure", format!("monetary item {} unit {} must be a single currency measure", name, unit.id)), node));
                                } else if &*unit.numerator[0].ns != ns::ISO4217
                                    || !is_iso4217_code(&unit.numerator[0].local)
                                {
                                    out.push(at(Diagnostic::error("xbrl.4.8.2:monetaryFactUnit-notMonetaryMeasure", format!("monetary item {} unit {} is not an ISO 4217 currency", name, unit.id)), node));
                                }
                            } else if c.is_shares {
                                if unit.numerator.len() != 1 || !unit.denominator.is_empty() {
                                    out.push(at(Diagnostic::error("xbrl.4.8.2:sharesFactUnit-notSingleMeasure", format!("shares item {} unit {} must be a single xbrli:shares measure", name, unit.id)), node));
                                } else if !unit.numerator[0].is(ns::XBRLI, "shares") {
                                    out.push(at(
                                        Diagnostic::error(
                                            "xbrl.4.8.2:sharesFactUnit-notSharesMeasure",
                                            format!(
                                                "shares item {} unit {} is not xbrli:shares",
                                                name, unit.id
                                            ),
                                        ),
                                        node,
                                    ));
                                }
                            }
                        }
                    }
                } else if f.unit.is_some() {
                    out.push(at(
                        Diagnostic::error(
                            "xbrl.4.6.2:nonNumericUnit",
                            format!("non-numeric item {} must not have a unitRef", name),
                        ),
                        node,
                    ));
                }
                // decimals / precision (§4.6.3), including fixed/default values from the type
                let ty = c.type_name.as_ref();
                let type_has = |attr: &str| -> bool {
                    ty.and_then(|t| attribute_info(dts, t, &QName::new("", attr)))
                        .map(|i| i.fixed.is_some() || i.default.is_some())
                        .unwrap_or(false)
                };
                let has_dec = if is_xml {
                    raw_dec.is_some()
                } else {
                    f.decimals.is_some()
                };
                let has_prec = if is_xml {
                    raw_prec.is_some()
                } else {
                    f.precision.is_some()
                };
                let eff_dec = has_dec || (c.is_numeric && type_has("decimals"));
                let eff_prec = has_prec || (c.is_numeric && type_has("precision"));
                if has_dec && has_prec {
                    out.push(at(
                        Diagnostic::error(
                            "xbrl.4.6.3:bothPrecisionAndDecimals",
                            format!("item {} has both precision and decimals", name),
                        ),
                        node,
                    ));
                }
                if f.is_nil {
                    if eff_dec || eff_prec {
                        out.push(at(
                            Diagnostic::error(
                                "xbrl.4.6.3:nilPrecisionDecimals",
                                format!("nil item {} must not have precision or decimals", name),
                            ),
                            node,
                        ));
                    }
                } else if c.is_fraction {
                    if has_dec || has_prec {
                        out.push(at(
                            Diagnostic::error(
                                "xbrl.4.6.3:fractionPrecisionDecimals",
                                format!(
                                    "fraction item {} must not have precision or decimals",
                                    name
                                ),
                            ),
                            node,
                        ));
                    }
                    if let Some((num, den)) = f.fraction.as_ref() {
                        let nd = crossfoot_core::Decimal::parse_sci(den);
                        if crossfoot_core::Decimal::parse_sci(num).is_none() && num.trim() != "INF"
                        {
                            out.push(at(
                                Diagnostic::error(
                                    "xbrl.5.1.1:fractionPrecisionDecimals",
                                    format!(
                                        "fraction item {} has an invalid numerator {}",
                                        name, num
                                    ),
                                ),
                                node,
                            ));
                        }
                        if nd.map(|d| d.is_zero()).unwrap_or(true) {
                            out.push(at(
                                Diagnostic::error(
                                    "xbrl.5.1.1:fractionPrecisionDecimals",
                                    format!(
                                        "fraction item {} has an invalid denominator {}",
                                        name, den
                                    ),
                                ),
                                node,
                            ));
                        }
                    }
                } else if c.is_numeric {
                    if !eff_dec && !eff_prec {
                        out.push(at(
                            Diagnostic::error(
                                "xbrl.4.6.3:missingPrecisionDecimals",
                                format!("numeric item {} must have precision or decimals", name),
                            ),
                            node,
                        ));
                    }
                } else if has_dec || has_prec {
                    out.push(at(
                        Diagnostic::error(
                            "xbrl.4.6.3:extraneousPrecisionDecimals",
                            format!(
                                "non-numeric item {} must not have precision or decimals",
                                name
                            ),
                        ),
                        node,
                    ));
                }
                if let Some(n) = xml_node {
                    if !c.is_fraction {
                        if let Some(ch) = n.elements().next() {
                            out.push(
                                Diagnostic::error(
                                    "xbrl.5.1.1:itemMixedContent",
                                    format!(
                                        "item {} must not have child element {}",
                                        name,
                                        ch.name().lexical()
                                    ),
                                )
                                .at(n),
                            );
                        }
                    }
                    if f.is_nil && !n.string_value().trim().is_empty() {
                        out.push(
                            Diagnostic::error(
                                "xmlSchema:nilContent",
                                format!("nil item {} has content", name),
                            )
                            .at(n),
                        );
                    }
                }
                // value validity against the item type
                if !f.is_nil && !c.is_fraction {
                    if let (Some(t), Some(v)) = (ty, f.value.as_deref()) {
                        let simple = xml_node
                            .map(|n| n.elements().next().is_none())
                            .unwrap_or(true);
                        if simple {
                            if let Err(e) = dts.schemas.validate_simple(t, v, node) {
                                out.push(at(
                                    Diagnostic::error(
                                        &e.code,
                                        format!(
                                            "item {} value {:?} is not valid for {}: {}",
                                            name,
                                            truncate(v),
                                            t.lexical(),
                                            e.message
                                        ),
                                    ),
                                    node,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
}

fn truncate(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(60).collect::<String>())
    } else {
        s.to_string()
    }
}

/// §5.2.6.2.2: essence and alias facts that are c-equal and p-equal must be u-equal and
/// v-equal.
fn check_essence_alias(dts: &Dts, inst: &Instance, out: &mut Vec<Diagnostic>) {
    let rels: Vec<(&QName, &QName, &str)> = dts
        .relationships(arcrole::ESSENCE_ALIAS, None)
        .filter_map(|(_, r)| match (&r.from, &r.to) {
            (Endpoint::Concept(a), Endpoint::Concept(b)) => Some((a, b, &*r.link_role)),
            _ => None,
        })
        .collect();
    if rels.is_empty() {
        return;
    }
    let involved: HashSet<&QName> = rels.iter().flat_map(|(a, b, _)| [*a, *b]).collect();
    let mut ctx_keys: HashMap<&str, String> = HashMap::new();
    // (concept, parent, context key) -> facts
    let mut by_key: HashMap<(&QName, Option<FactId>, String), Vec<FactId>> = HashMap::new();
    for (i, f) in inst.facts.iter().enumerate() {
        if f.is_nil || f.kind != FactKind::Item || !involved.contains(&f.concept) {
            continue;
        }
        let Some(cid) = f.context.as_deref() else {
            continue;
        };
        let Some(ctx) = inst.contexts.get(cid) else {
            continue;
        };
        let ck = ctx_keys
            .entry(cid)
            .or_insert_with(|| context_key(dts, inst, ctx))
            .clone();
        by_key
            .entry((&f.concept, f.parent, ck))
            .or_default()
            .push(FactId(i as u32));
    }
    let mut reported: HashSet<(FactId, FactId)> = HashSet::new();
    for (e, a, lr) in rels {
        for ((c, parent, ck), efs) in by_key.iter() {
            if *c != e {
                continue;
            }
            let Some(afs) = by_key.get(&(a, *parent, ck.clone())) else {
                continue;
            };
            for &ef in efs {
                for &af in afs {
                    if !reported.insert((ef, af)) {
                        continue;
                    }
                    let (fe, fa) = (inst.fact(ef), inst.fact(af));
                    let ue = inst.unit_of(fe).map(unit_key);
                    let ua = inst.unit_of(fa).map(unit_key);
                    let node = fe
                        .node
                        .filter(|fr| (fr.doc as usize) < inst.docs.len())
                        .map(|fr| inst.node(fr));
                    if ue != ua {
                        out.push(at(Diagnostic::inconsistency("xbrl.5.2.6.2.2:essenceAliasUnitsInconsistency", format!("essence-alias facts {} and {} have different units (link role {})", e.lexical(), a.lexical(), lr)), node));
                        continue;
                    }
                    let ve = fact_value_key(dts, inst, fe);
                    let va = fact_value_key(dts, inst, fa);
                    if ve.is_none() || ve != va {
                        out.push(at(Diagnostic::inconsistency("xbrl.5.2.6.2.2:essenceAliasUnitsInconsistency", format!("essence-alias facts {} and {} have different values (link role {})", e.lexical(), a.lexical(), lr)), node));
                    }
                }
            }
        }
    }
}

/// §5.2.6.2.4: a fact of the source concept requires at least one fact of the target.
fn check_requires_element(dts: &Dts, inst: &Instance, out: &mut Vec<Diagnostic>) {
    let present: HashSet<&QName> = inst.facts.iter().map(|f| &f.concept).collect();
    let mut done: HashSet<(&QName, &QName)> = HashSet::new();
    for (_, r) in dts.relationships(arcrole::REQUIRES_ELEMENT, None) {
        let (Endpoint::Concept(a), Endpoint::Concept(b)) = (&r.from, &r.to) else {
            continue;
        };
        if present.contains(a) && !present.contains(b) && done.insert((a, b)) {
            out.push(Diagnostic::inconsistency(
                "xbrl.5.2.6.2.4:requiresElementInconsistency",
                format!(
                    "{} requires a fact of {} which is missing (link role {})",
                    a.lexical(),
                    b.lexical(),
                    r.link_role
                ),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lexical() {
        assert!(is_decimals_lexical("-2"));
        assert!(is_decimals_lexical("INF"));
        assert!(!is_decimals_lexical("2.0"));
        assert!(is_precision_lexical("0"));
        assert!(!is_precision_lexical("-1"));
    }
}
