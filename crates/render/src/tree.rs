//! Presentation trees: the walk Arelle's `--pre` view does (roles sorted by definition, root
//! concepts in first-appearance order, children by arc order, loops shown once and not
//! descended), and label selection with Arelle's preferences (link role hint, priority,
//! language fallbacks).

use std::collections::{HashMap, HashSet};

use crossfoot_core::{arcrole, role, Dts, Endpoint, QName, RelId};

#[derive(Clone, Debug)]
pub struct TreeRow {
    pub concept: QName,
    pub depth: usize,
    pub preferred_label: Option<String>,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct Tree {
    pub role: String,
    pub definition: String,
    pub rows: Vec<TreeRow>,
}

/// Role definition as Arelle shows it: the roleType definition, else the URI.
pub fn role_definition(dts: &Dts, uri: &str) -> String {
    dts.role_types
        .get(uri)
        .and_then(|v| v.first())
        .and_then(|r| r.definition.as_ref())
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| uri.to_string())
}

/// Depth-first discovery rank of every DTS document (entry points in order, children in
/// discovery order) — the order Arelle loads documents in.
pub fn dfs_rank(dts: &Dts) -> Vec<usize> {
    let n = dts.documents.len();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for (i, d) in dts.documents.iter().enumerate() {
        for (from, _) in &d.referenced_by {
            match from {
                Some(p) if (p.0 as usize) < n => children[p.0 as usize].push(i),
                None => roots.push(i),
                _ => {}
            }
        }
    }
    let mut rank = vec![usize::MAX; n];
    let mut next = 0;
    for r in roots.into_iter().chain(0..n) {
        if rank[r] != usize::MAX {
            continue;
        }
        let mut stack = vec![r];
        while let Some(d) = stack.pop() {
            if rank[d] != usize::MAX {
                continue;
            }
            rank[d] = next;
            next += 1;
            for &c in children[d].iter().rev() {
                if rank[c] == usize::MAX {
                    stack.push(c);
                }
            }
        }
    }
    rank
}

/// Label lookup with Arelle's rules.
pub struct Labels<'a> {
    dts: &'a Dts,
    /// concept → label relationships (concept-label arcrole), in network order.
    by_concept: HashMap<QName, Vec<RelId>>,
    multi_roles: bool,
    lang: String,
}

impl<'a> Labels<'a> {
    pub fn new(dts: &'a Dts, lang: Option<&str>) -> Labels<'a> {
        let mut by_concept: HashMap<QName, Vec<RelId>> = HashMap::new();
        let mut roles: HashSet<&str> = HashSet::new();
        for (id, r) in dts.relationships(arcrole::CONCEPT_LABEL, None) {
            if let Endpoint::Concept(q) = &r.from {
                by_concept.entry(q.clone()).or_default().push(id);
                roles.insert(&r.link_role);
            }
        }
        // Arelle discovers the DTS depth-first; equal-priority labels resolve in that order.
        let rank = dfs_rank(dts);
        for v in by_concept.values_mut() {
            v.sort_by_key(|id| {
                rank.get(dts.rel(*id).doc.0 as usize)
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        Labels {
            dts,
            by_concept,
            multi_roles: roles.len() > 1,
            lang: lang.unwrap_or("en").to_ascii_lowercase(),
        }
    }

    /// Label text for `concept` with label role `pref` (standard label when `None`), falling
    /// back to the prefixed QName.
    pub fn label(
        &self,
        concept: &QName,
        pref: Option<&str>,
        link_role_hint: Option<&str>,
    ) -> String {
        self.find(concept, pref, link_role_hint)
            .unwrap_or_else(|| self.qname_text(concept))
    }

    pub fn qname_text(&self, concept: &QName) -> String {
        let q = self
            .dts
            .concept(concept)
            .map(|c| &c.qname)
            .unwrap_or(concept);
        if q.prefix.is_empty() {
            q.local.to_string()
        } else {
            format!("{}:{}", q.prefix, q.local)
        }
    }

    pub fn find(
        &self,
        concept: &QName,
        pref: Option<&str>,
        link_role_hint: Option<&str>,
    ) -> Option<String> {
        let want = pref.unwrap_or(role::LABEL);
        let rels = self.by_concept.get(concept)?;
        let res_role = |id: &RelId| -> Option<(&str, Option<&str>, crossfoot_core::ResourceId)> {
            let r = self.dts.rel(*id);
            match &r.to {
                Endpoint::Resource(rid) => {
                    let res = self.dts.resource(*rid);
                    Some((
                        res.role.as_deref().unwrap_or(role::LABEL),
                        res.lang.as_deref(),
                        *rid,
                    ))
                }
                _ => None,
            }
        };
        let mut cands: Vec<RelId> = rels
            .iter()
            .copied()
            .filter(|id| res_role(id).map(|(r, _, _)| r == want).unwrap_or(false))
            .collect();
        if let (Some(hint), true) = (link_role_hint, self.multi_roles) {
            let hinted: Vec<RelId> = cands
                .iter()
                .copied()
                .filter(|id| &*self.dts.rel(*id).link_role == hint)
                .collect();
            let default: Vec<RelId> = cands
                .iter()
                .copied()
                .filter(|id| &*self.dts.rel(*id).link_role == role::LINK)
                .collect();
            if !hinted.is_empty() {
                cands = hinted;
            } else if !default.is_empty() {
                cands = default;
            }
        }
        cands.sort_by_key(|id| std::cmp::Reverse(self.dts.rel(*id).priority));
        let lang = self.lang.as_str();
        let base = lang.split('-').next().unwrap_or(lang);
        let mut shorter: Option<(usize, crossfoot_core::ResourceId)> = None;
        let mut longer: Option<(usize, crossfoot_core::ResourceId)> = None;
        let mut regional: Option<crossfoot_core::ResourceId> = None;
        for id in &cands {
            let Some((_, l, rid)) = res_role(id) else {
                continue;
            };
            let l = l.map(|s| s.to_ascii_lowercase()).filter(|s| !s.is_empty());
            match l {
                Some(ref ll) if ll == lang => return Some(self.text(rid)),
                None if lang.is_empty() => return Some(self.text(rid)),
                Some(ll) => {
                    if ll.starts_with(lang) {
                        if longer.map(|(n, _)| n > ll.len()).unwrap_or(true) {
                            longer = Some((ll.len(), rid));
                        }
                    } else if lang.starts_with(&ll) {
                        if shorter.map(|(n, _)| n < ll.len()).unwrap_or(true) {
                            shorter = Some((ll.len(), rid));
                        }
                    } else if ll.starts_with(base) && regional.is_none() {
                        regional = Some(rid);
                    }
                }
                None => {}
            }
        }
        shorter
            .map(|s| s.1)
            .or(longer.map(|l| l.1))
            .or(regional)
            .map(|rid| self.text(rid))
    }

    fn text(&self, rid: crossfoot_core::ResourceId) -> String {
        self.dts
            .resource_node(rid)
            .string_value()
            .trim()
            .to_string()
    }
}

/// The presentation tree of one link role.
pub fn tree(dts: &Dts, labels: &Labels<'_>, link_role: &str) -> Tree {
    let mut children: HashMap<QName, Vec<(usize, RelId)>> = HashMap::new();
    let mut from_order: Vec<QName> = Vec::new();
    let mut seen_from: HashSet<QName> = HashSet::new();
    let mut to_count: HashMap<QName, usize> = HashMap::new();
    // Arelle orders the whole relationship set by `order` (stable), so root order is the
    // first appearance of a parent in that sorted list.
    let mut rels: Vec<(usize, RelId)> = dts
        .relationships(arcrole::PARENT_CHILD, Some(link_role))
        .enumerate()
        .map(|(seq, (id, _))| (seq, id))
        .collect();
    rels.sort_by(|a, b| {
        dts.rel(a.1)
            .order
            .cmp(&dts.rel(b.1).order)
            .then(a.0.cmp(&b.0))
    });
    for &(seq, id) in &rels {
        let r = dts.rel(id);
        let (Endpoint::Concept(f), Endpoint::Concept(t)) = (&r.from, &r.to) else {
            continue;
        };
        if seen_from.insert(f.clone()) {
            from_order.push(f.clone());
        }
        children.entry(f.clone()).or_default().push((seq, id));
        *to_count.entry(t.clone()).or_default() += 1;
    }
    let roots: Vec<QName> = from_order
        .iter()
        .filter(|f| {
            let tc = to_count.get(*f).copied().unwrap_or(0);
            if tc == 0 {
                return true;
            }
            // a root whose only arc is a self loop
            let kids = &children[*f];
            tc == 1
                && kids.len() == 1
                && matches!(&dts.rel(kids[0].1).to, Endpoint::Concept(t) if t == *f)
        })
        .cloned()
        .collect();
    let mut rows = Vec::new();
    let mut visited: HashSet<QName> = HashSet::new();
    #[allow(clippy::too_many_arguments)]
    fn walk(
        dts: &Dts,
        labels: &Labels<'_>,
        link_role: &str,
        children: &HashMap<QName, Vec<(usize, RelId)>>,
        c: &QName,
        pref: Option<String>,
        depth: usize,
        visited: &mut HashSet<QName>,
        rows: &mut Vec<TreeRow>,
    ) {
        let label = labels.label(c, pref.as_deref(), Some(link_role));
        rows.push(TreeRow {
            concept: c.clone(),
            depth,
            preferred_label: pref,
            label,
        });
        if visited.contains(c) {
            return;
        }
        visited.insert(c.clone());
        if let Some(kids) = children.get(c) {
            for (_, id) in kids {
                let r = dts.rel(*id);
                if let Endpoint::Concept(t) = &r.to {
                    let p = r
                        .preferred_label
                        .as_ref()
                        .map(|s| s.to_string())
                        .filter(|s| !s.is_empty());
                    walk(
                        dts,
                        labels,
                        link_role,
                        children,
                        t,
                        p,
                        depth + 1,
                        visited,
                        rows,
                    );
                }
            }
        }
        visited.remove(c);
    }
    for r in &roots {
        walk(
            dts,
            labels,
            link_role,
            &children,
            r,
            None,
            0,
            &mut visited,
            &mut rows,
        );
    }
    Tree {
        role: link_role.to_string(),
        definition: role_definition(dts, link_role),
        rows,
    }
}

/// Presentation trees of every link role, sorted by (definition, role URI).
pub fn trees(dts: &Dts, lang: Option<&str>) -> Vec<Tree> {
    let labels = Labels::new(dts, lang);
    let mut roles: Vec<(String, String)> = dts
        .link_roles(arcrole::PARENT_CHILD)
        .iter()
        .map(|r| (role_definition(dts, r), r.to_string()))
        .collect();
    roles.sort();
    roles
        .iter()
        .map(|(_, r)| tree(dts, &labels, r))
        .filter(|t| !t.rows.is_empty())
        .collect()
}
