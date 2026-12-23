//! Short, linear arithmetic prefixes. Register numbers, immediates, addresses
//! and destinations belong to the bound plan, never to a shared receipt.
//! The generated body still performs all guest stores and control decisions.
use super::*;
use crate::arch::x86::Cpu;
use core::mem::offset_of;
const PC_OFFSET: u32 = offset_of!(Cpu, pc) as u32;
const FLAG_OFFSET: u32 = offset_of!(Cpu, flags) as u32;
use crate::{exec::blocks::frame_offset, jit::region::Operation, exec::rules::Rule};

// Optional Image-local extension; old owners receive only ordinary plans.
#[cfg(target_arch = "wasm32")]
pub(crate) const CONTRACT: u32 = 0x5354_0101;
pub(crate) const LIMIT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape([u8; LIMIT]);

pub(crate) fn tag(i: Instruction) -> Option<u8> {
    use Instruction::*;
    match i {
        Nop => Some(1),
        Mov(w, Operand::Register(r), _) | Lea(w, r, _) if !r.high => Some(4 + w as u8),
        // No partial flag producers, ADC/SBB or unary operations in this vocabulary.
        Alu(
            a @ (crate::arch::x86::decode::Alu::Add
            | crate::arch::x86::decode::Alu::Sub
            | crate::arch::x86::decode::Alu::And
            | crate::arch::x86::decode::Alu::Or
            | crate::arch::x86::decode::Alu::Xor
            | crate::arch::x86::decode::Alu::Test
            | crate::arch::x86::decode::Alu::Compare),
            w,
            Operand::Register(r),
            _,
        ) if !r.high => Some(8 + 4 * a as u8 + w as u8),
        Branch(cc @ 0..=15, _) => Some(64 + cc),
        _ => None,
    }
}
impl Shape {
    pub(crate) fn len(self) -> usize {
        self.0.iter().take_while(|&&t| t != 0).count()
    }

    pub(crate) fn of(plan: &Plan) -> Option<Self> {
        let n = plan.operations.len();
        if !(1..=LIMIT).contains(&n) || plan.handoffs != 0 || plan.dependencies.len() != n {
            return None;
        }
        let mut tags = [0; LIMIT];
        let mut pc = plan.entry;
        for (i, op) in plan.operations.iter().enumerate() {
            if op.pc != pc {
                return None;
            }
            let t = tag(op.rule.instruction)?;
            pc = pc.checked_add(u64::from(op.rule.length))?;
            if i + 1 < n {
                if t >= 64
                    || ![op.taken, op.fallthrough]
                        .into_iter()
                        .all(|x| matches!(x,Target::Inside(j) if j as usize==i+1))
                {
                    return None;
                }
            } else {
                let target = match op.rule.instruction {
                    Instruction::Branch(_, d) => pc.wrapping_add(d as u64),
                    _ => pc,
                };
                if !matches!(op.taken,Target::Outside(e) if e.kind==ExitKind::Cold&&e.pc==target)
                    || !matches!(op.fallthrough,Target::Outside(e) if e.kind==ExitKind::Cold&&e.pc==pc)
                    || plan.operations.iter().any(|o| o.pc == target)
                {
                    return None;
                }
            }
            tags[i] = t;
        }
        Some(Self(tags))
    }

    pub(crate) fn operation(self, i: usize, pc: u64, rule: Rule) -> Option<Operation> {
        if Some(self.0[i]) != tag(rule.instruction) {
            return None;
        }
        let next = pc.checked_add(u64::from(rule.length))?;
        let outside = |pc| {
            Target::Outside(Exit {
                pc,
                kind: ExitKind::Cold,
            })
        };
        let fallthrough = if i + 1 == self.len() {
            outside(next)
        } else {
            Target::Inside((i + 1) as u32)
        };
        let taken = match rule.instruction {
            Instruction::Branch(_, d) => outside(next.wrapping_add(d as u64)),
            _ => fallthrough,
        };
        Some(Operation {
            pc,
            rule,
            taken,
            fallthrough,
        })
    }

    // A complete ordinary plan has at least a 25-byte header. This short
    // record is disjoint, profile-scoped, and never contains guest bytes.
    pub(crate) fn receipt(self) -> Vec<u8> {
        let mut v = crate::cache::preparation_records::PROFILE.to_vec();
        v.extend_from_slice(b"\x05T1");
        v.extend_from_slice(&self.0);
        v
    }
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        let tags = bytes
            .strip_prefix(crate::cache::preparation_records::PROFILE)?
            .strip_prefix(b"\x05T1")?;
        let s = Self(tags.try_into().ok()?);
        let n = s.len();
        if n == 0 || tags[n..].iter().any(|&x| x != 0) {
            return None;
        }
        for (i, &t) in tags[..n].iter().enumerate() {
            if !(matches!(t,1|4..=15|24..=43) || (i + 1 == n && matches!(t, 64..=79))) {
                return None;
            }
        }
        Some(s)
    }

    pub(crate) fn compile(self, plan: &Plan) -> Vec<u8> {
        // The template is versioned as a whole. No decoded operand or
        // guest address may become a constant in this module.
        let mut b = Bytes::from(Vec::with_capacity(384));
        // Match the ordinary arithmetic emitter's register and scratch locals.
        b.0.extend_from_slice(&[5, 17, 0x7e, 1, 0x7f, 7, 0x7e, 4, 0x7f, 1, 0x7e]);
        let load = |b: &mut Bytes, offset: u32, wide: bool| {
            b.local(0);
            b.op(if wide { 0x29 } else { 0x28 });
            b.u(if wide { 3 } else { 2 });
            b.u(offset as u64);
        };
        let store = |b: &mut Bytes, offset: u32| {
            b.op(0x37);
            b.u(3);
            b.u(offset as u64);
        };
        let dst = Register {
            index: 0,
            high: false,
        };
        let src = Register {
            index: 1,
            high: false,
        };
        for (i, op) in plan.operations.iter().enumerate() {
            // Do not read even an operand of an ungranted instruction.
            b.local(1);
            b.i32(i as i32);
            b.op(0x4d);
            b.op(0x04);
            b.op(0x40);
            b.i32(i as i32);
            b.op(0x0f);
            b.op(0x0b);
            b.local(0);
            b.i64(i as u64);
            b.i64(self.0[i] as u64);
            b.op(0x10);
            b.u(0);
            b.op(0x45);
            b.op(0x04);
            b.op(0x40);
            b.i32(i as i32);
            b.op(0x0f);
            b.op(0x0b);

            load(&mut b, frame_offset::CPU, false);
            b.set(CPU);
            load(&mut b, frame_offset::SCRATCH, true);
            b.set(REGS + 1);
            let instruction = op.rule.instruction;
            if matches!(instruction, Instruction::Alu(..) | Instruction::Branch(..)) {
                b.load(FLAG_OFFSET);
                b.set(FLAGS);
            }
            if !matches!(instruction, Instruction::Branch(..) | Instruction::Nop) {
                b.local(CPU);
                load(&mut b, frame_offset::DST, false);
                b.op(0x6a);
                b.set(INDEX);
                b.local(INDEX);
                b.op(0x29);
                b.u(3);
                b.u(0);
                b.set(REGS);
                match instruction {
                    Instruction::Mov(w, ..) | Instruction::Lea(w, ..) => {
                        b.local(REGS + 1);
                        b.write(dst, w);
                    }
                    Instruction::Alu(a, w, ..) => {
                        arithmetic(
                            &mut b,
                            a,
                            w,
                            Operand::Register(dst),
                            Operand::Register(src),
                            ARITHMETIC,
                        );
                        b.local(CPU);
                        b.local(FLAGS);
                        store(&mut b, FLAG_OFFSET);
                    }
                    _ => unreachable!(),
                }
                if !matches!(instruction, Instruction::Alu(Alu::Compare | Alu::Test, ..)) {
                    b.local(INDEX);
                    b.local(REGS);
                    store(&mut b, 0);
                }
            }
            b.local(CPU);
            if let Instruction::Branch(cc, _) = instruction {
                b.local(REGS + 1);
                load(&mut b, frame_offset::NEXT, true);
                condition(&mut b, cc);
                b.op(0x1b);
            } else {
                load(&mut b, frame_offset::NEXT, true);
            }
            store(&mut b, PC_OFFSET);
        }
        b.i32(self.len() as i32);
        b.op(0x0b);
        Plan::module_bytes(Bytes::default(), b, super::Imports { stack: true, ..Default::default() }, Default::default(), false)
    }
}
