//! Exact finite differences on the homogeneous register state, modulo 2^64.
//! For T = I + D, the certificate D^4 = 0 makes the first three differences
//! sufficient for every grant. This is a test on a basis, never on live values.
use super::*;

const GPRS: usize = 16;
const ONE: usize = GPRS;
const ORDER: usize = 3;
const CHOOSE: [u32; ORDER] = [A, B, RESULT];
// One-based chains, zero = empty. At most 64 nonzero coefficients
// across every output and degree, including the literal column.
#[derive(Clone, Copy, Default)]
struct Term {
    coefficient: u64,
    col: u8,
    next: u8,
}

struct Polynomial {
    heads: [[u8; GPRS]; ORDER],
    data: [Term; 64],
    written: u16,
    degree: usize,
    terms: usize,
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
        let mut p = Self {
            heads: [[0; GPRS]; ORDER],
            data: [Term::default(); 64],
            written: 0,
            degree: 0,
            terms: 0,
        };
        let counter = (latch.counter - REGS) as usize;
        while inputs != 0 {
            let col = inputs.trailing_zeros() as usize;
            inputs &= inputs - 1;
            let mut x = [0u64; GPRS + 1];
            x[col] = 1;
            for level in 0..=ORDER {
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
                    if level == ORDER {
                        return None;
                    }
                    nonzero = true;
                    // The counter's row is needed for later differences;
                    // it is materialized separately with a single subtraction.
                    if i != counter {
                        *p.data.get_mut(p.terms)? = Term {
                            coefficient: x[i],
                            col: col as u8,
                            next: p.heads[level][i],
                        };
                        p.terms += 1;
                        p.heads[level][i] = p.terms as u8;
                        p.degree = p.degree.max(level + 1);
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

    // The first DEC32 may clear high bits or wrap from zero. Materialize it
    // before using Qword arithmetic for the remainder of this bounded grant.
    fn fast_prefix(&self, latch: &DecLatch<'_>, b: &mut Bytes, trips: u32) {
        let peel = !latch.independent && latch.width == Width::Dword;
        if peel {
            latch.payload(b, false);
            latch.decrement(b);
        }
        // A = k complete laps before the final flag-producing lap.
        b.local(trips);
        b.i64(if peel { 2 } else { 1 });
        b.op(0x7d);
        b.set(A);
        if self.degree >= 2 {
            // k fits in u32, so k*(k-1) fits without truncation.
            b.local(A);
            b.local(A);
            b.i64(1);
            b.op(0x7d);
            b.op(0x7e);
            b.i64(1);
            b.op(0x88); // i64.shr_u
            b.set(B);
        }
        if self.degree >= 3 {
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
        for i in 0..GPRS {
            if self.written & (1 << i) == 0 {
                continue;
            }
            b.local(REGS + i as u32);
            for (level, &weight) in CHOOSE[..self.degree].iter().enumerate() {
                let mut head = self.heads[level][i];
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

#[inline(never)]
pub(super) fn emit(latch: &DecLatch<'_>, b: &mut Bytes) -> Option<u32> {
    let p = Polynomial::build(latch)?;
    let trips = countdown_trips(b, latch.counter, latch.width, latch.cost());
    // A bounded code-shape heuristic; never a correctness precondition.
    let work = 12 + 8 * p.degree + 6 * p.terms + 2 * p.written.count_ones() as usize;
    let floor = work.div_ceil(latch.arithmetic().count() + 1).max(2);
    b.local(trips);
    b.i64(floor as u64);
    b.op(0x56); // i64.gt_u
    b.op(0x04);
    b.byte(0x40);
    p.fast_prefix(latch, b, trips);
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
    Polynomial::build(latch)?;
    Some(crate::hot::COLD_WORK.div_ceil(latch.cost() as u64) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule::Rule;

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
        assert_eq!(p.degree, 3);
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
        assert_eq!((p.terms, p.degree), (14, 1));
        assert!(plan(&[(Alu::Sub, 1, Operand::Immediate(1))]).is_none());
        assert!(plan(&[(Alu::Add, 0, reg(0))]).is_none());
        assert!(plan(&[
            (Alu::Add, 0, reg(3)), (Alu::Add, 3, reg(2)),
            (Alu::Add, 2, reg(8)), (Alu::Add, 8, reg(0)),
        ]).is_none());
        assert!(plan(&[
            (Alu::Add, 0, reg(3)), (Alu::Add, 3, reg(2)),
            (Alu::Add, 2, reg(8)), (Alu::Add, 8, Operand::Immediate(1)),
        ]).is_none()); // degree four
    }
}
