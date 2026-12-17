//! Pull first-stop observations back to checked phase entries.
use crate::model::{Algebra, Artifact, Cell, Jump, Matrix, Phase, Row, Source, Tree};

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
    pub observer: Observation,
    pub action: GuardAction,
}

#[derive(Clone, Debug)]
pub(crate) enum GuardAction {
    Request {arg:Row,service:String,reply:usize},
    Redirect {target:usize},
    Close,
}

/// Pulled back from the same observation expression across the checked prefix.
#[derive(Clone, Debug)]
pub(crate) enum Observation {
    Once(Row),
    Feedback {row: Row,multiplier:u64,increment:u64},
    Newton(Vec<Row>),
    CubicFold { rows: Vec<Row>, shift: u32 },
}

pub(super) struct CheckedObservations {
    pub(super) orbits: Vec<Orbit>,
    pub(super) guards: Vec<Vec<RankedGuard>>,
    pub(super) lifetimes: Option<Vec<Option<usize>>>,
    pub(super) max_redirects: usize,
    pub(super) has_cubic: bool,
}

pub(super) fn check(
    source: &Source,
    artifact: &Artifact,
    trees: &[Tree],
    jumps: &[Vec<Option<Jump>>],
    d: usize,
    identity: &Matrix,
) -> Result<CheckedObservations, Error> {
    let (watches,has_redirects)=watches(source);
    let max_redirects=if has_redirects {redirect_bound(source)?} else {0};
    let orbits = if watches.contains(&true) {
        (0..source.phases.len())
            .map(|p| orbit(source, p, &watches))
            .collect()
    } else {
        Vec::new()
    };
    let (guards,has_cubic) = check_guards(source, jumps, &orbits, &watches, d, identity)?;
    let lifetimes = check_lifetimes(source, artifact, trees, d)?;
    Ok(CheckedObservations { orbits, guards, lifetimes, max_redirects, has_cubic })
}

/// The true action is not a departure when it is exactly the same
/// continuation as the identity fall-through at the phase end.
fn departure(p:&Phase,at:usize,cell:&Cell)->Option<usize> {
    match cell {
        Cell::Redirect{target,..} if at+1!=p.cells.len() || p.next!=Some(*target)=>Some(*target),
        _=>None,
    }
}

fn watches(source:&Source)->(Vec<bool>,bool) {
    let mut has_redirects=false;
    let mut guards=Vec::with_capacity(source.phases.len());
    for p in &source.phases {
        let mut watched=false;
        for (at,cell) in p.cells.iter().enumerate() {
            let redirect=departure(p,at,cell).is_some();
            has_redirects|=redirect;
            watched|=redirect || matches!(cell,Cell::Request{..}|Cell::CloseWhen{..});
        }
        guards.push(watched);
    }
    (guards,has_redirects)
}

/// Kosaraju on the owned chart graph, not on dynamic laps. Local
/// fall-through is implicit and only the phase-ending miss edge appears
/// here. Including all effective redirects is conservative irrespective
/// of entry data. In the condensation, a redirect has edge weight 1
/// and a miss edge has weight 0.
fn redirect_bound(source:&Source)->Result<usize,Error> {
    let n=source.phases.len();
    let mut edges=vec![Vec::new();n];
    let mut reverse=vec![Vec::new();n];
    for (phase,p) in source.phases.iter().enumerate() {
        if let Some(next)=p.next {
            edges[phase].push((next,None));
            reverse[next].push(phase);
        }
        for (at,c) in p.cells.iter().enumerate() {
            if let Some(target)=departure(p,at,c) {
                edges[phase].push((target,Some(at)));
                reverse[target].push(phase);
            }
        }
    }
    let mut order=Vec::with_capacity(n);
    let mut visited=vec![false;n];
    let mut dfs=Vec::new();
    for root in 0..n {
        if visited[root] {continue;}
        dfs.push((root,false));
        while let Some((p,finish))=dfs.pop() {
            if finish {order.push(p);continue;}
            if std::mem::replace(&mut visited[p],true) {continue;}
            dfs.push((p,true));
            for &(q,_) in &edges[p] {
                if !visited[q] {dfs.push((q,false));}
            }
        }
    }
    let mut component=vec![usize::MAX;n];
    let mut count=0;
    let mut todo=Vec::new();
    for p in order.into_iter().rev() {
        if component[p]!=usize::MAX {continue;}
        component[p]=count;
        todo.push(p);
        while let Some(q)=todo.pop() {
            for &r in &reverse[q] {
                if component[r]==usize::MAX {
                    component[r]=count;
                    todo.push(r);
                }
            }
        }
        count+=1;
    }
    let mut dag=vec![Vec::new();count];
    for (p,out) in edges.into_iter().enumerate() {
        let from=component[p];
        for (q,redirect) in out {
            let to=component[q];
            if let Some(at)=redirect && from==to {
                return Err(Error::RedirectCycle{phase:p,at,target:q});
            }
            // Independently check the monotone-level law used by Execution.
            if from>to {return Err(Error::Orbit(p));}
            if from!=to {dag[from].push((to,usize::from(redirect.is_some())));}
        }
    }
    let mut height=vec![0;count];
    for p in (0..count).rev() {
        for &(q,weight) in &dag[p] {height[p]=height[p].max(height[q]+weight);}
    }
    // Connect the computed grades to the local arithmetic proof, even
    // if the generation of the longest-path values changes later.
    for (p,out) in dag.iter().enumerate() {
        if out.iter().any(|&(q,w)|height[p]<height[q]+w) {return Err(Error::Orbit(p));}
    }
    Ok(height.into_iter().max().unwrap_or(0))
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
    let (watches,_)=watches(source);
    let cycle=orbit(source,phase,&watches);
    if !cycle.watched.is_empty() {return None;}
    let identity=(0..d*d).map(|i|u64::from(i%d==i/d)).collect();
    cycle_matrix(&cycle,jumps,d,&identity).ok().flatten()
}


// For all homogeneous entry words, the live observation after clearing
// the Newton denominators is 2^shift times an even-tail cubic with an odd
// quadratic coefficient. The u64 rows suffice to check its low residues.
fn cubic_fold_shift(rows:&[Row],phase:usize,at:usize)->Result<u32,Error> {
    debug_assert_eq!(rows.len(),4);
    let len=rows[0].len();
    let [a,b,c,d]=[&rows[0],&rows[1],&rows[2],&rows[3]];
    let p2=|i:usize| c[i].wrapping_sub(d[i]).wrapping_mul(3);
    let witness=|power,lane,mask,value,required| Error::OutsideCubicFold {
        phase,at,power,lane,mask,value,required
    };
    let constant=p2(len-1);
    let shift=constant.trailing_zeros();
    if !(1..64).contains(&shift) {return Err(Error::CubicFoldPrecision {phase,at,constant});}
    let low=u64::MAX>>(64-shift);
    let parity=low|(1u64<<shift);
    for i in 0..len {
        let p0=a[i].wrapping_mul(6);
        let p1=b[i].wrapping_mul(6).wrapping_sub(c[i].wrapping_mul(3))
            .wrapping_add(d[i].wrapping_mul(2));
        let required=if i+1==len {1u64<<shift} else {0};
        for (power,mask,value,expect) in [
            (0,low,p0,0), (1,low,p1,0), (2,parity,p2(i),required), (3,parity,d[i],0)
        ] {
            if value&mask!=expect {return Err(witness(power,i,mask,value&mask,expect));}
        }
    }
    Ok(shift)
}

fn check_guards(
    source: &Source, jumps: &[Vec<Option<Jump>>], orbits: &[Orbit], watches: &[bool],
    d: usize, identity: &Matrix,
) -> Result<(Vec<Vec<RankedGuard>>,bool), Error> {
    let mut has_cubic=false;
    let guards=source.phases.iter().enumerate().map(|(phase,p)| {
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
                Cell::Request { when,.. } | Cell::Redirect{when,..} | Cell::CloseWhen{when} => {
                    let action=match cell {
                        Cell::Request{arg,service,reply,..}=>GuardAction::Request{
                            arg:arg.clone(),service:service.clone(),reply:*reply},
                        Cell::Redirect{..}=>match departure(p,at,cell) {
                            Some(target)=>GuardAction::Redirect{target},
                            None=>continue,
                        },
                        Cell::CloseWhen{..}=>GuardAction::Close,
                        _=>unreachable!("guard cell"),
                    };
                    let anchor = after_row(when, &prefix, d, Algebra::Affine);
                    let observer = if let Some(cycle)=&cycle {
                        // Arity of today's exact first-zero solver; it is
                        // not an x86 meaning or a hypothesized input family.
                        const ROOT_TERMS:usize=4;
                        let next=after_row(&anchor,cycle,d,Algebra::Affine);
                        if let Some(Factorization::Factors {coefficients,constant})=
                            factor_observation(std::slice::from_ref(&anchor),&next)
                        {
                            Observation::Feedback {row:anchor,multiplier:coefficients[0],increment:constant}
                        } else {
                            let classified=classify_newton(cycle,&anchor,ROOT_TERMS)
                                .map_err(|cause|Error::NewtonAnalysis {phase,at,cause})?;
                            match classified {
                                NewtonEvidence::Closed(rows) if rows.len()==ROOT_TERMS=>{
                                    let shift=cubic_fold_shift(&rows,phase,at)?;
                                    has_cubic=true;
                                    Observation::CubicFold {rows,shift}
                                }
                                NewtonEvidence::Closed(rows)=>Observation::Newton(rows),
                                NewtonEvidence::Outside{order,input,difference}=>{
                                    return Err(Error::OutsideNewtonCap {
                                        phase,at,order,input,difference,
                                    });
                                }
                            }
                        }
                    } else {Observation::Once(anchor)};
                    ranked.push(RankedGuard{at,when:when.clone(),observer,action});
                }
            }
        }
        Ok(ranked)
    }).collect::<Result<Vec<_>,Error>>()?;
    Ok((guards,has_cubic))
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

#[cfg(test)]
mod cubic_tests {
    use super::*;

    #[test]
    fn gate_names_the_nonconstant_residue_that_invalidates_the_fold() {
        let mut rows=[vec![1,1],vec![1,0],vec![4,2],vec![0,48]];
        assert_eq!(cubic_fold_shift(&rows,3,7),Ok(1));
        rows[2][0]=2;
        assert_eq!(cubic_fold_shift(&rows,3,7),Err(Error::OutsideCubicFold{
            phase:3,at:7,power:2,lane:0,mask:3,value:2,required:0,
        }));
    }
}
