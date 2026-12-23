//! Six decoded instructions implement a byte-copy-until-zero loop. Recognize
//! semantics and exact CFG edges, never a binary name, absolute PC or encoding.
use super::Bytes;
use crate::{
    jit::region::{Operation, Target},
    arch::x86::decode::{Alu, Instruction, Operand, Width},
};
#[derive(Clone, Copy)]
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
pub(crate) struct ByteCopy {
    pub(crate) source: u8,
    pub(crate) destination: u8,
    pub(crate) byte: u8,
    // Relative PC offsets of the six instructions and the genuine fallthrough.
    pub(crate) offsets: [u8; 7],
}
impl ByteCopy {
    pub(crate) fn from_operations(ops: &[Operation]) -> Option<Self> {
        let [s, d, l, w, t, j] = ops else { return None };
        let inc = |op: &Operation| match op.rule.instruction {
            Instruction::Alu(
                Alu::Add,
                Width::Qword,
                Operand::Register(r),
                Operand::Immediate(1),
            ) if !r.high => Some(r.index),
            _ => None,
        };
        let (source, destination) = (inc(s)?, inc(d)?);
        let ptr = |a: crate::arch::x86::decode::Address, reg: u8| {
            a.base == Some(reg)
                && a.index.is_none()
                && !a.rip
                && a.segment == crate::arch::x86::decode::Segment::Flat
                && !a.narrow
                && a.displacement == 0
        };
        let Instruction::Extend(Width::Dword, Width::Byte, false, b, Operand::Memory(a)) =
            l.rule.instruction
        else {
            return None;
        };
        if b.high
            || !ptr(a, source)
            || source == destination
            || source == b.index
            || destination == b.index
        {
            return None;
        }
        let Instruction::Mov(Width::Byte, Operand::Memory(a), Operand::Register(v)) =
            w.rule.instruction
        else {
            return None;
        };
        if v != b
            || !ptr(a, destination)
            || t.rule.instruction
                != Instruction::Alu(
                    Alu::Test,
                    Width::Byte,
                    Operand::Register(b),
                    Operand::Register(b),
                )
        {
            return None;
        }
        let Instruction::Branch(5, disp) = j.rule.instruction else {
            return None;
        };
        let mut offsets = [0u8; 7];
        for (i, o) in ops.iter().enumerate() {
            if o.pc != s.pc.checked_add(u64::from(offsets[i]))?
                || !(1..=15).contains(&o.rule.length)
            {
                return None;
            }
            offsets[i + 1] = offsets[i].checked_add(o.rule.length)?;
            if i < 5
                && (!matches!(o.taken,Target::Inside(n) if n==i as u32+1)
                    || !matches!(o.fallthrough,Target::Inside(n) if n==i as u32+1))
            {
                return None;
            }
        }
        let end = s.pc.checked_add(u64::from(offsets[6]))?;
        if end.wrapping_add(disp as u64) != s.pc
            || !matches!(j.taken, Target::Inside(0))
            || !matches!(j.fallthrough,Target::Outside(e) if e.pc==end)
        {
            return None;
        }
        Some(Self {
            source,
            destination,
            byte: b.index,
            offsets,
        })
    }
    /// Use the existing typed engine helper. The owner supplies the validated
    /// copy shape through its private frame; no layout or import change is
    /// needed in either a resident-only or an existing Wasm host.
    pub(crate) fn module() -> Vec<u8> {
        Self::span_module(false)
    }

    pub(crate) fn span_module(resume: bool) -> Vec<u8> {
        let mut m = Bytes::from(b"\0asm\x01\0\0\0".to_vec());
        let mut types = Bytes::default();
        types.u(2);
        // run(frame, budget) and the existing stack(frame, u64, u64) type.
        for args in [&[0x7f, 0x7f][..], &[0x7f, 0x7e, 0x7e][..]] {
            types.byte(0x60);
            types.u(args.len() as u64);
            types.0.extend_from_slice(args);
            types.u(1);
            types.byte(0x7f);
        }
        m.section(1, types);
        let mut imports = Bytes::default();
        imports.u(1);
        imports.name("engine");
        imports.name("stack");
        imports.byte(0);
        imports.u(1);
        m.section(2, imports);
        let mut funcs = Bytes::default();
        funcs.u(1);
        funcs.u(0);
        m.section(3, funcs);
        let mut exports = Bytes::default();
        exports.u(if resume { 2 } else { 1 });
        exports.name("run");
        exports.byte(0);
        exports.u(1);
        if resume {
            exports.name("resume");
            exports.byte(0);
            exports.u(1);
        }
        m.section(7, exports);
        let mut body = Bytes::default();
        body.u(0);
        // At zero budget, even the frame need not denote readable memory.
        body.local(1);
        body.op(0x45); // i32.eqz
        body.op(0x04); // if
        body.op(0x40); // no block result
        body.i32(0);
        body.op(0x0f); // return
        body.op(0x0b); // end if
        body.local(0);
        body.local(1);
        body.op(0xad); // i64.extend_i32_u
        body.i64(0);
        body.op(0x10);
        body.u(0);
        body.op(0x0b);
        let mut code = Bytes::default();
        code.u(1);
        code.u(body.0.len() as u64);
        code.0.extend(body.0);
        m.section(10, code);
        m.0
    }
}
