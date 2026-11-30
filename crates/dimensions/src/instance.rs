//! Instance dimensional validity (`xbrldie:*`).

use crate::fx::{FxMap, FxSet};

use crossfoot_core::{ns, Context, Diagnostic, Dts, Fact, Frag, Instance, InstanceSource, Node};

use crate::build::{concept_index, Concepts};
use crate::index::{Ctx, DomainReach, Index, Kind};

/// A dimension value's member.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mem {
    /// Explicit member (concept index, `None` when the QName is not a global element).
    Explicit(Option<u32>),
    Typed,
}

/// Dimensional content of one context element (segment or scenario).
#[derive(Default, Debug)]
struct Container {
    /// Dimension concept → member (first occurrence; repeats are errors).
    dims: Vec<(u32, Mem)>,
    /// Non-XDT child elements.
    other: usize,
}

impl Container {
    fn get(&self, d: u32) -> Option<Mem> {
        self.dims.iter().find(|(x, _)| *x == d).map(|(_, m)| *m)
    }
}

#[derive(Default, Debug)]
struct CtxDims {
    seg: Container,
    scen: Container,
}

impl CtxDims {
    fn container(&self, c: Option<Ctx>) -> Option<&Container> {
        match c {
            Some(Ctx::Segment) => Some(&self.seg),
            Some(Ctx::Scenario) => Some(&self.scen),
            None => None,
        }
    }
}

/// One has-hypercube relationship, resolved for checking.
struct HcCheck {
    ctx: Option<Ctx>,
    closed: bool,
    negate: bool,
    /// (dimension, domain link role, typed)
    dims: Vec<(u32, u32, bool)>,
}

/// The DRS of a primary item: per link role, the hypercubes that must all be satisfied.
struct Drs {
    elrs: Vec<Vec<HcCheck>>,
}

struct Validator<'a> {
    ix: &'a Index,
    cs: &'a Concepts,
    reach: FxMap<(u32, u32), DomainReach>,
}

impl<'a> Validator<'a> {
    fn drs(&self, groups: &[Vec<u32>]) -> Drs {
        let mut elrs = Vec::with_capacity(groups.len());
        for arcs in groups {
            let mut v = Vec::with_capacity(arcs.len());
            for &i in arcs {
                let a = self.ix.arc(i);
                let dims = match a.to {
                    Some(hc) => self
                        .ix
                        .hypercube_dims(hc, a.consecutive())
                        .into_iter()
                        .map(|(d, e)| (d, e, self.cs.is_typed(d)))
                        .collect(),
                    None => Vec::new(),
                };
                v.push(HcCheck {
                    ctx: a.context,
                    closed: a.closed,
                    negate: a.kind == Kind::NotAll,
                    dims,
                });
            }
            elrs.push(v);
        }
        Drs { elrs }
    }

    fn usable(&mut self, dim: u32, dom_elr: u32, mem: u32) -> bool {
        let ix = self.ix;
        self.reach
            .entry((dim, dom_elr))
            .or_insert_with(|| ix.domain_reach(dim, dom_elr))
            .is_member(mem)
    }

    fn hc_valid(&mut self, hc: &HcCheck, cd: &CtxDims) -> bool {
        let empty = Container::default();
        let cont = cd.container(hc.ctx).unwrap_or(&empty);
        let mut valid = true;
        let mut used = 0usize;
        if hc.closed && cont.other > 0 {
            valid = false;
        } else {
            for &(dim, dom_elr, typed) in &hc.dims {
                let mem = match cont.get(dim) {
                    Some(m) => {
                        used += 1;
                        m
                    }
                    None => match self.ix.defaults.get(&dim) {
                        Some(&d) => Mem::Explicit(Some(d)),
                        None => {
                            valid = false;
                            continue;
                        }
                    },
                };
                if !typed {
                    let ok = match mem {
                        Mem::Explicit(Some(m)) => self.usable(dim, dom_elr, m),
                        _ => false,
                    };
                    if !ok {
                        valid = false;
                    }
                }
            }
        }
        if hc.closed && cont.dims.len() > used {
            valid = false;
        }
        if hc.negate {
            !valid
        } else {
            valid
        }
    }

    fn fact_valid(&mut self, drs: &Drs, cd: &CtxDims) -> bool {
        for hcs in &drs.elrs {
            let mut ok = true;
            for hc in hcs {
                if !self.hc_valid(hc, cd) {
                    ok = false;
                    break;
                }
            }
            if ok {
                return true;
            }
        }
        false
    }
}

fn fact_node<'a>(inst: &'a Instance, f: &Fact) -> Option<Node<'a>> {
    let fr: Option<Frag> = f.inline.as_ref().and_then(|i| i.element).or(f.node);
    fr.map(|fr| inst.node(fr))
}

/// Parse a context's segment and scenario; report structural dimension errors.
fn parse_context(
    dts: &Dts,
    inst: &Instance,
    cs: &Concepts,
    ix: &Index,
    (ctx_id, ctx): (&str, &Context),
    out: &mut Vec<Diagnostic>,
) -> CtxDims {
    let mut cd = CtxDims::default();
    for (which, fr) in [(Ctx::Segment, ctx.segment), (Ctx::Scenario, ctx.scenario)] {
        let Some(fr) = fr else { continue };
        let el = inst.node(fr);
        let mut cont = Container::default();
        for m in el.elements() {
            let is_dim =
                m.ns() == ns::XBRLDI && matches!(m.local(), "explicitMember" | "typedMember");
            if !is_dim {
                cont.other += 1;
                continue;
            }
            let typed = m.local() == "typedMember";
            let dim_lex = m.att("dimension").unwrap_or("").trim();
            let dim_q = m.resolve_qname(dim_lex, false);
            let dim = dim_q.as_ref().and_then(|q| concept_index(dts, q));
            let dim_ok = dim
                .map(|d| cs.is_dimension(Some(d)) && cs.is_typed(d) == typed)
                .unwrap_or(false);
            if !dim_ok {
                let code = if typed {
                    "xbrldie:TypedMemberNotTypedDimensionError"
                } else {
                    "xbrldie:ExplicitMemberNotExplicitDimensionError"
                };
                out.push(
                    Diagnostic::error(
                        code,
                        format!(
                            "context {}: {} is not an appropriate dimension",
                            ctx_id, dim_lex
                        ),
                    )
                    .at(m),
                );
            }
            let mem = if typed {
                if dim_ok {
                    check_typed(dts, dim.unwrap(), m, ctx_id, out);
                }
                Mem::Typed
            } else {
                let text = m.string_value();
                let mq = m.resolve_qname(text.trim(), true);
                let mc = mq.as_ref().and_then(|q| concept_index(dts, q));
                match mc {
                    None => {
                        out.push(
                            Diagnostic::error(
                                "xbrldie:ExplicitMemberUndefinedQNameError",
                                format!(
                                    "context {}: explicit member {} of {} is not a global element",
                                    ctx_id,
                                    text.trim(),
                                    dim_lex
                                ),
                            )
                            .at(m),
                        );
                    }
                    Some(mc) => {
                        if let Some(d) = dim {
                            if ix.defaults.get(&d) == Some(&mc) {
                                out.push(
                                    Diagnostic::error(
                                        "xbrldie:DefaultValueUsedInInstanceError",
                                        format!(
                                            "context {}: member {} is the default of dimension {}",
                                            ctx_id,
                                            text.trim(),
                                            dim_lex
                                        ),
                                    )
                                    .at(m),
                                );
                            }
                        }
                    }
                }
                Mem::Explicit(mc)
            };
            if let Some(d) = dim {
                let repeated =
                    cont.get(d).is_some() || (which == Ctx::Scenario && cd.seg.get(d).is_some());
                if repeated {
                    out.push(
                        Diagnostic::error(
                            "xbrldie:RepeatedDimensionInInstanceError",
                            format!("context {}: dimension {} is repeated", ctx_id, dim_lex),
                        )
                        .at(m),
                    );
                } else {
                    cont.dims.push((d, mem));
                }
            }
        }
        match which {
            Ctx::Segment => cd.seg = cont,
            Ctx::Scenario => cd.scen = cont,
        }
    }
    cd
}

fn check_typed(dts: &Dts, dim: u32, m: Node<'_>, ctx_id: &str, out: &mut Vec<Diagnostic>) {
    let concept = &dts.concepts[dim as usize];
    let children: Vec<Node<'_>> = m.elements().collect();
    let problem = if children.is_empty() {
        Some("missing content".to_string())
    } else if children.len() > 1 {
        Some("multiple contents".to_string())
    } else {
        match &concept.typed_domain {
            None => Some("no typed domain element declaration".to_string()),
            Some(td) => {
                let c = children[0];
                if c.name() != td {
                    Some(format!("wrong content {}", c.name().lexical()))
                } else {
                    let errs = dts.schemas.validate_element(c, Some(td));
                    errs.first()
                        .map(|e| format!("invalid content: {}", e.message))
                }
            }
        }
    };
    if let Some(p) = problem {
        out.push(
            Diagnostic::error(
                "xbrldie:IllegalTypedDimensionContentError",
                format!(
                    "context {}: typed dimension {} has {}",
                    ctx_id,
                    concept.qname.lexical(),
                    p
                ),
            )
            .at(m),
        );
    }
}

pub fn validate(dts: &Dts, inst: &Instance, ix: &Index, cs: &Concepts) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    // An inline target instance only contains the contexts its facts refer to (iXBRL 1.1
    // §4.1; Arelle discovers no others), so unreferenced ix:resources contexts are skipped.
    let used: Option<FxSet<usize>> = match inst.source {
        InstanceSource::Inline { .. } => Some(
            inst.facts
                .iter()
                .filter_map(|f| {
                    f.context
                        .as_ref()
                        .and_then(|c| inst.contexts.get_index_of(c))
                })
                .collect(),
        ),
        InstanceSource::Xml => None,
    };
    let mut ctxs: Vec<CtxDims> = Vec::with_capacity(inst.contexts.len());
    for (i, (id, c)) in inst.contexts.iter().enumerate() {
        if used.as_ref().is_some_and(|u| !u.contains(&i)) {
            ctxs.push(CtxDims::default());
            continue;
        }
        ctxs.push(parse_context(dts, inst, cs, ix, (id, c), &mut out));
    }
    let mut v = Validator {
        ix,
        cs,
        reach: FxMap::default(),
    };
    // concept → index into `drs_list` (None: no hypercubes, always valid)
    let mut drs_of: FxMap<u32, Option<usize>> = FxMap::default();
    let mut drs_list: Vec<Drs> = Vec::new();
    let mut drs_by_key: FxMap<Vec<Vec<u32>>, usize> = FxMap::default();
    let mut verdict: FxMap<(usize, usize), bool> = FxMap::default();
    for (_, f) in inst.items() {
        let Some(ci) = concept_index(dts, &f.concept) else {
            continue;
        };
        let Some(ctx_i) = f
            .context
            .as_ref()
            .and_then(|c| inst.contexts.get_index_of(c))
        else {
            continue;
        };
        let d = *drs_of.entry(ci).or_insert_with(|| {
            let groups: Vec<Vec<u32>> = ix.elr_hypercubes(ci).into_values().collect();
            if groups.is_empty() {
                return None;
            }
            if let Some(&i) = drs_by_key.get(&groups) {
                return Some(i);
            }
            drs_list.push(v.drs(&groups));
            drs_by_key.insert(groups, drs_list.len() - 1);
            Some(drs_list.len() - 1)
        });
        let Some(d) = d else { continue };
        let ok = match verdict.get(&(d, ctx_i)) {
            Some(&ok) => ok,
            None => {
                let ok = v.fact_valid(&drs_list[d], &ctxs[ctx_i]);
                verdict.insert((d, ctx_i), ok);
                ok
            }
        };
        if !ok {
            let mut diag = Diagnostic::error(
                "xbrldie:PrimaryItemDimensionallyInvalidError",
                format!(
                    "fact {} (context {}) is not dimensionally valid",
                    f.concept.lexical(),
                    f.context.as_deref().unwrap_or("")
                ),
            );
            if let Some(n) = fact_node(inst, f) {
                diag = diag.at(n);
            }
            out.push(diag);
        }
    }
    out
}
