//! The only constructor for a checked execution plan.
//!
//! Source syntax, tables, and actual Wasm bytes are checked independently
//! of the compiler. A borrowed candidate never supplies runtime authority.
use std::sync::Arc;

use crate::model::{
    Algebra, Artifact, Bound, Cell, Jump, Matrix, Row, Source, Tree,
};

mod closure;
mod observations;
mod newton;
pub mod boot;
pub mod elf;
pub mod frontier;
pub mod read_series;
pub mod counted_read;
pub mod ordered_records;
pub mod repeated;
pub(crate) mod ranked;
pub mod read_window;
pub mod scatter;
pub mod write_series;
pub mod word_cut;
mod wasm;
pub mod x86;

pub use closure::{Factorization, Recurrence, factor_observation};
pub use newton::{NewtonEvidence, NewtonError, classify_newton};
pub(crate) use observations::{GuardAction, Observation, Orbit, RankedGuard};

const LEVELS: usize = u64::BITS as usize;
const WORD_BYTES: usize = 8;
const PAGE: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationError {
    Workspace,
    Source,
    Phase(usize),
    Operand { phase: usize, at: usize },
    Homogeneous { phase: usize, at: usize },
    OrShape,
    OrCoefficient { phase: usize, at: usize },
    OrConstant { phase: usize, at: usize },
    TreeShape(usize),
    TreeTransfer { phase: usize, node: usize },
    JumpShape(usize),
    JumpTransfer { phase: usize, level: usize },
    Orbit(usize),
    RedirectCycle {phase:usize,at:usize,target:usize},
    NewtonAnalysis { phase:usize,at:usize,cause:NewtonError },
    CubicFoldPrecision { phase:usize, at:usize, constant:u64 },
    OutsideCubicFold {
        phase: usize, at: usize, power: usize, lane: usize,
        mask: u64, value: u64, required: u64,
    },
    OutsideNewtonCap {
        phase: usize,
        at: usize,
        order: usize,
        input: Vec<u64>,
        difference: u64,
    },
    LifetimeShape,
    LifetimeNumber(usize),
    LifetimeEdge(usize),
    KernelShape,
    KernelByte(usize),
}

impl std::fmt::Display for VerificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "candidate rejected: {self:?}")
    }
}

impl std::error::Error for VerificationError {}

type Error = VerificationError;

#[derive(Debug)]
pub(crate) struct Checked {
    pub source: Source,
    pub trees: Vec<Tree>,
    pub jumps: Vec<Vec<Option<Jump>>>,
    pub kernel: Vec<u8>,
    pub lowered: crate::execution::wasm::Kernel,
    pub lifetimes: Option<Vec<Option<usize>>>,
    pub orbits: Vec<Orbit>,
    pub guards: Vec<Vec<RankedGuard>>,
    pub has_cubic: bool,
    pub bound: Bound,
}

#[derive(Clone, Debug)]
pub struct CheckedPlan(Arc<Checked>);

impl CheckedPlan {
    pub(crate) fn inspect(&self) -> &Checked {
        &self.0
    }

    /// The same immutable binary compared in verify, never the input buffer.
    pub fn wasm_bytes(&self) -> &[u8] {
        &self.0.kernel
    }

    /// Derive an exact least monic representation of this demanded row on a
    /// closed, request-free affine phase cycle. No new executable authority.
    pub fn derive_observation(&self, phase: usize, row: &[u64]) -> Option<Recurrence> {
        let c=self.inspect();
        let d=c.bound.dimensions;
        if c.source.algebra!=Algebra::Affine || row.len()!=d {return None;}
        let transfer=observations::quiet_cycle(&c.source,&c.jumps,phase,d)?;
        closure::derive(&transfer,d,&row.to_vec())
    }

    pub fn bound(&self) -> &Bound {
        &self.0.bound
    }
}

/// No state-dependent search, no soundness claim from an engine validating
/// an arbitrary Wasm, and no fallback on rejection.
pub fn verify(source: &Source, artifact: &Artifact) -> Result<CheckedPlan, VerificationError> {
    let d = dimension(source)?;
    check_source(source, d)?;
    let identity: Matrix = (0..d*d).map(|i| if i%d == i/d { unit(source.algebra) } else { 0 }).collect();
    let trees = check_trees(source, artifact, d, &identity)?;
    let jumps = check_jumps(source, artifact, &trees, d)?;
    let observations::CheckedObservations { orbits, guards, lifetimes, max_redirects, has_cubic } =
        observations::check(source, artifact, &trees, &jumps, d, &identity)?;
    let (kernel, lowered) = wasm::check(&artifact.kernel, d, source.algebra)?;
    let bound = Bound {
        dimensions: d,
        phases: source.phases.len(),
        cells: source.phases.iter().map(|p| p.cells.len()).sum(),
        guards: guards.iter().map(Vec::len).sum(),
        max_service_bytes: guards.iter().flatten().filter_map(|g|match &g.action {
            GuardAction::Request{service,..}=>Some(service.len()),
            GuardAction::Redirect{..}|GuardAction::Close=>None,
        }).max().unwrap_or(0),
        max_redirects,
        max_depth: trees.iter().map(|t| t.size.trailing_zeros() as usize).max().unwrap_or(0),
        levels: LEVELS,
    };
    Ok(CheckedPlan(Arc::new(Checked {
        source: source.clone(), trees, jumps, lifetimes, kernel, lowered, orbits, guards, has_cubic, bound,
    })))
}

fn dimension(source: &Source) -> Result<usize, Error> {
    let d = source.words.checked_add(1).ok_or(Error::Workspace)?;
    let size = d.checked_add(2)
        .and_then(|n| n.checked_mul(d))
        .and_then(|n| n.checked_mul(WORD_BYTES));
    if !matches!(size, Some(n) if n <= PAGE) {
        return Err(Error::Workspace);
    }
    Ok(d)
}

fn unit(algebra: Algebra) -> u64 {
    match algebra {
        Algebra::Affine => 1,
        Algebra::Or | Algebra::BitLinear => u64::MAX,
    }
}

fn check_source(source: &Source, d: usize) -> Result<(), Error> {
    let phases = &source.phases;
    if phases.is_empty() {
        return Err(Error::Source);
    }
    if source.algebra == Algebra::Or
        && (source.words == 0
            || phases.len() != 1
            || phases[0].next != Some(0)
            || !matches!(phases[0].cells.as_slice(), [Cell::Transfer { .. }]))
    {
        return Err(Error::OrShape);
    }
    for (phase, p) in phases.iter().enumerate() {
        if p.cells.is_empty() || p.next.is_some_and(|i| i >= phases.len()) {
            return Err(Error::Phase(phase));
        }
        for (at, cell) in p.cells.iter().enumerate() {
            match cell {
                Cell::Write { dst, row } if *dst < source.words && row.len() == d => {}
                Cell::Request { when, arg, service, reply }
                    if source.algebra==Algebra::Affine && when.len() == d && arg.len() == d && !service.is_empty() && *reply < source.words => {}
                Cell::Redirect {when,target}
                    if source.algebra==Algebra::Affine && when.len()==d && *target<phases.len()=>{}
                Cell::CloseWhen {when}
                    if source.algebra==Algebra::Affine && when.len()==d && at+1==p.cells.len() && p.next.is_some()=>{}
                Cell::Transfer { matrix } if matrix.len() == d*d => {
                    let (payload, last) = matrix.split_at(d*(d-1));
                    if last[d-1] != unit(source.algebra) || last[..d-1].iter().any(|&c| c != 0) {
                        return Err(Error::Homogeneous { phase, at });
                    }
                    if source.algebra == Algebra::Or {
                        if payload.iter().any(|&c| c != 0 && c != u64::MAX) {
                            return Err(Error::OrCoefficient { phase, at });
                        }
                        if payload.chunks_exact(d).any(|row| row[d-1] != 0) {
                            return Err(Error::OrConstant { phase, at });
                        }
                    }
                }
                _ => return Err(Error::Operand { phase, at }),
            }
        }
    }
    Ok(())
}

fn after_row(row: &[u64], earlier: &Matrix, d: usize, algebra: Algebra) -> Row {
    let mut out: Row = vec![0; d];
    accumulate_after(&mut out, row, earlier, d, algebra);
    out
}

fn accumulate_after(out: &mut [u64], row: &[u64], earlier: &Matrix, d: usize, algebra: Algebra) {
    for (&a, input) in row.iter().zip(earlier.chunks_exact(d)) {
        if a == 0 {
            continue;
        }
        match algebra {
            Algebra::Affine => {
                for (v, &b) in out.iter_mut().zip(input) {
                    *v = v.wrapping_add(a.wrapping_mul(b));
                }
            }
            Algebra::Or => {
                for (v, &b) in out.iter_mut().zip(input) { *v |= a & b; }
            }
            Algebra::BitLinear => {
                for (v,&b) in out.iter_mut().zip(input) { *v ^= a & b; }
            }
        }
    }
}

fn compose(later: &Matrix, earlier: &Matrix, d: usize, algebra: Algebra) -> Matrix {
    // Both matrices have the checked dimensions. Each destination row is
    // already zero; no intermediate row is allocated then copied out.
    debug_assert_eq!(later.len(), d*d);
    debug_assert_eq!(earlier.len(), d*d);
    let mut out = vec![0; d*d];
    for (row, result) in later.chunks_exact(d).zip(out.chunks_exact_mut(d)) {
        accumulate_after(result, row, earlier, d, algebra);
    }
    out
}

fn check_trees(source: &Source, claim: &Artifact, d: usize, identity: &Matrix) -> Result<Vec<Tree>, Error> {
    if claim.trees.len() != source.phases.len() {
        return Err(Error::TreeShape(claim.trees.len()));
    }
    source.phases.iter().zip(&claim.trees).enumerate().map(|(phase, (p, proposed))| {
        let size = p.cells.len().checked_next_power_of_two().ok_or(Error::TreeShape(phase))?;
        let count = size.checked_mul(2).ok_or(Error::TreeShape(phase))?;
        if proposed.size != size || proposed.nodes.len() != count {
            return Err(Error::TreeShape(phase));
        }
        let mut nodes = vec![identity.clone(); count];
        for (i, cell) in p.cells.iter().enumerate() {
            match cell {
                Cell::Write { dst, row } => nodes[size+i][dst*d..(dst+1)*d].copy_from_slice(row),
                Cell::Transfer { matrix } => nodes[size+i].clone_from(matrix),
                // Guard leaves describe only the transfer on a miss.
                Cell::Request { .. } | Cell::Redirect { .. } | Cell::CloseWhen { .. } => {}
            }
        }
        for node in (1..size).rev() {
            nodes[node] = compose(&nodes[node*2+1], &nodes[node*2], d, source.algebra);
        }
        if let Some(node) = nodes.iter().zip(&proposed.nodes).position(|(a,b)| a != b) {
            return Err(Error::TreeTransfer { phase, node });
        }
        Ok(Tree { size, nodes })
    }).collect()
}

fn check_jumps(source: &Source, claim: &Artifact, trees: &[Tree], d: usize) -> Result<Vec<Vec<Option<Jump>>>, Error> {
    let count = source.phases.len();
    if claim.jumps.len() != count {
        return Err(Error::JumpShape(claim.jumps.len()));
    }
    let mut jumps: Vec<Vec<Option<Jump>>> = Vec::with_capacity(count);
    for (phase, proposed) in claim.jumps.iter().enumerate() {
        if proposed.len() != LEVELS {
            return Err(Error::JumpShape(phase));
        }
        jumps.push(Vec::with_capacity(LEVELS));
    }
    for level in 0..LEVELS {
        for phase in 0..count {
            let actual = if level == 0 {
                Some(Jump {
                    to: source.phases[phase].next,
                    cost: source.phases[phase].cells.len() as u128,
                    matrix: trees[phase].nodes[1].clone(),
                })
            } else {
                jumps[phase][level-1].as_ref().and_then(|a| {
                    let b = jumps[a.to?][level-1].as_ref()?;
                    Some(Jump {
                        to: b.to,
                        // A usize cell count times at most 2^63 fits u128.
                        cost: a.cost + b.cost,
                        matrix: compose(&b.matrix, &a.matrix, d, source.algebra),
                    })
                })
            };
            let same = match (&actual, &claim.jumps[phase][level]) {
                (None, None) => true,
                (Some(a), Some(b)) => a.to == b.to && a.cost == b.cost && a.matrix == b.matrix,
                _ => false,
            };
            if !same {
                return Err(Error::JumpTransfer { phase, level });
            }
            jumps[phase].push(actual);
        }
    }
    Ok(jumps)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::compiler::compile;
    use crate::model::Phase;

    #[test]
    fn composed_rows_are_independent_exact_products_in_each_algebra() {
        let mut seed=0x9e37_79b9_7f4a_7c15u64;
        let mut term=|| {
            seed^=seed<<13; seed^=seed>>7; seed^=seed<<17;
            match seed%5 {0|1=>0,2=>u64::MAX,_=>seed}
        };
        for algebra in [Algebra::Affine,Algebra::Or,Algebra::BitLinear] {
            for d in [1,2,3,4,12,24,89] {
                for _ in 0..8 {
                    let a=(0..d*d).map(|_|term()).collect::<Matrix>();
                    let b=(0..d*d).map(|_|term()).collect::<Matrix>();
                    let out=compose(&a,&b,d,algebra);
                    assert_eq!(out.len(),d*d);
                    for r in 0..d {
                        for col in 0..d {
                            let expected=(0..d).fold(0u64,|current,i|{
                                let lhs=a[r*d+i];
                                let rhs=b[i*d+col];
                                match algebra {
                                    Algebra::Affine=>current.wrapping_add(lhs.wrapping_mul(rhs)),
                                    Algebra::Or=>current|(lhs&rhs),
                                    Algebra::BitLinear=>current^(lhs&rhs),
                                }
                            });
                            assert_eq!(out[r*d+col],expected);
                        }
                    }
                }
            }
        }
    }


    fn write(dst: usize, row: &[u64]) -> Cell {
        Cell::Write { dst, row: row.to_vec() }
    }

    fn request(when: &[u64], arg: &[u64]) -> Cell {
        Cell::Request { when: when.to_vec(), arg: arg.to_vec(), service: "read".into(), reply: 0 }
    }

    fn repeated() -> Source {
        Source { words: 1, algebra: Algebra::Affine, phases: vec![Phase {
            next: Some(0), cells: vec![write(0, &[1,1]), request(&[1,0], &[1,0])],
        }] }
    }

    #[test]
    fn source_order_phase_costs_and_owned_kernel() {
        let mut source = Source { words: 2, algebra: Algebra::Affine, phases: vec![Phase {
            next: None, cells: vec![write(0, &[1,2,3]), write(1, &[5,1,7])],
        }] };
        let mut candidate = compile(&source).unwrap();
        let checked = verify(&source, &candidate).unwrap();
        assert_eq!(checked.inspect().trees[0].nodes[1], [1,2,3,5,11,22,0,0,1]);
        assert_eq!(checked.inspect().jumps[0][0].as_ref().unwrap().cost, 2);
        assert!(checked.inspect().jumps[0][1].is_none());
        assert!(checked.inspect().orbits.is_empty());
        assert_eq!(checked.bound().max_depth, 1);
        let old_bytes = checked.wasm_bytes().to_vec();
        source.phases[0].cells.swap(0,1);
        assert!(matches!(verify(&source, &candidate), Err(Error::TreeTransfer { phase: 0, .. })));
        candidate.kernel.fill(0);
        assert_eq!(checked.wasm_bytes(), &old_bytes);
        assert_eq!(checked.inspect().source.phases[0].cells[0], write(0, &[1,2,3]));
    }

    #[test]
    fn false_claims_do_not_acquire_authority() {
        let source = repeated();
        let artifact = compile(&source).unwrap();
        let checked = verify(&source, &artifact).unwrap();
        assert_eq!(checked.inspect().jumps[0][63].as_ref().unwrap().cost, 1u128 << 64);
        assert_eq!(checked.bound().levels, 64);
        assert_eq!(checked.bound().max_service_bytes, 4);
        let mut wrong_jump = artifact.clone();
        wrong_jump.jumps[0][63].as_mut().unwrap().cost -= 1;
        assert_eq!(verify(&source, &wrong_jump).unwrap_err(), Error::JumpTransfer { phase: 0, level: 63 });

        let mut wrong_leaf = artifact.clone();
        wrong_leaf.trees[0].nodes[2][0] ^= 1;
        assert_eq!(verify(&source, &wrong_leaf).unwrap_err(), Error::TreeTransfer { phase: 0, node: 2 });

        let mut same_wasm_type = artifact.clone();
        let mul = same_wasm_type.kernel.iter().position(|&b| b == 0x7e).unwrap();
        same_wasm_type.kernel[mul] = 0x7c; // i64.add has the same Wasm signature
        assert_eq!(verify(&source, &same_wasm_type).unwrap_err(), Error::KernelByte(mul));
        let mut another_format = artifact;
        another_format.kernel.extend([0,2,1,b'x']);
        assert_eq!(verify(&source, &another_format).unwrap_err(), Error::KernelShape);
    }

    #[test]
    fn validates_nonaffine_rank_quadratic_observer_without_changing_route() {
        let source = Source { words: 2, algebra: Algebra::Affine, phases: vec![Phase {
            next: Some(0), cells: vec![
                request(&[1,0,0], &[0,1,0]),
                Cell::Transfer { matrix: vec![1,1,0,0,1,1,0,0,1] },
            ],
        }] };
        let checked = verify(&source, &compile(&source).unwrap()).unwrap();
        let g = &checked.inspect().guards[0][0];
        let Observation::Newton(rows)=&g.observer else {panic!("expected a derived cycle");};
        assert_eq!(rows,&[vec![1,0,0],vec![0,1,0],vec![0,0,1]]);
        assert_eq!(checked.inspect().orbits[0].cycle_cost, 2);
        let (mut x, mut u) = (u64::MAX, 7u64);
        for laps in 0u64..257 {
            assert_eq!(x, u64::MAX.wrapping_add(7*laps).wrapping_add(laps*laps.saturating_sub(1)/2));
            (x,u) = (x.wrapping_add(u), u.wrapping_add(1));
        }
    }

    #[test]
    fn fourth_difference_witness_is_exact_for_bad_shape() {
        for c in [0,1u64] {
            let source = Source { words: 2, algebra: Algebra::Affine, phases: vec![Phase {
                next: Some(0), cells: vec![request(&[1,0,0], &[1,0,0]), write(0, &[2,1,c])],
            }] };
            let fail = verify(&source, &compile(&source).unwrap()).unwrap_err();
            let Error::OutsideNewtonCap { phase: 0, at: 0, order:4, input, difference } = fail else {
                panic!("unexpected rejection: {fail:?}");
            };
            let f = |x: u64| x.wrapping_mul(2).wrapping_add(input[1]).wrapping_add(c);
            let x = input[0];
            let a=f(x);let b=f(a);let z=f(b);let u=f(z);
            assert_eq!(u.wrapping_sub(z.wrapping_mul(4)).wrapping_add(b.wrapping_mul(6))
                .wrapping_sub(a.wrapping_mul(4)).wrapping_add(x),difference);
            assert_ne!(difference, 0);
        }
    }

    #[test]
    fn or_lifetime_witness_must_match_each_actual_directed_edge() {
        let m = u64::MAX;
        let source = Source { words: 3, algebra: Algebra::Or, phases: vec![Phase {
            next: Some(0), cells: vec![Cell::Transfer { matrix: vec![0,0,0,0,m,0,0,0,m,m,0,0,0,0,0,m] }],
        }] };
        let candidate = compile(&source).unwrap();
        let checked = verify(&source, &candidate).unwrap();
        assert_eq!(checked.inspect().lifetimes.as_deref(), Some(&[Some(3),Some(2),Some(1)][..]));
        assert_eq!(checked.inspect().jumps[0][1].as_ref().unwrap().matrix,
            [0,0,0,0,0,0,0,0,m,0,0,0,0,0,0,m]);
        let mut wrong = candidate.clone();
        wrong.lifetimes = Some(vec![Some(3),Some(2),None]);
        assert!(matches!(verify(&source, &wrong), Err(Error::LifetimeEdge(_))));

        let mut cyclic = source.clone();
        let Cell::Transfer { matrix } = &mut cyclic.phases[0].cells[0] else { unreachable!() };
        matrix[10] = m;
        let cycle = compile(&cyclic).unwrap();
        assert_eq!(verify(&cyclic, &cycle).unwrap().inspect().lifetimes.as_deref(), Some(&[None,None,None][..]));
        wrong.lifetimes = candidate.lifetimes;
        wrong.kernel = cycle.kernel.clone();
        wrong.trees = cycle.trees;
        wrong.jumps = cycle.jumps;
        assert!(matches!(verify(&cyclic, &wrong), Err(Error::LifetimeEdge(_))));
    }
}
