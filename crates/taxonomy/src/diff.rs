//! Taxonomy diff: what changed between two versions of a taxonomy.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crossfoot_core::{arcrole, ns, ConceptKind, Dts, Endpoint, QName};
use serde::Serialize;

use crate::{is_summation, short_arcrole, short_role, Taxonomy, TreeKind, DEFINITION_LINK};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    pub concepts_old: usize,
    pub concepts_new: usize,
    pub concepts_added: usize,
    pub concepts_removed: usize,
    pub concepts_changed: usize,
    pub label_changes: usize,
    pub reference_changes: usize,
    pub roles_added: usize,
    pub roles_removed: usize,
    pub roles_changed: usize,
    pub networks_added: usize,
    pub networks_removed: usize,
    pub networks_changed: usize,
    pub relationships_added: usize,
    pub relationships_removed: usize,
    pub relationships_moved: usize,
    pub relationships_changed: usize,
    pub relationships_reordered: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConceptBrief {
    pub name: String,
    pub label: Option<String>,
    pub type_name: Option<String>,
    pub period_type: Option<String>,
    pub balance: Option<String>,
    pub is_abstract: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct FieldChange {
    pub field: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConceptChange {
    pub name: String,
    pub old_name: String,
    pub label: Option<String>,
    pub changes: Vec<FieldChange>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoleBrief {
    pub uri: String,
    pub definition: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoleChange {
    pub old_uri: String,
    pub uri: String,
    pub old_definition: Option<String>,
    pub definition: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RelBrief {
    pub arcrole: String,
    pub from: String,
    pub from_label: Option<String>,
    pub to: String,
    pub to_label: Option<String>,
    pub order: f64,
    pub weight: Option<f64>,
    pub preferred_label: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RelMove {
    pub arcrole: String,
    pub concept: String,
    pub label: Option<String>,
    pub old_parent: String,
    pub new_parent: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RelChange {
    pub arcrole: String,
    pub from: String,
    pub to: String,
    pub to_label: Option<String>,
    pub field: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NetworkDiff {
    pub kind: TreeKind,
    pub role: String,
    pub old_role: String,
    pub definition: Option<String>,
    /// `added`, `removed` or `changed`.
    pub status: &'static str,
    pub relationships_old: usize,
    pub relationships_new: usize,
    pub added: Vec<RelBrief>,
    pub removed: Vec<RelBrief>,
    pub moved: Vec<RelMove>,
    pub changed: Vec<RelChange>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TaxonomyDiff {
    pub old_entry: Vec<String>,
    pub new_entry: Vec<String>,
    pub namespace_renames: Vec<(String, String)>,
    pub role_renames: Vec<(String, String)>,
    pub summary: Summary,
    pub concepts_added: Vec<ConceptBrief>,
    pub concepts_removed: Vec<ConceptBrief>,
    pub concepts_changed: Vec<ConceptChange>,
    pub roles_added: Vec<RoleBrief>,
    pub roles_removed: Vec<RoleBrief>,
    pub roles_changed: Vec<RoleChange>,
    pub networks: Vec<NetworkDiff>,
}

/// Replace dates (`2025-01-01`, `2025`) in a URI so versions of the same namespace or role
/// compare equal.
pub fn dateless(uri: &str) -> String {
    let b = uri.as_bytes();
    let mut out = String::with_capacity(uri.len());
    let mut i = 0;
    while i < b.len() {
        let digits =
            |k: usize, n: usize| k + n <= b.len() && b[k..k + n].iter().all(|c| c.is_ascii_digit());
        let starts_word = i == 0 || !b[i - 1].is_ascii_digit();
        if starts_word
            && digits(i, 4)
            && (b[i] == b'1' && b[i + 1] == b'9' || b[i] == b'2' && b[i + 1] == b'0')
            && !digits(i + 4, 1)
        {
            let mut j = i + 4;
            if j < b.len() && b[j] == b'-' && digits(j + 1, 2) {
                j += 3;
                if j < b.len() && b[j] == b'-' && digits(j + 1, 2) {
                    j += 3;
                }
            }
            out.push('*');
            i = j;
            continue;
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// Pair URIs present on one side only by their dateless form (unique matches only).
fn pair_by_dateless(old: &BTreeSet<String>, new: &BTreeSet<String>) -> Vec<(String, String)> {
    let only_old: Vec<&String> = old.difference(new).collect();
    let only_new: Vec<&String> = new.difference(old).collect();
    let mut by_key: HashMap<String, Vec<&String>> = HashMap::new();
    for n in &only_new {
        by_key.entry(dateless(n)).or_default().push(n);
    }
    let mut old_keys: HashMap<String, usize> = HashMap::new();
    for o in &only_old {
        *old_keys.entry(dateless(o)).or_default() += 1;
    }
    let mut out = Vec::new();
    for o in only_old {
        let k = dateless(o);
        if old_keys[&k] != 1 {
            continue;
        }
        if let Some(v) = by_key.get(&k) {
            if v.len() == 1 {
                out.push((o.clone(), v[0].clone()));
            }
        }
    }
    out
}

struct Ctx<'a> {
    old: Taxonomy<'a>,
    new: Taxonomy<'a>,
    ns_map: HashMap<String, String>,
    role_map: HashMap<String, String>,
    lang: String,
}

impl<'a> Ctx<'a> {
    fn map(&self, q: &QName) -> QName {
        match self.ns_map.get(&*q.ns) {
            Some(n) => QName::new(n, &q.local),
            None => q.clone(),
        }
    }
    fn map_role(&self, r: &str) -> String {
        self.role_map
            .get(r)
            .cloned()
            .unwrap_or_else(|| r.to_string())
    }
    fn brief(&self, t: &Taxonomy<'_>, q: &QName) -> ConceptBrief {
        let c = &t.dts.concepts[q];
        ConceptBrief {
            name: t.prefixed(q),
            label: t.label(q, None, Some(&self.lang)),
            type_name: c.type_name.as_ref().map(|x| t.prefixed(x)),
            period_type: c.period_type.map(|p| format!("{:?}", p).to_lowercase()),
            balance: c.balance.map(|b| format!("{:?}", b).to_lowercase()),
            is_abstract: c.is_abstract,
        }
    }
    /// Label of a new-side concept, else of the old-side one.
    fn label_any(&self, newq: &QName) -> Option<String> {
        self.new.label(newq, None, Some(&self.lang)).or_else(|| {
            let back = self
                .ns_map
                .iter()
                .find(|(_, n)| **n == *newq.ns)
                .map(|(o, _)| QName::new(o, &newq.local));
            back.and_then(|b| self.old.label(&b, None, Some(&self.lang)))
        })
    }
    fn name_new(&self, newq: &QName) -> String {
        if self.new.dts.concepts.contains_key(newq) {
            self.new.prefixed(newq)
        } else {
            let back = self
                .ns_map
                .iter()
                .find(|(_, n)| **n == *newq.ns)
                .map(|(o, _)| QName::new(o, &newq.local));
            back.map(|b| self.old.prefixed(&b))
                .unwrap_or_else(|| newq.clark())
        }
    }
}

fn opt<T: ToString>(v: Option<T>) -> Option<String> {
    v.map(|x| x.to_string())
}

#[derive(Clone, Debug, Default)]
pub struct DiffOptions {
    /// Language of the labels shown (`en` when unset).
    pub lang: Option<String>,
    /// Compare every reference part. By default the parts that change with each release
    /// without changing the citation (`URI`, `URIDate`, `IssueDate`) are ignored.
    pub full_references: bool,
}

/// Compare two taxonomy versions. `lang` picks the labels shown (`en` by default).
pub fn diff(
    old: &Dts,
    new: &Dts,
    old_entry: &[String],
    new_entry: &[String],
    lang: Option<&str>,
) -> TaxonomyDiff {
    diff_with(
        old,
        new,
        old_entry,
        new_entry,
        &DiffOptions {
            lang: lang.map(String::from),
            ..Default::default()
        },
    )
}

/// [`diff`] with options.
pub fn diff_with(
    old: &Dts,
    new: &Dts,
    old_entry: &[String],
    new_entry: &[String],
    opts: &DiffOptions,
) -> TaxonomyDiff {
    let lang = opts.lang.as_deref();
    let nss = |d: &Dts| -> BTreeSet<String> {
        d.documents
            .iter()
            .filter(|x| x.kind == crossfoot_core::DocKind::Schema)
            .filter_map(|x| {
                x.target_namespace
                    .as_deref()
                    .filter(|n| !n.is_empty())
                    .map(String::from)
            })
            .collect()
    };
    let namespace_renames = pair_by_dateless(&nss(old), &nss(new));
    let roles_of = |d: &Dts| -> BTreeSet<String> {
        let mut s: BTreeSet<String> = d.role_types.keys().map(|k| k.to_string()).collect();
        for k in d.networks.keys() {
            s.insert(k.link_role.to_string());
        }
        s
    };
    let old_roles = roles_of(old);
    let new_roles = roles_of(new);
    let role_renames = pair_by_dateless(&old_roles, &new_roles);
    let ctx = Ctx {
        old: Taxonomy::new(old),
        new: Taxonomy::new(new),
        ns_map: namespace_renames.iter().cloned().collect(),
        role_map: role_renames.iter().cloned().collect(),
        lang: lang.unwrap_or("en").to_string(),
    };
    let mut summary = Summary::default();
    let is_concept = |k: ConceptKind| k != ConceptKind::Other;
    summary.concepts_old = old.concepts.values().filter(|c| is_concept(c.kind)).count();
    summary.concepts_new = new.concepts.values().filter(|c| is_concept(c.kind)).count();
    // ---- concepts ----
    let mut concepts_added = Vec::new();
    let mut concepts_removed = Vec::new();
    let mut concepts_changed = Vec::new();
    let mut matched: BTreeSet<QName> = BTreeSet::new();
    for (oq, oc) in &old.concepts {
        if !is_concept(oc.kind) {
            continue;
        }
        let nq = ctx.map(oq);
        let Some(nc) = new.concepts.get(&nq) else {
            concepts_removed.push(ctx.brief(&ctx.old, oq));
            continue;
        };
        matched.insert(nq.clone());
        let mut changes = Vec::new();
        let mut field = |f: &str, a: Option<String>, b: Option<String>| {
            if a != b {
                changes.push(FieldChange {
                    field: f.into(),
                    old: a,
                    new: b,
                });
            }
        };
        let mq = |x: &Option<QName>| x.as_ref().map(|q| ctx.new.prefixed(&ctx.map(q)));
        let nqn = |x: &Option<QName>| x.as_ref().map(|q| ctx.new.prefixed(q));
        field("type", mq(&oc.type_name), nqn(&nc.type_name));
        field(
            "substitutionGroup",
            mq(&oc.substitution_group),
            nqn(&nc.substitution_group),
        );
        field(
            "periodType",
            opt(oc.period_type.map(|p| format!("{:?}", p).to_lowercase())),
            opt(nc.period_type.map(|p| format!("{:?}", p).to_lowercase())),
        );
        field(
            "balance",
            opt(oc.balance.map(|p| format!("{:?}", p).to_lowercase())),
            opt(nc.balance.map(|p| format!("{:?}", p).to_lowercase())),
        );
        field(
            "abstract",
            Some(oc.is_abstract.to_string()),
            Some(nc.is_abstract.to_string()),
        );
        field(
            "nillable",
            Some(oc.nillable.to_string()),
            Some(nc.nillable.to_string()),
        );
        field("typedDomain", mq(&oc.typed_domain), nqn(&nc.typed_domain));
        // labels by (role, lang)
        let lab = |t: &Taxonomy<'_>, q: &QName| -> BTreeMap<(String, String), String> {
            let mut m: BTreeMap<(String, String), String> = BTreeMap::new();
            for l in t.labels(q) {
                let e = m
                    .entry((short_role(&l.role), l.lang.to_lowercase()))
                    .or_default();
                if !e.is_empty() {
                    e.push_str(" | ");
                }
                e.push_str(&l.text);
            }
            m
        };
        let ol = lab(&ctx.old, oq);
        let nl = lab(&ctx.new, &nq);
        let mut keys: BTreeSet<&(String, String)> = ol.keys().collect();
        keys.extend(nl.keys());
        for k in keys {
            let a = ol.get(k).cloned();
            let b = nl.get(k).cloned();
            if a != b {
                summary.label_changes += 1;
                changes.push(FieldChange {
                    field: format!("label {} [{}]", k.0, k.1),
                    old: a,
                    new: b,
                });
            }
        }
        // references by role
        let refs = |t: &Taxonomy<'_>, q: &QName| -> BTreeMap<String, BTreeSet<String>> {
            let mut m: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for r in t.references(q) {
                let line = if opts.full_references {
                    r.one_line()
                } else {
                    r.citation()
                };
                m.entry(short_role(&r.role)).or_default().insert(line);
            }
            m
        };
        let or = refs(&ctx.old, oq);
        let nr = refs(&ctx.new, &nq);
        let mut rkeys: BTreeSet<&String> = or.keys().collect();
        rkeys.extend(nr.keys());
        for k in rkeys {
            let a = or.get(k);
            let b = nr.get(k);
            if a != b {
                summary.reference_changes += 1;
                let empty = BTreeSet::new();
                let a = a.unwrap_or(&empty);
                let b = b.unwrap_or(&empty);
                let removed: Vec<&String> = a.difference(b).collect();
                let added: Vec<&String> = b.difference(a).collect();
                changes.push(FieldChange {
                    field: format!("references {}", k),
                    old: (!removed.is_empty()).then(|| {
                        removed
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    }),
                    new: (!added.is_empty()).then(|| {
                        added
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    }),
                });
            }
        }
        if !changes.is_empty() {
            concepts_changed.push(ConceptChange {
                name: ctx.new.prefixed(&nq),
                old_name: ctx.old.prefixed(oq),
                label: ctx.new.label(&nq, None, Some(&ctx.lang)),
                changes,
            });
        }
    }
    for (nq, nc) in &new.concepts {
        if is_concept(nc.kind) && !matched.contains(nq) {
            concepts_added.push(ctx.brief(&ctx.new, nq));
        }
    }
    summary.concepts_added = concepts_added.len();
    summary.concepts_removed = concepts_removed.len();
    summary.concepts_changed = concepts_changed.len();
    // ---- roles ----
    let def = |d: &Dts, r: &str| {
        d.role_types
            .get(r)
            .and_then(|v| v.iter().find_map(|x| x.definition.clone()))
    };
    let old_rt: BTreeSet<String> = old.role_types.keys().map(|k| k.to_string()).collect();
    let new_rt: BTreeSet<String> = new.role_types.keys().map(|k| k.to_string()).collect();
    let mut roles_added = Vec::new();
    let mut roles_removed = Vec::new();
    let mut roles_changed = Vec::new();
    let mapped_old: BTreeSet<String> = old_rt.iter().map(|r| ctx.map_role(r)).collect();
    for r in &old_rt {
        let m = ctx.map_role(r);
        if !new_rt.contains(&m) {
            roles_removed.push(RoleBrief {
                uri: r.clone(),
                definition: def(old, r),
            });
        } else {
            let (a, b) = (def(old, r), def(new, &m));
            if a != b || *r != m {
                roles_changed.push(RoleChange {
                    old_uri: r.clone(),
                    uri: m.clone(),
                    old_definition: a,
                    definition: b,
                });
            }
        }
    }
    for r in &new_rt {
        if !mapped_old.contains(r) {
            roles_added.push(RoleBrief {
                uri: r.clone(),
                definition: def(new, r),
            });
        }
    }
    // only definition changes count as role changes (renames are listed separately)
    summary.roles_added = roles_added.len();
    summary.roles_removed = roles_removed.len();
    summary.roles_changed = roles_changed
        .iter()
        .filter(|c| c.old_definition != c.definition)
        .count();
    // ---- networks ----
    let mut networks = Vec::new();
    for kind in [
        TreeKind::Presentation,
        TreeKind::Calculation,
        TreeKind::Definition,
    ] {
        let o = edges(&ctx, old, kind, true);
        let n = edges(&ctx, new, kind, false);
        let mut roles: BTreeSet<&String> = o.keys().collect();
        roles.extend(n.keys());
        for role_ in roles {
            let empty = BTreeMap::new();
            let oe = o.get(role_).unwrap_or(&empty);
            let ne = n.get(role_).unwrap_or(&empty);
            let old_role = ctx
                .role_map
                .iter()
                .find(|(_, v)| *v == role_)
                .map(|(k, _)| k.clone())
                .unwrap_or_else(|| role_.clone());
            let status = if oe.is_empty() {
                "added"
            } else if ne.is_empty() {
                "removed"
            } else {
                "changed"
            };
            let mut nd = NetworkDiff {
                kind,
                role: role_.clone(),
                old_role,
                definition: def(new, role_).or_else(|| def(old, role_)).or_else(|| {
                    ctx.role_map
                        .iter()
                        .find(|(_, v)| *v == role_)
                        .and_then(|(k, _)| def(old, k))
                }),
                status,
                relationships_old: oe.len(),
                relationships_new: ne.len(),
                added: vec![],
                removed: vec![],
                moved: vec![],
                changed: vec![],
            };
            let brief = |k: &EdgeKey, a: &EdgeAttrs| RelBrief {
                arcrole: k.2.clone(),
                from: ctx.name_new(&k.0),
                from_label: ctx.label_any(&k.0),
                to: ctx.name_new(&k.1),
                to_label: ctx.label_any(&k.1),
                order: a.order,
                weight: a.weight,
                preferred_label: a.preferred_label.clone(),
            };
            let mut added: Vec<(&EdgeKey, &EdgeAttrs)> =
                ne.iter().filter(|(k, _)| !oe.contains_key(*k)).collect();
            let mut removed: Vec<(&EdgeKey, &EdgeAttrs)> =
                oe.iter().filter(|(k, _)| !ne.contains_key(*k)).collect();
            // moves: same child and arcrole, different parent
            let mut moved_idx: Vec<(usize, usize)> = Vec::new();
            for (ri, (rk, _)) in removed.iter().enumerate() {
                if let Some(ai) = added.iter().enumerate().position(|(ai, (ak, _))| {
                    ak.1 == rk.1 && ak.2 == rk.2 && !moved_idx.iter().any(|m| m.1 == ai)
                }) {
                    moved_idx.push((ri, ai));
                }
            }
            for (ri, ai) in &moved_idx {
                let rk = removed[*ri].0;
                let ak = added[*ai].0;
                nd.moved.push(RelMove {
                    arcrole: rk.2.clone(),
                    concept: ctx.name_new(&rk.1),
                    label: ctx.label_any(&rk.1),
                    old_parent: ctx.name_new(&rk.0),
                    new_parent: ctx.name_new(&ak.0),
                });
            }
            let rm: BTreeSet<usize> = moved_idx.iter().map(|m| m.0).collect();
            let am: BTreeSet<usize> = moved_idx.iter().map(|m| m.1).collect();
            let mut i = 0;
            removed.retain(|_| {
                i += 1;
                !rm.contains(&(i - 1))
            });
            let mut i = 0;
            added.retain(|_| {
                i += 1;
                !am.contains(&(i - 1))
            });
            nd.added = added.iter().map(|(k, a)| brief(k, a)).collect();
            nd.removed = removed.iter().map(|(k, a)| brief(k, a)).collect();
            for (k, oa) in oe {
                let Some(na) = ne.get(k) else { continue };
                let mut push = |field: &str, a: Option<String>, b: Option<String>| {
                    nd.changed.push(RelChange {
                        arcrole: k.2.clone(),
                        from: ctx.name_new(&k.0),
                        to: ctx.name_new(&k.1),
                        to_label: ctx.label_any(&k.1),
                        field: field.into(),
                        old: a,
                        new: b,
                    });
                };
                if oa.weight != na.weight {
                    push("weight", oa.weight.map(fmt_num), na.weight.map(fmt_num));
                }
                if oa.preferred_label != na.preferred_label {
                    push(
                        "preferredLabel",
                        oa.preferred_label.as_deref().map(short_role),
                        na.preferred_label.as_deref().map(short_role),
                    );
                }
                for (an, av) in &oa.other {
                    let nv = na.other.get(an);
                    if nv != Some(av) {
                        push(an, Some(av.clone()), nv.cloned());
                    }
                }
                for (an, nv) in &na.other {
                    if !oa.other.contains_key(an) {
                        push(an, None, Some(nv.clone()));
                    }
                }
                if oa.order != na.order {
                    push("order", Some(fmt_num(oa.order)), Some(fmt_num(na.order)));
                }
            }
            let reordered = nd.changed.iter().filter(|c| c.field == "order").count();
            if status == "added" {
                summary.networks_added += 1;
            } else if status == "removed" {
                summary.networks_removed += 1;
            }
            summary.relationships_added += nd.added.len();
            summary.relationships_removed += nd.removed.len();
            summary.relationships_moved += nd.moved.len();
            summary.relationships_reordered += reordered;
            summary.relationships_changed += nd.changed.len() - reordered;
            if !(nd.added.is_empty()
                && nd.removed.is_empty()
                && nd.moved.is_empty()
                && nd.changed.is_empty())
            {
                if status == "changed" {
                    summary.networks_changed += 1;
                }
                networks.push(nd);
            }
        }
    }
    networks.sort_by(|a, b| {
        (a.kind as u8)
            .cmp(&(b.kind as u8))
            .then(a.definition.cmp(&b.definition))
            .then(a.role.cmp(&b.role))
    });
    concepts_added.sort_by(|a, b| a.name.cmp(&b.name));
    concepts_removed.sort_by(|a, b| a.name.cmp(&b.name));
    concepts_changed.sort_by(|a, b| a.name.cmp(&b.name));
    TaxonomyDiff {
        old_entry: old_entry.to_vec(),
        new_entry: new_entry.to_vec(),
        namespace_renames,
        role_renames,
        summary,
        concepts_added,
        concepts_removed,
        concepts_changed,
        roles_added,
        roles_removed,
        roles_changed,
        networks,
    }
}

fn fmt_num(f: f64) -> String {
    if f.fract() == 0.0 {
        format!("{}", f as i64)
    } else {
        format!("{}", f)
    }
}

/// (from, to, short arcrole) in new-side names.
type EdgeKey = (QName, QName, String);

#[derive(Clone, Debug, PartialEq)]
struct EdgeAttrs {
    order: f64,
    weight: Option<f64>,
    preferred_label: Option<String>,
    /// xbrldt:closed, contextElement, usable, targetRole (short).
    other: BTreeMap<String, String>,
}

/// Effective relationships of one network kind, keyed by (new-side) link role.
fn edges(
    ctx: &Ctx<'_>,
    dts: &Dts,
    kind: TreeKind,
    is_old: bool,
) -> BTreeMap<String, BTreeMap<EdgeKey, EdgeAttrs>> {
    let mut out: BTreeMap<String, BTreeMap<EdgeKey, EdgeAttrs>> = BTreeMap::new();
    for (k, rels) in &dts.networks {
        let ok = match kind {
            TreeKind::Presentation => &*k.arcrole == arcrole::PARENT_CHILD,
            TreeKind::Calculation => is_summation(&k.arcrole),
            TreeKind::Definition => &*k.link_name.local == DEFINITION_LINK,
        };
        if !ok {
            continue;
        }
        let lr = if is_old {
            ctx.map_role(&k.link_role)
        } else {
            k.link_role.to_string()
        };
        let m = out.entry(lr).or_default();
        for &id in rels {
            let r = dts.rel(id);
            let (Endpoint::Concept(a), Endpoint::Concept(b)) = (&r.from, &r.to) else {
                continue;
            };
            let (a, b) = if is_old {
                (ctx.map(a), ctx.map(b))
            } else {
                (a.clone(), b.clone())
            };
            let arc = dts.arc_node(id);
            let mut other = BTreeMap::new();
            for l in ["closed", "contextElement", "usable", "targetRole"] {
                if let Some(v) = arc.attr(ns::XBRLDT, l) {
                    let v = v.trim();
                    let v = if l == "targetRole" {
                        short_role(&if is_old {
                            ctx.map_role(v)
                        } else {
                            v.to_string()
                        })
                    } else {
                        v.to_string()
                    };
                    other.insert(l.to_string(), v);
                }
            }
            m.insert(
                (a, b, short_arcrole(&r.arcrole)),
                EdgeAttrs {
                    order: r.order.to_string().parse().unwrap_or(0.0),
                    weight: r
                        .weight
                        .as_ref()
                        .map(|w| w.to_string().parse().unwrap_or(0.0)),
                    preferred_label: r.preferred_label.as_deref().map(String::from),
                    other,
                },
            );
        }
    }
    out
}

/// Plain-text report.
pub fn to_text(d: &TaxonomyDiff) -> String {
    let s = &d.summary;
    let mut o = String::new();
    o.push_str(&format!(
        "Taxonomy diff\n  old: {}\n  new: {}\n\n",
        d.old_entry.join(", "),
        d.new_entry.join(", ")
    ));
    o.push_str(&format!(
        "Concepts: {} -> {}  (+{} added, -{} removed, {} changed; {} label and {} reference changes)\n",
        s.concepts_old, s.concepts_new, s.concepts_added, s.concepts_removed, s.concepts_changed, s.label_changes, s.reference_changes
    ));
    o.push_str(&format!(
        "Roles: +{} added, -{} removed, {} redefined\n",
        s.roles_added, s.roles_removed, s.roles_changed
    ));
    o.push_str(&format!(
        "Relationships: +{} added, -{} removed, {} moved, {} changed, {} reordered (networks: +{} -{} ~{})\n",
        s.relationships_added, s.relationships_removed, s.relationships_moved, s.relationships_changed, s.relationships_reordered, s.networks_added, s.networks_removed, s.networks_changed
    ));
    if !d.namespace_renames.is_empty() {
        o.push_str("\nNamespaces\n");
        for (a, b) in &d.namespace_renames {
            o.push_str(&format!("  {} -> {}\n", a, b));
        }
    }
    let brief = |c: &ConceptBrief| {
        format!(
            "{}  {}  [{}{}{}{}]",
            c.name,
            c.label.as_deref().unwrap_or(""),
            c.type_name.as_deref().unwrap_or("-"),
            c.period_type
                .as_deref()
                .map(|p| format!(", {}", p))
                .unwrap_or_default(),
            c.balance
                .as_deref()
                .map(|p| format!(", {}", p))
                .unwrap_or_default(),
            if c.is_abstract { ", abstract" } else { "" }
        )
    };
    if !d.concepts_added.is_empty() {
        o.push_str(&format!("\nConcepts added ({})\n", d.concepts_added.len()));
        for c in &d.concepts_added {
            o.push_str(&format!("  + {}\n", brief(c)));
        }
    }
    if !d.concepts_removed.is_empty() {
        o.push_str(&format!(
            "\nConcepts removed ({})\n",
            d.concepts_removed.len()
        ));
        for c in &d.concepts_removed {
            o.push_str(&format!("  - {}\n", brief(c)));
        }
    }
    if !d.concepts_changed.is_empty() {
        o.push_str(&format!(
            "\nConcepts changed ({})\n",
            d.concepts_changed.len()
        ));
        for c in &d.concepts_changed {
            o.push_str(&format!(
                "  ~ {}  {}\n",
                c.name,
                c.label.as_deref().unwrap_or("")
            ));
            for f in &c.changes {
                o.push_str(&format!(
                    "      {}: {} -> {}\n",
                    f.field,
                    f.old.as_deref().unwrap_or("(none)").replace('\n', "; "),
                    f.new.as_deref().unwrap_or("(none)").replace('\n', "; ")
                ));
            }
        }
    }
    if !(d.roles_added.is_empty() && d.roles_removed.is_empty()) {
        o.push_str("\nRoles\n");
        for r in &d.roles_added {
            o.push_str(&format!(
                "  + {}  {}\n",
                r.uri,
                r.definition.as_deref().unwrap_or("")
            ));
        }
        for r in &d.roles_removed {
            o.push_str(&format!(
                "  - {}  {}\n",
                r.uri,
                r.definition.as_deref().unwrap_or("")
            ));
        }
    }
    for n in &d.networks {
        o.push_str(&format!(
            "\n[{}] {} ({}; {} -> {} relationships)\n    {}\n",
            n.kind.name(),
            n.definition.as_deref().unwrap_or(""),
            n.status,
            n.relationships_old,
            n.relationships_new,
            n.role
        ));
        for r in &n.added {
            o.push_str(&format!(
                "  + {} -> {}{}\n",
                r.from,
                r.to,
                r.weight
                    .map(|w| format!(" (weight {})", fmt_num(w)))
                    .unwrap_or_default()
            ));
        }
        for r in &n.removed {
            o.push_str(&format!("  - {} -> {}\n", r.from, r.to));
        }
        for m in &n.moved {
            o.push_str(&format!(
                "  > {} moved from {} to {}\n",
                m.concept, m.old_parent, m.new_parent
            ));
        }
        for c in n.changed.iter().filter(|c| c.field != "order") {
            o.push_str(&format!(
                "  ~ {} -> {}: {} {} -> {}\n",
                c.from,
                c.to,
                c.field,
                c.old.as_deref().unwrap_or("(none)"),
                c.new.as_deref().unwrap_or("(none)")
            ));
        }
        let ro = n.changed.iter().filter(|c| c.field == "order").count();
        if ro > 0 {
            o.push_str(&format!("  ({} relationship(s) reordered)\n", ro));
        }
    }
    o
}

pub use crate::html::to_html;
