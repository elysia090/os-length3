//! Exact finite differences on the homogeneous register state, modulo 2^64.
//! For T = I + D, stop only when the next difference vanishes on every
//! basis column. The proof depends on ordered operations, never live values.
use super::*;
use crate::support::inline_storage::InlineBuf;

const GPRS: usize = 16;
const ONE: usize = GPRS;
// Keep the common three weights in existing locals. A higher weight can
// be streamed through CARRY: this prefix has no flag consumer.
const COMMON_WEIGHTS: [u32; 3] = [A, B, RESULT];
const INLINE_TERMS: usize = GPRS * (COMMON_WEIGHTS.len() + 1);
// One-based chains, zero = empty. Inline storage is not an admission cap.
#[derive(Clone, Copy)]
struct Term {
    coefficient: u64,
    col: u8,
    next: u16,
}

struct Polynomial {
    heads: InlineBuf<[u16; GPRS], { COMMON_WEIGHTS.len() }>,
    data: InlineBuf<Term, INLINE_TERMS>,
    written: u16,
    byte_budget: Option<usize>,
}

// Allow at most one encoded literal lap per useful grant bit as additional
// code. This scales with the same body and grant bound as binary powers, not
// with a fixed number of coefficients or a recognized guest program.
fn prefix_budget(latch: &DecLatch<'_>) -> usize {
    let mut lap = Bytes::default();
    latch.payload(&mut lap, false);
    if !latch.independent {
        latch.decrement(&mut lap);
    }
    let bits = u32::BITS - (u32::MAX / latch.cost() as u32).leading_zeros();
    lap.0.len() * bits as usize
}

impl Polynomial {
    #[inline(never)]
    fn build(latch: &DecLatch<'_>) -> Option<Self> {
        let ops = || latch.arithmetic().chain([latch.producer]);
        let mut inputs = 0u32;
        let mut written = 0u16;
        for op in ops() {
            let dst = gpr(op.dst)?;
            if dst == latch.counter || !matches!(op.op, Alu::Add | Alu::Sub) {
                return None;
            }
            written |= 1 << (dst - REGS);
            if !matches!(op.src, Operand::Immediate(_)) {
                inputs |= 1 << (gpr(op.src)? - REGS);
            }
        }
        // Include every read or written GPR and the homogeneous unit. The
        // remaining columns of D are zero because no instruction reads them.
        inputs |= u32::from(written) | (1 << ONE);
        // After the first difference only writable registers can change. On
        // that subspace every strictly triangular D dies within its dimension;
        // the first difference accounts for the invariant and literal inputs.
        // This is a search bound, not a nilpotency theorem over Z/(2^64).
        let search = (written.count_ones() as usize + usize::from(!latch.independent))
            .max(COMMON_WEIGHTS.len());
        let mut p = Self {
            heads: InlineBuf::default(),
            data: InlineBuf::default(),
            written: 0,
            byte_budget: None,
        };
        let counter = (latch.counter - REGS) as usize;
        while inputs != 0 {
            let col = inputs.trailing_zeros() as usize;
            inputs &= inputs - 1;
            let mut x = [0u64; GPRS + 1];
            x[col] = 1;
            for level in 0..=search {
                // Compute (T-I)x by replaying the ordered row updates.
                // The homogeneous coordinate vanishes after one difference.
                let mut y = x;
                for op in ops() {
                    let dst = (gpr(op.dst)? - REGS) as usize;
                    let rhs = match op.src {
                        Operand::Immediate(v) => v.wrapping_mul(y[ONE]),
                        r => y[(gpr(r)? - REGS) as usize],
                    };
                    y[dst] = if op.op == Alu::Sub {
                        y[dst].wrapping_sub(rhs)
                    } else {
                        y[dst].wrapping_add(rhs)
                    };
                }
                if !latch.independent {
                    y[counter] = y[counter].wrapping_sub(y[ONE]);
                }
                let mut nonzero = false;
                for i in 0..GPRS {
                    x[i] = y[i].wrapping_sub(x[i]);
                    if x[i] == 0 {
                        continue;
                    }
                    if level == search {
                        return None;
                    }
                    nonzero = true;
                    // The counter's row is needed for later differences;
                    // it is materialized separately with a single subtraction.
                    if i != counter {
                        let count = p.data.len() + 1;
                        if level >= COMMON_WEIGHTS.len() || count > INLINE_TERMS {
                            let limit = *p.byte_budget.get_or_insert_with(|| prefix_budget(latch));
                            // Every nonzero term encodes at least a local.get
                            // or an i64.const, each at least two bytes.
                            if 2 * count > limit {
                                return None;
                            }
                        }
                        while p.heads.len() <= level {
                            p.heads.push([0; GPRS]);
                        }
                        p.data.push(Term {
                            coefficient: x[i],
                            col: col as u8,
                            next: p.heads[level][i],
                        });
                        p.heads[level][i] = u16::try_from(count).ok()?;
                        p.written |= 1 << i;
                    }
                }
                x[ONE] = 0;
                if !nonzero {
                    break;
                }
            }
        }
        Some(p)
    }

    fn bounded_prefix(&self, latch: &DecLatch<'_>, limit: usize) -> Option<Bytes> {
        let mut prefix = Bytes::default();
        self.fast_prefix(latch, &mut prefix);
        (prefix.0.len() <= limit).then_some(prefix)
    }

    // The first DEC32 may clear high bits or wrap from zero. Materialize it
    // before using Qword arithmetic for the remainder of this bounded grant.
    fn fast_prefix(&self, latch: &DecLatch<'_>, b: &mut Bytes) {
        let peel = !latch.independent && latch.width == Width::Dword;
        if peel {
            latch.payload(b, false);
            latch.decrement(b);
        }
        // A = k complete laps before the final flag-producing lap.
        b.local(LOADED); // countdown_trips
        b.i64(if peel { 2 } else { 1 });
        b.op(0x7d);
        b.set(A);
        if self.heads.len() >= 2 {
            // k fits in u32, so k*(k-1) fits without truncation.
            choose_two(b, 0);
            b.set(B);
        }
        if self.heads.len() >= 3 {
            // C(k,3) = C(k,2)*(k-2)/3. Only the odd divisor is inverted.
            b.local(B);
            b.local(A);
            b.i64(2);
            b.op(0x7d);
            b.op(0x7e);
            b.i64(0xaaaa_aaaa_aaaa_aaab);
            b.op(0x7e);
            b.set(RESULT);
        }
        // Stage on the Wasm operand stack so all rows see the same input,
        // even with >4 destinations. Never store through a guest address.
        let mut last_weight = 0;
        for i in 0..GPRS {
            if self.written & (1 << i) == 0 {
                continue;
            }
            b.local(REGS + i as u32);
            for (level, rows) in self.heads.iter().enumerate() {
                let mut head = rows[i];
                if head == 0 {
                    continue;
                }
                let first = head;
                while head != 0 {
                    let t = self.data[usize::from(head - 1)];
                    if usize::from(t.col) == ONE {
                        b.i64(t.coefficient);
                    } else {
                        b.local(REGS + u32::from(t.col));
                        if t.coefficient != 1 {
                            b.i64(t.coefficient);
                            b.op(0x7e);
                        }
                    }
                    if head != first {
                        b.op(0x7c);
                    }
                    head = t.next;
                }
                let weight = if let Some(&weight) = COMMON_WEIGHTS.get(level) {
                    weight
                } else {
                    let degree = level + 1;
                    if degree != last_weight {
                        emit_weight(b, degree);
                        b.set(CARRY);
                        last_weight = degree;
                    }
                    CARRY
                };
                b.local(weight);
                b.op(0x7e);
                b.op(0x7c);
            }
        }
        for i in (0..GPRS).rev() {
            if self.written & (1 << i) != 0 {
                b.set(REGS + i as u32);
            }
        }
        if !latch.independent {
            b.local(latch.counter);
            b.local(A);
            b.op(0x7d);
            b.set(latch.counter);
        }
    }
}

fn shifted_count(b: &mut Bytes, shift: u32) {
    b.local(A);
    if shift != 0 {
        b.i64(u64::from(shift));
        b.op(0x88); // i64.shr_u
    }
}

fn choose_two(b: &mut Bytes, shift: u32) {
    shifted_count(b, shift);
    shifted_count(b, shift);
    b.i64(1);
    b.op(0x7d);
    b.op(0x7e);
    b.i64(1);
    b.op(0x88); // The two factors fit in u64 before halving.
}

// Given n = k >> shift, each pair (n-2i, n-2i-1) has one even factor.
// The halved evens descend from floor(n/2); the odds descend by two from
// (n-1)|1. Recursing removes exactly v2(degree!) before any wrapping
// multiply. A zero factor stays zero when k < degree.
fn falling_without_twos(b: &mut Bytes, degree: usize, shift: u32) {
    if degree == 2 {
        choose_two(b, shift);
        return;
    }
    let pairs = degree / 2;
    if pairs != 0 {
        falling_without_twos(b, pairs, shift + 1);
        shifted_count(b, shift);
        b.i64(1);
        b.op(0x7d);
        b.i64(1);
        b.op(0x84); // First odd factor.
        b.set(CARRY);
        for i in 0..pairs {
            b.local(CARRY);
            if i != 0 {
                b.i64((2 * i) as u64);
                b.op(0x7d);
            }
            b.op(0x7e);
        }
    }
    if degree % 2 == 1 {
        shifted_count(b, shift);
        if pairs != 0 {
            b.i64((2 * pairs) as u64);
            b.op(0x7d);
            b.op(0x7e);
        }
    }
}

fn odd_factorial_inverse(degree: usize) -> u64 {
    let odd = (1..=degree as u64).fold(1u64, |value, n| {
        value.wrapping_mul(n >> n.trailing_zeros())
    });
    let mut inv = 1u64;
    // An odd number has inverse 1 modulo two. Each lift doubles precision.
    for _ in 0..u64::BITS.ilog2() {
        inv = inv.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inv)));
    }
    inv
}

fn emit_weight(b: &mut Bytes, degree: usize) {
    falling_without_twos(b, degree, 0);
    b.i64(odd_factorial_inverse(degree));
    b.op(0x7e);
}

#[inline(never)]
pub(super) fn emit(latch: &DecLatch<'_>, b: &mut Bytes) -> Option<u32> {
    let p = Polynomial::build(latch)?;
    // A refusal must leave the shared emitter entirely untouched.
    let prefix = match p.byte_budget {
        Some(limit) => Some(p.bounded_prefix(latch, limit)?),
        None => None,
    };
    let trips = countdown_trips(b, latch.counter, latch.width, latch.cost());
    // Keep small shapes byte-identical. For an extension, use the emitted
    // byte length as an upper bound on the number of prefix Wasm operations.
    // This is a short-grant heuristic, never a correctness precondition.
    let work = prefix.as_ref().map_or_else(
        || 12 + 8 * p.heads.len() + 6 * p.data.len() + 2 * p.written.count_ones() as usize,
        |encoded| encoded.0.len(),
    );
    let floor = work.div_ceil(latch.arithmetic().count() + 1).max(2);
    b.local(trips);
    b.i64(floor as u64);
    b.op(0x56); // i64.gt_u
    b.op(0x04);
    b.byte(0x40);
    if let Some(prefix) = prefix {
        b.1.read |= prefix.1.read;
        b.1.written |= prefix.1.written;
        b.0.extend(prefix.0);
    } else {
        p.fast_prefix(latch, b);
    }
    b.op(0x05);
    b.local(trips);
    b.op(0xa7);
    b.i32(1);
    b.op(0x6b);
    latch.repeat(b, 1);
    b.op(0x0b);
    Some(trips)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn handoff_floor(latch: &DecLatch<'_>) -> Option<u32> {
    let p = Polynomial::build(latch)?;
    if let Some(limit) = p.byte_budget {
        p.bounded_prefix(latch, limit)?;
    }
    Some(crate::execution::loop_observation::COLD_WORK.div_ceil(latch.cost() as u64) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::instruction_rules::Rule;

    fn reg(index: u8) -> Operand {
        Operand::Register(Register { index, high: false })
    }

    fn plan(ops: &[(Alu, u8, Operand)]) -> Option<Polynomial> {
        let body: Vec<_> = ops.iter().map(|&(kind, dst, src)| Operation {
            pc: 0,
            rule: Rule::new(Instruction::Alu(kind, Width::Qword, reg(dst), src), 3),
            taken: Target::Inside(0),
            fallthrough: Target::Inside(0),
        }).collect();
        let (last, earlier) = body.split_last()?;
        Polynomial::build(&DecLatch {
            body: earlier,
            producer: RegisterArithmetic::from(last),
            width: Width::Qword,
            counter: REGS + 1,
            independent: !ops.iter().any(|&(_, d, s)| d == 1 || gpr(s) == Some(REGS + 1)),
            lap_cost: ops.len() as i32 + 2,
        })
    }

    #[test]
    fn sparse_third_difference_preserves_the_counter_column() {
        let p = plan(&[(Alu::Add, 0, reg(3)), (Alu::Sub, 3, reg(1))]).unwrap();
        assert_eq!(p.heads.len(), 3);
        let row = |level: usize, i: usize| {
            let mut out = [0u64; GPRS + 1];
            let mut id = p.heads[level][i];
            while id != 0 {
                let t = p.data[usize::from(id - 1)];
                out[usize::from(t.col)] = t.coefficient;
                id = t.next;
            }
            out
        };
        // a += b, b -= c, c-- gives a(k) = a + k b - C(k,2)c + C(k,3).
        assert_eq!(row(0, 0)[3], 1);
        assert_eq!(row(1, 0)[1], u64::MAX);
        assert_eq!(row(2, 0)[ONE], 1);
        assert_eq!(row(1, 3)[ONE], 1);
    }

    #[test]
    fn permits_wide_sparse_laps_but_rejects_writes_and_unproven_shapes() {
        let ops: Vec<_> = (2u8..16).map(|i| (Alu::Add, i, reg(0))).collect();
        let p = plan(&ops).unwrap();
        assert_eq!((p.data.len(), p.heads.len()), (14, 1));
        assert!(plan(&[(Alu::Sub, 1, Operand::Immediate(1))]).is_none());
        assert!(plan(&[(Alu::Add, 0, reg(0))]).is_none());
        assert!(plan(&[
            (Alu::Add, 0, reg(3)), (Alu::Add, 3, reg(2)),
            (Alu::Add, 2, reg(8)), (Alu::Add, 8, reg(0)),
        ]).is_none());
    }

    #[test]
    fn sparse_high_differences_use_the_writable_state_dimension() {
        let quartic = plan(&[
            (Alu::Add, 0, reg(3)), (Alu::Add, 3, reg(2)),
            (Alu::Add, 2, reg(8)), (Alu::Add, 8, Operand::Immediate(1)),
        ]).unwrap();
        assert_eq!((quartic.heads.len(), quartic.data.len()), (4, 10));
        let term = quartic.data[usize::from(quartic.heads[3][0] - 1)];
        assert_eq!((term.col as usize, term.coefficient, term.next), (ONE, 1, 0));
        assert!(quartic.byte_budget.is_some());

        let writes: Vec<_> = (0u8..16).filter(|&r| r != 1).collect();
        let mut ops: Vec<_> = writes.windows(2)
            .map(|r| (Alu::Add, r[0], reg(r[1]))).collect();
        ops.push((Alu::Add, 15, Operand::Immediate(1)));
        let wide = plan(&ops).unwrap();
        assert_eq!(wide.heads.len(), writes.len());
        assert_eq!(wide.data.len(), writes.len() * (writes.len() + 1) / 2);
        assert!(wide.data.len() > INLINE_TERMS);
    }

    #[test]
    fn every_odd_factorial_part_has_an_exact_word_inverse() {
        for n in 1..=GPRS {
            let factorial = (1..=n as u64).product::<u64>();
            let odd = factorial >> factorial.trailing_zeros();
            assert_eq!(odd.wrapping_mul(odd_factorial_inverse(n)), 1);
        }
    }
}
