//! Pull first-stop observations back to checked phase entries.
use crate::model::{Algebra, Artifact, Cell, Jump, Matrix, Row, Source, Tree};

use super::{after_row, classify_newton, compose, factor_observation, Error, Factorization, NewtonEvidence};

#[derive(Clone, Debug)]
pub(crate) struct Orbit {
    pub order: Vec<usize>,
    pub before: Vec<u128>,
    pub watched: Vec<usize>,
    pub repeat_from: Option<usize>,
    pub cycle_cost: u128,
}
#[derive(Clone, Debug)]
pub(crate) struct RankedGuard {
    pub at: usize,
    pub when: Row,
    pub arg: Row,
    pub service: String,
    pub reply: usize,
    pub observer: Observation,
}

/// Pulled back from the same observation expression across the checked prefix.
#[derive(Clone, Debug)]
pub(crate) enum Observation {
    Once(Row),
    Feedback {row: Row,multiplier:u64,increment:u64},
    Newton(Vec<Row>),
}

pub(super) struct CheckedObservations {
    pub(super) orbits: Vec<Orbit>,
    pub(super) guards: Vec<Vec<RankedGuard>>,
    pub(super) lifetimes: Option<Vec<Option<usize>>>,
}

pub(super) fn check(
    source: &Source,
    artifact: &Artifact,
    trees: &[Tree],
    jumps: &[Vec<Option<Jump>>],
    d: usize,
    identity: &Matrix,
) -> Result<CheckedObservations, Error> {
    let watches: Vec<_> = source
        .phases
        .iter()
        .map(|p| p.cells.iter().any(|c| matches!(c, Cell::Request { .. })))
        .collect();
    let orbits = if watches.contains(&true) {
        (0..source.phases.len())
            .map(|p| orbit(source, p, &watches))
            .collect()
    } else {
        Vec::new()
    };
    let guards = check_guards(source, jumps, &orbits, &watches, d, identity)?;
    let lifetimes = check_lifetimes(source, artifact, trees, d)?;
    Ok(CheckedObservations { orbits, guards, lifetimes })
}

fn orbit(source: &Source, start: usize, watches: &[bool]) -> Orbit {
    let mut entries = vec![None; source.phases.len()];
    let mut order = Vec::new();
    let mut before = Vec::new();
    let mut watched = Vec::new();
    let mut total = 0;
    let mut at = Some(start);
    while let Some(phase) = at {
        if entries[phase].is_some() {
            break;
        }
        entries[phase] = Some(order.len());
        if watches[phase] {
            watched.push(order.len());
        }
        order.push(phase);
        before.push(total);
        total += source.phases[phase].cells.len() as u128;
        at = source.phases[phase].next;
    }
    let repeat_from = at.and_then(|phase| entries[phase]);
    let cycle_cost = repeat_from.map_or(0, |i| total - before[i]);
    Orbit { order, before, watched, repeat_from, cycle_cost }
}

fn cycle_matrix(
    cycle: &Orbit, jumps: &[Vec<Option<Jump>>], d: usize, identity: &Matrix,
) -> Result<Option<Matrix>, Error> {
    if cycle.repeat_from != Some(0) {
        return Ok(None);
    }
    let start = cycle.order[0];
    let mut phase = start;
    let mut product = identity.clone();
    let mut remaining = cycle.order.len();
    let mut level = 0;
    while remaining > 0 {
        if remaining & 1 != 0 {
            let jump = jumps[phase][level].as_ref().ok_or(Error::Orbit(phase))?;
            product = compose(&jump.matrix, &product, d, Algebra::Affine);
            phase = jump.to.ok_or(Error::Orbit(phase))?;
        }
        remaining >>= 1;
        level += 1;
    }
    if phase != start {
        return Err(Error::Orbit(start));
    }
    Ok(Some(product))
}

pub(super) fn quiet_cycle(source:&Source,jumps:&[Vec<Option<Jump>>],phase:usize,d:usize)
    -> Option<Matrix>
{
    source.phases.get(phase)?;
    let watches:Vec<_>=source.phases.iter().map(|p|
        p.cells.iter().any(|c|matches!(c,Cell::Request{..}))).collect();
    let cycle=orbit(source,phase,&watches);
    if !cycle.watched.is_empty() {return None;}
    let identity=(0..d*d).map(|i|u64::from(i%d==i/d)).collect();
    cycle_matrix(&cycle,jumps,d,&identity).ok().flatten()
}


fn check_guards(
    source: &Source, jumps: &[Vec<Option<Jump>>], orbits: &[Orbit], watches: &[bool],
    d: usize, identity: &Matrix,
) -> Result<Vec<Vec<RankedGuard>>, Error> {
    source.phases.iter().enumerate().map(|(phase,p)| {
        if !watches[phase] {
            return Ok(Vec::new());
        }
        let cycle = cycle_matrix(&orbits[phase], jumps, d, identity)?;
        let mut prefix = identity.clone();
        let mut ranked = Vec::new();
        for (at, cell) in p.cells.iter().enumerate() {
            match cell {
                Cell::Write { dst, row } => {
                    let changed = after_row(row, &prefix, d, Algebra::Affine);
                    prefix[dst*d..(dst+1)*d].copy_from_slice(&changed);
                }
                Cell::Transfer { matrix } => prefix = compose(matrix, &prefix, d, Algebra::Affine),
                Cell::Request { when, arg, service, reply } => {
                    let anchor = after_row(when, &prefix, d, Algebra::Affine);
                    let observer = if let Some(cycle)=&cycle {
                        // Arity of today's exact first-zero solver; it is
                        // not an x86 meaning or a hypothesized input family.
                        const ROOT_TERMS:usize=3;
                        let next=after_row(&anchor,cycle,d,Algebra::Affine);
                        if let Some(Factorization::Factors {coefficients,constant})=
                            factor_observation(std::slice::from_ref(&anchor),&next)
                        {
                            Observation::Feedback {row:anchor,multiplier:coefficients[0],increment:constant}
                        } else {
                            let classified=classify_newton(cycle,&anchor,ROOT_TERMS)
                                .map_err(|cause|Error::NewtonAnalysis {phase,at,cause})?;
                            match classified {
                                NewtonEvidence::Closed(rows)=>Observation::Newton(rows),
                                NewtonEvidence::Outside{order,input,difference}=>{
                                    return Err(Error::OutsideNewtonCap {
                                        phase,at,order,input,difference,
                                    });
                                }
                            }
                        }
                    } else {Observation::Once(anchor)};
                    ranked.push(RankedGuard {
                        at,when:when.clone(),arg:arg.clone(),service:service.clone(),
                        reply:*reply,observer,
                    });
                }
            }
        }
        Ok(ranked)
    }).collect()
}

fn check_lifetimes(source: &Source, claim: &Artifact, trees: &[Tree], d: usize) -> Result<Option<Vec<Option<usize>>>, Error> {
    let n = source.words;
    if source.algebra != Algebra::Or {
        return if claim.lifetimes.is_none() { Ok(None) } else { Err(Error::LifetimeShape) };
    }
    let existing = claim.lifetimes.as_ref().filter(|l| l.len() == n).ok_or(Error::LifetimeShape)?;
    for (i, &life) in existing.iter().enumerate() {
        if life.is_some_and(|x| x == 0 || x > n) {
            return Err(Error::LifetimeNumber(i));
        }
    }
    let relation = &trees[0].nodes[1];
    for src in 0..n {
        let mut length = Some(1usize);
        // Outgoing edge src→dst is at row dst, column src.
        for dst in 0..n {
            if relation[dst*d+src] == 0 {
                continue;
            }
            match existing[dst] {
                Some(child) => length = length.map(|h| h.max(child+1)),
                None => { length = None; break; }
            }
        }
        if existing[src] != length {
            return Err(Error::LifetimeEdge(src));
        }
    }
    Ok(Some(existing.clone()))
}
