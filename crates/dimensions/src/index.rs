//! The dimensional relationship index and DRS traversal.
//!
//! Everything here works on plain integers (concept indexes into `Dts::concepts`, interned
//! link-role ids, arc indexes) so the traversal can be unit-tested without a DTS and runs
//! without string hashing on hot paths.

use crate::fx::{FxMap, FxSet};

use indexmap::IndexMap;

/// The XDT arcroles.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    All,
    NotAll,
    HypercubeDimension,
    DimensionDomain,
    DomainMember,
    DimensionDefault,
}

/// `xbrldt:contextElement`.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Ctx {
    Segment,
    Scenario,
}

/// One effective XDT relationship with its `xbrldt:*` attributes decoded.
#[derive(Clone, Debug)]
pub struct DArc {
    /// `RelId.0` in the DTS (unused in tests).
    pub rel: u32,
    pub kind: Kind,
    /// Interned extended link role.
    pub elr: u32,
    /// Source concept index, `None` when the source is not a concept.
    pub from: Option<u32>,
    pub to: Option<u32>,
    pub target_role: Option<u32>,
    pub context: Option<Ctx>,
    pub closed: bool,
    pub usable: bool,
}

impl DArc {
    /// The link role where consecutive relationships are found.
    pub fn consecutive(&self) -> u32 {
        self.target_role.unwrap_or(self.elr)
    }
}

/// Result of exploring a dimension's domain in one link role.
#[derive(Default, Debug)]
pub struct DomainReach {
    /// Targets of usable relationships reachable from the dimension (domain included).
    pub usable: FxSet<u32>,
    /// Targets of `xbrldt:usable="false"` relationships.
    pub unusable: FxSet<u32>,
}

impl DomainReach {
    /// Valid members: reached by a usable arc and never by an unusable one.
    pub fn is_member(&self, m: u32) -> bool {
        self.usable.contains(&m) && !self.unusable.contains(&m)
    }
}

#[derive(Default)]
pub struct Index {
    pub arcs: Vec<DArc>,
    pub roles: Vec<String>,
    role_ids: FxMap<String, u32>,
    out: FxMap<(Kind, u32, u32), Vec<u32>>,
    out_any: FxMap<(Kind, u32), Vec<u32>>,
    dm_to: FxMap<u32, Vec<u32>>,
    /// Dimension → default member (first effective dimension-default wins).
    pub defaults: FxMap<u32, u32>,
}

const EMPTY: &[u32] = &[];

impl Index {
    pub fn new() -> Index {
        Index::default()
    }

    pub fn role(&mut self, uri: &str) -> u32 {
        if let Some(&i) = self.role_ids.get(uri) {
            return i;
        }
        let i = self.roles.len() as u32;
        self.roles.push(uri.to_string());
        self.role_ids.insert(uri.to_string(), i);
        i
    }

    pub fn role_id(&self, uri: &str) -> Option<u32> {
        self.role_ids.get(uri).copied()
    }

    pub fn push(&mut self, a: DArc) {
        let i = self.arcs.len() as u32;
        if let Some(f) = a.from {
            self.out.entry((a.kind, a.elr, f)).or_default().push(i);
            self.out_any.entry((a.kind, f)).or_default().push(i);
        }
        if a.kind == Kind::DomainMember {
            if let Some(t) = a.to {
                self.dm_to.entry(t).or_default().push(i);
            }
        }
        if a.kind == Kind::DimensionDefault {
            if let (Some(d), Some(m)) = (a.from, a.to) {
                self.defaults.entry(d).or_insert(m);
            }
        }
        self.arcs.push(a);
    }

    pub fn arc(&self, i: u32) -> &DArc {
        &self.arcs[i as usize]
    }

    /// Outgoing arcs of a kind from a concept in one link role.
    pub fn out(&self, kind: Kind, elr: u32, from: u32) -> &[u32] {
        self.out
            .get(&(kind, elr, from))
            .map(|v| v.as_slice())
            .unwrap_or(EMPTY)
    }

    /// Outgoing arcs of a kind from a concept in any link role.
    pub fn out_any(&self, kind: Kind, from: u32) -> &[u32] {
        self.out_any
            .get(&(kind, from))
            .map(|v| v.as_slice())
            .unwrap_or(EMPTY)
    }

    /// Incoming domain-member arcs.
    pub fn dm_to(&self, to: u32) -> &[u32] {
        self.dm_to.get(&to).map(|v| v.as_slice()).unwrap_or(EMPTY)
    }

    /// Has-hypercube arcs that apply to a primary item, grouped by the link role of the
    /// has-hypercube arc: its own, plus those inherited from ancestors through domain-member
    /// relationships of the same DRS (XDT 2.5.3.1).
    pub fn elr_hypercubes(&self, pri: u32) -> IndexMap<u32, Vec<u32>> {
        let mut out: IndexMap<u32, Vec<u32>> = IndexMap::new();
        let mut seen: FxSet<(Option<u32>, u32)> = FxSet::default();
        self.find_elr_hc(pri, None, &mut out, &mut seen);
        out
    }

    fn find_elr_hc(
        &self,
        pri: u32,
        elr: Option<u32>,
        out: &mut IndexMap<u32, Vec<u32>>,
        seen: &mut FxSet<(Option<u32>, u32)>,
    ) {
        if !seen.insert((elr, pri)) {
            return;
        }
        for kind in [Kind::All, Kind::NotAll] {
            let arcs = match elr {
                Some(e) => self.out(kind, e, pri),
                None => self.out_any(kind, pri),
            };
            for &a in arcs {
                let v = out.entry(self.arc(a).elr).or_default();
                if !v.contains(&a) {
                    v.push(a);
                }
            }
        }
        for &r in self.dm_to(pri) {
            let a = self.arc(r);
            if elr.is_none() || elr == Some(a.consecutive()) {
                if let Some(f) = a.from {
                    self.find_elr_hc(f, Some(a.elr), out, seen);
                }
            }
        }
    }

    /// The dimensions of a hypercube in a link role: `(dimension, domain link role)`.
    pub fn hypercube_dims(&self, hc: u32, elr: u32) -> Vec<(u32, u32)> {
        self.out(Kind::HypercubeDimension, elr, hc)
            .iter()
            .filter_map(|&i| {
                let a = self.arc(i);
                a.to.map(|d| (d, a.consecutive()))
            })
            .collect()
    }

    /// Explore the domain of an explicit dimension starting in `dom_elr`, following
    /// targetRoles across consecutive domain-member relationships.
    pub fn domain_reach(&self, dim: u32, dom_elr: u32) -> DomainReach {
        let mut r = DomainReach::default();
        let mut visited: FxSet<(u32, u32)> = FxSet::default();
        let mut stack: Vec<u32> = self.out(Kind::DimensionDomain, dom_elr, dim).to_vec();
        while let Some(i) = stack.pop() {
            let a = self.arc(i);
            let Some(to) = a.to else { continue };
            if a.usable {
                r.usable.insert(to);
            } else {
                r.unusable.insert(to);
            }
            let next = a.consecutive();
            if visited.insert((to, next)) {
                stack.extend_from_slice(self.out(Kind::DomainMember, next, to));
            }
        }
        r
    }

    /// The primary items of a DRS headed by `pri` in `elr`: `pri` and its usable
    /// domain-member descendants (following targetRoles).
    pub fn drs_primary_items(&self, pri: u32, elr: u32) -> FxSet<u32> {
        let mut items: FxSet<u32> = FxSet::default();
        items.insert(pri);
        let mut visited: FxSet<(u32, u32)> = FxSet::default();
        visited.insert((pri, elr));
        let mut stack: Vec<(u32, u32)> = vec![(pri, elr)];
        while let Some((c, e)) = stack.pop() {
            for &i in self.out(Kind::DomainMember, e, c) {
                let a = self.arc(i);
                let Some(to) = a.to else { continue };
                if a.usable {
                    items.insert(to);
                }
                let st = (to, a.consecutive());
                if visited.insert(st) {
                    stack.push(st);
                }
            }
        }
        items
    }

    /// Link roles a dimension's domain spans when entered in `dom_elr` (the start role and
    /// every targetRole met on the way).
    pub fn domain_roles(&self, dim: u32, dom_elr: u32) -> FxSet<u32> {
        let mut roles: FxSet<u32> = FxSet::default();
        roles.insert(dom_elr);
        let mut visited: FxSet<(u32, u32)> = FxSet::default();
        let mut stack: Vec<u32> = self.out(Kind::DimensionDomain, dom_elr, dim).to_vec();
        while let Some(i) = stack.pop() {
            let a = self.arc(i);
            let Some(to) = a.to else { continue };
            if let Some(t) = a.target_role {
                roles.insert(t);
            }
            let next = a.consecutive();
            if visited.insert((to, next)) {
                stack.extend_from_slice(self.out(Kind::DomainMember, next, to));
            }
        }
        roles
    }

    /// Directed cycle in the domain of `dim` (entered in `dom_elr`) within the DRS of
    /// hypercube `hc`. Returns the arcs of the cycle (closing arc first) when one exists.
    /// Domain-member arcs of every link role the domain spans are considered, and a cycle
    /// counts only when the closing arc is usable.
    pub fn domain_cycle(&self, hc: u32, dim: u32, dom_elr: u32) -> Option<Vec<u32>> {
        let roles: Vec<u32> = {
            let mut v: Vec<u32> = self.domain_roles(dim, dom_elr).into_iter().collect();
            v.sort();
            v
        };
        // colours: 1 = on the current path, 2 = finished
        let mut colour: FxMap<u32, u8> = FxMap::default();
        colour.insert(hc, 1);
        colour.insert(dim, 1);
        let mut path: Vec<u32> = Vec::new();
        for &i in self.out(Kind::DimensionDomain, dom_elr, dim) {
            if let Some(c) = self.cycle_dfs(i, &roles, &mut colour, &mut path) {
                return Some(c);
            }
        }
        None
    }

    fn cycle_dfs(
        &self,
        arc: u32,
        roles: &[u32],
        colour: &mut FxMap<u32, u8>,
        path: &mut Vec<u32>,
    ) -> Option<Vec<u32>> {
        let a = self.arc(arc);
        let to = a.to?;
        match colour.get(&to).copied() {
            Some(1) => {
                if a.usable {
                    let mut c = vec![arc];
                    c.extend(path.iter().rev());
                    return Some(c);
                }
                return None;
            }
            Some(_) => return None,
            None => {}
        }
        colour.insert(to, 1);
        path.push(arc);
        for &r in roles {
            for &i in self.out(Kind::DomainMember, r, to) {
                if let Some(c) = self.cycle_dfs(i, roles, colour, path) {
                    return Some(c);
                }
            }
        }
        path.pop();
        colour.insert(to, 2);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arc(kind: Kind, elr: u32, from: u32, to: u32) -> DArc {
        DArc {
            rel: 0,
            kind,
            elr,
            from: Some(from),
            to: Some(to),
            target_role: None,
            context: Some(Ctx::Segment),
            closed: false,
            usable: true,
        }
    }

    // concepts: 0 pri, 1 hc, 2 dim, 3 domain, 4 mem A, 5 mem B, 6 child pri
    fn simple() -> Index {
        let mut ix = Index::new();
        let l = ix.role("L");
        let m = ix.role("M");
        ix.push(arc(Kind::All, l, 0, 1));
        ix.push(arc(Kind::HypercubeDimension, l, 1, 2));
        ix.push(DArc {
            target_role: Some(m),
            ..arc(Kind::DimensionDomain, l, 2, 3)
        });
        ix.push(arc(Kind::DomainMember, m, 3, 4));
        ix.push(DArc {
            usable: false,
            ..arc(Kind::DomainMember, m, 3, 5)
        });
        ix.push(arc(Kind::DomainMember, l, 0, 6));
        ix
    }

    #[test]
    fn inheritance_through_domain_member() {
        let ix = simple();
        let l = ix.role_id("L").unwrap();
        let h = ix.elr_hypercubes(6);
        assert_eq!(h.len(), 1);
        assert_eq!(h[&l], vec![0]);
        // a child linked in another role does not inherit
        let mut ix2 = simple();
        let x = ix2.role("X");
        ix2.push(arc(Kind::DomainMember, x, 0, 7));
        assert!(ix2.elr_hypercubes(7).is_empty());
    }

    #[test]
    fn target_role_navigation_and_usable() {
        let ix = simple();
        let l = ix.role_id("L").unwrap();
        let dims = ix.hypercube_dims(1, l);
        assert_eq!(dims.len(), 1);
        let (d, dom_elr) = dims[0];
        assert_eq!(d, 2);
        assert_eq!(dom_elr, l);
        let r = ix.domain_reach(2, dom_elr);
        assert!(r.is_member(3));
        assert!(r.is_member(4));
        assert!(!r.is_member(5));
        // a domain-member arc in L (not the targetRole) is not followed
        let mut ix2 = simple();
        ix2.push(arc(Kind::DomainMember, l, 3, 9));
        assert!(!ix2.domain_reach(2, l).is_member(9));
    }

    #[test]
    fn inherited_through_target_role() {
        // P -(L, targetRole M)-> C -(M)-> D: D inherits P's hypercube in L
        let mut ix = Index::new();
        let l = ix.role("L");
        let m = ix.role("M");
        ix.push(arc(Kind::All, l, 0, 1));
        ix.push(DArc {
            target_role: Some(m),
            ..arc(Kind::DomainMember, l, 0, 10)
        });
        ix.push(arc(Kind::DomainMember, m, 10, 11));
        let h = ix.elr_hypercubes(11);
        assert_eq!(h.get(&l).map(|v| v.len()), Some(1));
        assert!(ix.drs_primary_items(0, l).contains(&11));
    }

    #[test]
    fn directed_cycle() {
        let mut ix = simple();
        let m = ix.role_id("M").unwrap();
        let l = ix.role_id("L").unwrap();
        assert!(ix.domain_cycle(1, 2, l).is_none());
        ix.push(arc(Kind::DomainMember, m, 4, 3));
        assert!(ix.domain_cycle(1, 2, l).is_some());
    }

    #[test]
    fn diamond_is_not_a_cycle() {
        let mut ix = Index::new();
        let l = ix.role("L");
        ix.push(arc(Kind::DimensionDomain, l, 2, 3));
        ix.push(arc(Kind::DomainMember, l, 3, 4));
        ix.push(arc(Kind::DomainMember, l, 3, 5));
        ix.push(arc(Kind::DomainMember, l, 4, 6));
        ix.push(arc(Kind::DomainMember, l, 5, 6));
        assert!(ix.domain_cycle(1, 2, l).is_none());
    }
}
