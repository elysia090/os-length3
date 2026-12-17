use crate::model::{Algebra, Artifact, Cell, Jump, LEVELS, Matrix, Source, Tree, WASM_PAGE};

pub(crate) mod wasm;
pub mod elf;
pub mod x86;

const WORD_BYTES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompileError {
    Workspace,
    MissingPhase,
    EmptyPhase,
    PhaseEdge,
    ColumnCount,
    Destination,
    Request,
    Redirect,
    Homogeneous,
    Relation,
    RelationShape,
    Capacity,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot build a cut candidate: {self:?}")
    }
}
impl std::error::Error for CompileError {}

fn identity(d: usize, algebra: &Algebra) -> Matrix {
    let mut matrix = vec![0; d * d];
    for i in 0..d {
        matrix[i * d + i] = algebra.identity();
    }
    matrix
}

// The rank table stores a transfer in execution order, hence second∘first.
fn compose(first: &Matrix, second: &Matrix, d: usize, algebra: &Algebra) -> Matrix {
    let mut result = vec![0u64; d * d];
    for (out, right) in result.chunks_exact_mut(d).zip(second.chunks_exact(d)) {
        for (left, &k) in first.chunks_exact(d).zip(right) {
            if k == 0 {
                continue;
            }
            match algebra {
                Algebra::Affine => {
                    for (out, &v) in out.iter_mut().zip(left) {
                        *out = out.wrapping_add(k.wrapping_mul(v));
                    }
                }
                Algebra::Or => {
                    for (out, &v) in out.iter_mut().zip(left) { *out |= k & v; }
                }
                Algebra::BitLinear => {
                    for (out,&v) in out.iter_mut().zip(left) { *out ^= k & v; }
                }
            }
        }
    }
    result
}

fn leaf(cell: &Cell, id: &Matrix, d: usize, algebra: &Algebra) -> Result<Matrix, CompileError> {
    let n = d - 1;
    match cell {
        Cell::Transfer { matrix } => {
            if matrix.len() != d * d {
                return Err(CompileError::ColumnCount);
            }
            let one = algebra.identity();
            if matrix[n * d..n * d + n].iter().any(|&v| v != 0) || matrix[d * d - 1] != one {
                return Err(CompileError::Homogeneous);
            }
            if matches!(algebra, Algebra::Or)
                && matrix.chunks_exact(d).take(n).any(|row| {
                    row[n] != 0 || row[..n].iter().any(|&v| v != 0 && v != one)
                })
            {
                return Err(CompileError::Relation);
            }
            Ok(matrix.clone())
        }
        Cell::Write { dst, row } => {
            if *dst >= n {
                return Err(CompileError::Destination);
            }
            if row.len() != d {
                return Err(CompileError::ColumnCount);
            }
            let mut matrix = id.clone();
            matrix[*dst * d..(*dst + 1) * d].copy_from_slice(row);
            Ok(matrix)
        }
        Cell::Request {
            when,
            arg,
            service,
            reply,
        } => {
            if *algebra != Algebra::Affine || *reply >= n || service.is_empty() {
                return Err(CompileError::Request);
            }
            if when.len() != d || arg.len() != d {
                return Err(CompileError::ColumnCount);
            }
            // This is the transfer on the non-request side, not permission
            // to cross an observation. Only the verified clock can grant it.
            Ok(id.clone())
        }
        Cell::Redirect{when,..}|Cell::CloseWhen{when}=>{
            if *algebra!=Algebra::Affine || when.len()!=d {return Err(CompileError::Redirect);}
            Ok(id.clone())
        }
    }
}

fn tree(cells: &[Cell], id: &Matrix, d: usize, algebra: &Algebra) -> Result<Tree, CompileError> {
    if cells.is_empty() {
        return Err(CompileError::EmptyPhase);
    }
    let size = cells
        .len()
        .checked_next_power_of_two()
        .ok_or(CompileError::Capacity)?;
    let count = size.checked_mul(2).ok_or(CompileError::Capacity)?;
    let mut nodes = vec![id.clone(); count];
    for (slot, cell) in nodes[size..].iter_mut().zip(cells) {
        *slot = leaf(cell, id, d, algebra)?;
    }
    for p in (1..size).rev() {
        nodes[p] = compose(&nodes[2 * p], &nodes[2 * p + 1], d, algebra);
    }
    Ok(Tree { size, nodes })
}

// A live source survives k transfers iff it has a directed walk of length k.
// Remove sinks backwards. The vertices left behind can all reach a cycle.
fn relation_lifetimes(matrix: &Matrix, d: usize) -> Vec<Option<usize>> {
    let n = d - 1;
    let mut parents = vec![Vec::new(); n];
    let mut outgoing = vec![0usize; n];
    let mut max_lifetime = vec![1usize; n];
    let mut queue = Vec::with_capacity(n);
    let mut result = vec![None; n];
    for from in 0..n {
        for to in 0..n {
            if matrix[to * d + from] != 0 {
                parents[to].push(from);
                outgoing[from] += 1;
            }
        }
        if outgoing[from] == 0 {
            queue.push(from);
        }
    }
    let mut cursor = 0;
    while cursor < queue.len() {
        let at = queue[cursor];
        cursor += 1;
        let life = max_lifetime[at];
        result[at] = Some(life);
        for &parent in &parents[at] {
            max_lifetime[parent] = max_lifetime[parent].max(life + 1);
            outgoing[parent] -= 1;
            if outgoing[parent] == 0 {
                queue.push(parent);
            }
        }
    }
    result
}

/// Build an untrusted candidate. Execution must never bind it in place of a
/// certificate independently accepted by the Verifieder.
pub fn compile(source: &Source) -> Result<Artifact, CompileError> {
    let d = source.words.checked_add(1).ok_or(CompileError::Workspace)?;
    if d.checked_mul(WORD_BYTES)
        .and_then(|row| row.checked_mul(d.checked_add(2)?))
        .is_none_or(|bytes| bytes > WASM_PAGE)
    {
        return Err(CompileError::Workspace);
    }
    let algebra = &source.algebra;
    let phases = &source.phases;
    if phases.is_empty() {
        return Err(CompileError::MissingPhase);
    }
    if matches!(algebra, Algebra::Or)
        && !(phases.len() == 1
            && phases[0].next == Some(0)
            && matches!(phases[0].cells.as_slice(), [Cell::Transfer { .. }]))
    {
        return Err(CompileError::RelationShape);
    }
    let id = identity(d, algebra);
    let mut trees = Vec::with_capacity(phases.len());
    let mut jumps = Vec::with_capacity(phases.len());
    for phase in phases {
        if phase.next.is_some_and(|p| p >= phases.len())
            || phase.cells.iter().enumerate().any(|(at,c)|match c {
                Cell::Redirect{target,..}=>*target>=phases.len(),
                Cell::CloseWhen{..}=>at+1!=phase.cells.len() || phase.next.is_none(),
                _=>false,
            })
        {
            return Err(CompileError::PhaseEdge);
        }
        let tree = tree(&phase.cells, &id, d, algebra)?;
        let mut row = Vec::with_capacity(LEVELS);
        row.push(Some(Jump {
            to: phase.next,
            cost: phase.cells.len() as u128,
            matrix: tree.nodes[1].clone(),
        }));
        trees.push(tree);
        jumps.push(row);
    }
    for rank in 1..LEVELS {
        for p in 0..phases.len() {
            let first = jumps[p][rank - 1].as_ref();
            let second = first
                .and_then(|a| a.to)
                .and_then(|next| jumps[next][rank - 1].as_ref());
            let joint = match (first, second) {
                (Some(a), Some(b)) => Some(Jump {
                    to: b.to,
                    cost: a.cost.checked_add(b.cost).ok_or(CompileError::Capacity)?,
                    matrix: compose(&a.matrix, &b.matrix, d, algebra),
                }),
                _ => None,
            };
            jumps[p].push(joint);
        }
    }
    let lifetimes = matches!(algebra, Algebra::Or).then(|| relation_lifetimes(&trees[0].nodes[1], d));
    Ok(Artifact {
        trees,
        jumps,
        kernel: wasm::kernel(d, algebra),
        lifetimes,
    })
}
