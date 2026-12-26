//! Fold pointwise Boolean data flow across a complete XMM lap. Each atom
//! is an original vector (possibly with a dword permutation). A truth
//! table is a proof over arbitrary input bits, not a prediction.
use super::xmm_loop::{OperationKind, decode, shuffle, simd};
use super::Bytes;
use crate::jit::region::Operation;

const IDENTITY: u8 = 0xe4;
const BITS: [u16; 4] = [0xaaaa, 0xcccc, 0xf0f0, 0xff00];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Atom {
    register: u8,
    permutation: u8,
}

enum Expression {
    Zero,
    One(Atom),
    Binary(u8, Atom, Atom),
}

impl Expression {
    fn cost(&self) -> usize {
        let atom = |x: &Atom| usize::from(x.permutation != IDENTITY);
        match self {
            Self::Zero => 1,
            Self::One(x) => atom(x),
            Self::Binary(_, a, b) => 1 + atom(a) + atom(b),
        }
    }
}

pub(super) struct Lap(Vec<(u8, Expression)>);

struct Table {
    atoms: Vec<Atom>,
    values: [Option<u16>; 16],
}

impl Table {
    fn atom(&mut self, atom: Atom) -> Option<u16> {
        if let Some(i) = self.atoms.iter().position(|&a| a == atom) {
            return Some(BITS[i]);
        }
        let v = *BITS.get(self.atoms.len())?;
        self.atoms.push(atom);
        Some(v)
    }

    fn read(&mut self, reg: u8) -> Option<u16> {
        self.values[reg as usize].or_else(|| self.atom(Atom { register: reg, permutation: IDENTITY }))
    }

    fn rotate(&mut self, bits: u16, control: u8) -> Option<u16> {
        if control == IDENTITY {
            return Some(bits);
        }
        let mut substitutions = [0u16; 4];
        let original = self.atoms.len();
        for (i, substitution) in substitutions.iter_mut().enumerate().take(original) {
            // A variable with identical truth-table cofactors need not be
            // represented after permutation.
            let stride = 1 << i;
            if (bits ^ (bits >> stride)) & !BITS[i] == 0 {
                continue;
            }
            let old = self.atoms[i];
            *substitution = self.atom(Atom {
                register: old.register,
                permutation: (0..4).fold(0, |out, lane| {
                    let source = (control >> (lane * 2)) & 3;
                    out | (((old.permutation >> (source * 2)) & 3) << (lane * 2))
                }),
            })?;
        }
        let mut result = 0;
        for assignment in 0..16 {
            let original = substitutions.iter().enumerate().fold(0usize, |out, (i, t)| {
                out | ((((t >> assignment) & 1) as usize) << i)
            });
            result |= ((bits >> original) & 1) << assignment;
        }
        Some(result)
    }

    fn step(&mut self, operations: &[Operation]) -> Option<()> {
        for o in operations {
            if matches!(o.rule.instruction, crate::arch::x86::decode::Instruction::Nop) { continue; }
            let (dst, value) = match decode(o.rule.instruction)? {
                OperationKind::Packed { dst, src, opcode, swap } => {
                    let (a, b) = if swap { (src, dst) } else { (dst, src) };
                    let (p, q) = (self.read(a)?, self.read(b)?);
                    let bits = match opcode {
                        0x4e => p & q,
                        0x4f => p & !q,
                        0x50 => p | q,
                        0x51 => p ^ q,
                        // Disjoint addends cannot produce a carry in any lane.
                        0xae if p & q == 0 => p | q,
                        _ => return None,
                    };
                    (dst, bits)
                }
                OperationKind::ShuffleDwords { dst, src, control } => {
                    let src = self.read(src)?;
                    (dst, self.rotate(src, control)?)
                }
                OperationKind::FromI32 { .. } | OperationKind::Shift { .. } | OperationKind::MultiplyDwords { .. } => return None,
            };
            self.values[dst as usize] = Some(value);
        }
        Some(())
    }

    fn simple(&self, bits: u16) -> Option<Expression> {
        if bits == 0 {
            return Some(Expression::Zero);
        }
        for (i, &a) in self.atoms.iter().enumerate() {
            if BITS[i] == bits {
                return Some(Expression::One(a));
            }
        }
        for (i, &a) in self.atoms.iter().enumerate() {
            for (j, &b) in self.atoms.iter().enumerate() {
                if i == j {
                    continue;
                }
                let [p, q] = [BITS[i], BITS[j]];
                let opcode = match bits {
                    x if x == p & q => 0x4e,
                    x if x == p & !q => 0x4f,
                    x if x == p | q => 0x50,
                    x if x == p ^ q => 0x51,
                    _ => continue,
                };
                return Some(Expression::Binary(opcode, a, b));
            }
        }
        None
    }
}

impl Lap {
    #[inline(never)]
    pub(super) fn recognize(operations: &[Operation]) -> Option<Self> {
        let mut table = Table { atoms: Vec::new(), values: [None; 16] };
        table.step(operations)?;
        let mut updates = Vec::new();
        let mut cost = 0;
        for (dst, bits) in table.values.iter().enumerate() {
            let Some(bits) = *bits else { continue };
            let dst = dst as u8;
            let expr = table.simple(bits)?;
            if matches!(&expr, Expression::One(a) if a.register == dst && a.permutation == IDENTITY) {
                continue;
            }
            cost += expr.cost();
            updates.push((dst, expr));
        }
        (cost < operations.len()).then_some(Self(updates))
    }

    /// Prove global equality of successive lap powers, not equality
    /// of a concrete guest state. Four atoms admit a small exact table;
    /// cap compile-time exploration to four compositions plus the check.
    #[inline(never)]
    #[cfg(test)]
    pub(super) fn fixed_at(operations: &[Operation]) -> Option<i32> {
        let mut table = Table { atoms: Vec::new(), values: [None; 16] };
        table.step(operations)?;
        for lap in 1..=4 {
            let before = table.values;
            table.step(operations)?;
            if before == table.values {
                return Some(lap);
            }
        }
        None
    }

    /// Finite-state period of every bit, proven from symbolic preimages.
    /// Keep a nonempty prefix so the physical loop never receives zero.
    #[inline(never)]
    pub(super) fn orbit(operations: &[Operation]) -> Option<(i32, i32)> {
        let mut table = Table { atoms: Vec::new(), values: [None; 16] };
        let mut seen = [[None; 16]; 5];
        for lap in 1..=5 {
            table.step(operations)?;
            if let Some(i) = seen[..lap - 1].iter().position(|v| *v == table.values) {
                let prefix = i as i32 + 1;
                return Some((prefix, lap as i32 - prefix));
            }
            seen[lap - 1] = table.values;
        }
        None
    }

    #[inline(never)]
    pub(super) fn emit(&self, b: &mut Bytes, local: impl Fn(u8) -> u32) {
        let atom = |b: &mut Bytes, a: Atom| {
            b.local(local(a.register));
            if a.permutation != IDENTITY {
                b.local(local(a.register));
                shuffle(b, a.permutation);
            }
        };
        for (_, value) in &self.0 {
            match *value {
                Expression::Zero => {
                    simd(b, 12); // v128.const
                    b.0.extend_from_slice(&[0; 16]);
                }
                Expression::One(a) => atom(b, a),
                Expression::Binary(op, a, z) => {
                    atom(b, a);
                    atom(b, z);
                    simd(b, op);
                }
            }
        }
        // Publish only after every expression has read its original inputs.
        for (reg, _) in self.0.iter().rev() {
            b.set(local(*reg));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{jit::region::Target, exec::rules::Rule, arch::x86::decode::{Instruction, Operand, Register, VectorOp}};

    fn model(src: &[Instruction]) -> Vec<Operation> {
        src.iter().enumerate().map(|(i, &insn)| Operation {
            pc: i as u64,
            rule: Rule::new(insn, 1),
            taken: Target::Inside((i + 1) as u32),
            fallthrough: Target::Inside((i + 1) as u32),
        }).collect()
    }

    fn vector(op: VectorOp, dst: u8, src: u8) -> Instruction {
        Instruction::VectorBinary(op, dst, Operand::Register(Register { index: src, high: false }))
    }

    #[test]
    fn certifies_stable_laps_but_not_toggles_or_carrying_dwords() {
        assert_eq!(Lap::fixed_at(&model(&[vector(VectorOp::And, 7, 3)])), Some(1));
        assert_eq!(Lap::fixed_at(&model(&[vector(VectorOp::Xor, 7, 3)])), None);
        assert_eq!(Lap::fixed_at(&model(&[vector(VectorOp::Add(4), 7, 3)])), None);
        assert_eq!(Lap::fixed_at(&model(&[Instruction::VectorShuffle(0, 7, 7, 0x1b)])), None);
        let mixed = model(&[
            Instruction::VectorShuffle(0, 15, 15, 0x1b),
            vector(VectorOp::AndNot, 15, 8),
            vector(VectorOp::Or, 8, 15),
            vector(VectorOp::And, 15, 8),
            vector(VectorOp::Xor, 8, 15),
            vector(VectorOp::Add(4), 15, 8),
        ]);
        assert_eq!(Lap::orbit(&model(&[vector(VectorOp::Xor, 7, 3)])), Some((1, 2)));
        assert_eq!(Lap::orbit(&model(&[Instruction::VectorShuffle(0, 7, 7, 0x39)])), Some((1, 4)));
        assert_eq!(Lap::orbit(&model(&[Instruction::VectorShuffle(0, 7, 7, 0)])), Some((1, 1)));
        assert_eq!(Lap::orbit(&mixed), Some((4, 1)));
        assert_eq!(Lap::fixed_at(&mixed), Some(4));
        assert!(Lap::recognize(&mixed).is_some());
    }
}
