//! Derive an exact bounded Newton certificate, or a legal input for which no
//! certificate of that order exists. This decides only value closure in this
//! representation. The first-event solver is a separate obligation.
use crate::model::{Algebra, Matrix, Row, WASM_PAGE};

use super::{after_row, compose};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewtonError {
    Shape,
    Homogeneous,
}

impl std::fmt::Display for NewtonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Shape => f.write_str("invalid affine Newton dimensions"),
            Self::Homogeneous => f.write_str("affine lap must preserve the homogeneous word"),
        }
    }
}
impl std::error::Error for NewtonError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewtonEvidence {
    /// The shortest exact sequence h, Δh, ...; omitted terms through cap
    /// are identically zero. Each row includes the trailing affine offset.
    Closed(Vec<Row>),
    /// A legal payload x (constant coordinate still 1) and the actual
    /// nonzero Δ^order h(x). Every such order fails at rank 0..=order.
    Outside {
        order: usize,
        input: Vec<u64>,
        difference: u64,
    },
}

fn witness(row: &[u64], order: usize) -> NewtonEvidence {
    let (&constant, weights) = row.split_last().expect("checked dimension");
    let mut input = vec![0; weights.len()];
    let difference = if constant == 0 {
        let (i, &value) = weights.iter().enumerate()
            .find(|&(_, &v)| v != 0).expect("nonzero residual row");
        input[i] = 1;
        value
    } else {
        constant
    };
    NewtonEvidence::Outside { order, input, difference }
}

/// Given the admitted quiet lap T and the pulled-back observation h,
/// derive its finite differences over the wrapping word ring. An invalid
/// input format is not classified as an outside semantic case.
pub fn classify_newton(
    transfer: &Matrix, observed: &[u64], cap: usize,
) -> Result<NewtonEvidence, NewtonError> {
    let d = observed.len();
    let layout = d.checked_add(2)
        .and_then(|n| n.checked_mul(d))
        .and_then(|n| n.checked_mul(size_of::<u64>()));
    if d == 0 || !matches!(layout, Some(n) if n <= WASM_PAGE) || transfer.len() != d*d {
        return Err(NewtonError::Shape);
    }
    let tail = &transfer[(d-1)*d..];
    if tail[d-1] != 1 || tail[..d-1].iter().any(|&v| v != 0) {
        return Err(NewtonError::Homogeneous);
    }

    // For D=T-I, ker D^r forms an ascending chain in the row module,
    // stable once equal. Each strict increase at least doubles cardinality,
    // so 64*d is an upper bound on the number of nonzero rows in any
    // successful certificate. For larger caps, independently evaluate the
    // exact residual first by binary powers. A negative case needs no list.
    let stabilization = u64::BITS as usize * d;
    if cap > stabilization {
        let residual = power_difference(transfer, observed, d, cap);
        if residual.iter().any(|&x| x != 0) {
            return Ok(witness(&residual, cap));
        }
    }
    let mut row = observed.to_vec();
    let mut prefix = Vec::new();
    for _ in 0..cap {
        if row.iter().all(|&x| x == 0) {
            return Ok(NewtonEvidence::Closed(prefix));
        }
        let mut next = after_row(&row, transfer, d, Algebra::Affine);
        for (out, &previous) in next.iter_mut().zip(&row) {
            *out = out.wrapping_sub(previous);
        }
        if next == row {
            return Ok(witness(&row, cap));
        }
        prefix.push(row);
        row = next;
    }

    if row.iter().all(|&x| x == 0) {
        return Ok(NewtonEvidence::Closed(prefix));
    }
    Ok(witness(&row, cap))
}

fn power_difference(transfer: &Matrix, observed: &[u64], d: usize, mut k: usize) -> Row {
    let mut power = transfer.clone();
    for i in 0..d {
        let index = i*d+i;
        power[index] = power[index].wrapping_sub(1);
    }
    let mut row = observed.to_vec();
    while k != 0 {
        if k & 1 != 0 {
            row = after_row(&row, &power, d, Algebra::Affine);
        }
        k >>= 1;
        if k != 0 {
            power = compose(&power, &power, d, Algebra::Affine);
        }
    }
    row
}
