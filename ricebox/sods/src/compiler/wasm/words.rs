//! A successful committed translation can authorize a page until control
//! reaches the owner. Values are always loaded from the live bytes.
use super::*;
use crate::code::frame_offset::WORDS;
use crate::memory::{
    PAGE, READ, WRITE,
    pages::{SALT, SLOTS},
};

const PTR: u32 = super::scoped_read::VALID; // mutually exclusive guard locals

// Each access class owns one call-local page. A zero bias is empty,
// including the harmless case of an identity-mapped backing.
const READ_BIAS: u32 = PTR + 1;
const WRITE_BIAS: u32 = PTR + 2;
const READ_BASE: u32 = PTR + 3;
const WRITE_BASE: u32 = PTR + 4;

impl Bytes {
    pub(super) fn forget_words(&mut self) {
        for bias in [READ_BIAS, WRITE_BIAS] {
            self.i32(0);
            self.set(bias);
        }
    }

    fn memarg(&mut self, op: u8, align: u64, offset: u32) {
        self.op(op);
        self.u(align);
        self.u(offset.into());
    }

    fn reject(&mut self) {
        self.op(0x0d);
        self.u(0);
    }

    fn pointer(&mut self, lookup: u64, width: Width, access: u8) {
        let (base, bias) = if access == READ { (READ_BASE, READ_BIAS) } else { (WRITE_BASE, WRITE_BIAS) };
        let bytes = (width.bits() / 8) as i32;
        // One unsigned subtraction checks the full virtual page and both
        // ends of the word, even near the top of the address space.
        self.local(bias);
        self.op(0x45);
        self.local(LOADED);
        self.local(base);
        self.op(0x7d);
        self.i64(PAGE as u64 - bytes as u64);
        self.op(0x56); // i64.gt_u
        self.op(0x72);
        self.op(0x04);
        self.byte(0x7f);
        self.local(0);
        self.local(LOADED);
        self.i32(bytes);
        self.i32(access.into());
        self.op(0x10);
        self.u(lookup);
        self.set(bias);
        self.set(base);
        self.op(0x05);
        self.local(LOADED);
        self.op(0xa7);
        self.local(bias);
        self.op(0x6a);
        self.op(0x0b);
    }

    fn probe(&mut self, lookup: u64, w: Width, access: u8, update: bool) {
        self.pointer(lookup, w, access);
        self.op(0x22);
        self.u(PTR.into());
        if update {
            // Same live backing for both permissions, before any effect.
            // Both probes are local and cannot refill or invalidate a slot.
            self.op(0x45);
            self.op(0x45);
            self.pointer(lookup, w, READ);
            self.local(PTR);
            self.op(0x46);
            self.op(0x71);
        }
        self.op(0x04);
    }

    pub(super) fn read_hit(&mut self, lookup: u64, w: Width) {
        self.probe(lookup, w, READ, false);
        self.byte(0x40);
        self.load_word(w);
        self.op(0x05); // else: ask the owner
    }

    fn load_word(&mut self, w: Width) {
        self.local(PTR);
        let load = match w {
            Width::Byte => 0x31,
            Width::Word => 0x33,
            Width::Dword => 0x35,
            Width::Qword => 0x29,
        };
        self.memarg(load, 0, 0);
        self.set(LOADED);
    }

    /// Single-word transfers use the same committed lookup as PUSH and
    /// POP. A hit returns the exact same scratch, target and disposition
    /// as the owner. Only a predicted internal destination may continue.
    pub(super) fn stack_hit(&mut self, lookup: u64, plan: &Plan, i: usize) {
        use crate::code::frame_offset::{NEXT, STACK_TRANSFER};
        let op = &plan.operations[i];
        let next = op.pc.wrapping_add(u64::from(op.rule.length));
        let sp = REGS + 4;
        let pop = matches!(op.rule.instruction, Instruction::Return(_));
        self.local(sp);
        if !pop {
            self.i64(8);
            self.op(0x7d);
        }
        self.set(LOADED);
        self.probe(lookup, Width::Qword, if pop { READ } else { WRITE }, false);
        self.byte(0x7f);
        self.local(0);
        self.i32(1);
        self.memarg(0x3a, 0, STACK_TRANSFER);
        self.local(SCRATCH);
        self.local(LOADED);
        if let Instruction::Return(extra) = op.rule.instruction {
            self.i64(8 + u64::from(extra));
            self.op(0x7c);
        }
        self.memarg(0x37, 3, 0);

        if !pop {
            self.local(PTR);
            self.location(next, plan.entry);
            self.memarg(0x37, 0, 0);
        }
        self.local(0);
        match op.rule.instruction {
            Instruction::Return(_) => {
                self.local(PTR);
                self.memarg(0x29, 0, 0);
            }
            Instruction::Call(d) => self.location(next.wrapping_add(d as u64), plan.entry),
            Instruction::Indirect(true, src) => self.value(src, Width::Qword),
            _ => unreachable!(),
        }
        self.op(0x22);
        self.u(A.into());
        self.memarg(0x37, 3, NEXT);
        if let Target::Inside(j) = op.taken {
            self.local(A);
            self.location(plan.operations[j as usize].pc, plan.entry);
            self.op(0x52);
            self.i32(1);
            self.op(0x6a);
        } else {
            self.i32(2);
        }
        self.op(0x05);
    }

    pub(super) fn store_input(&mut self, ins: Instruction, src: Operand, w: Width) {
        match ins {
            Instruction::Set(cc, _) => {
                condition(self, cc);
                self.op(0xad);
            }
            Instruction::PushFlags(_) => {
                self.local(FLAGS);
                self.i64(crate::cpu::PUSHF_MASK);
                self.op(0x83);
            }
            _ => self.value(src, w),
        }
    }

    pub(super) fn store_hit(&mut self, lookup: u64, w: Width, src: Operand, ins: Instruction) {
        let update = matches!(ins, Instruction::Alu(..) | Instruction::BitTest(..));
        self.probe(lookup, w, WRITE, update);
        self.byte(0x7f);
        self.local(PTR);
        if update {
            self.load_word(w);
            match ins {
                Instruction::Alu(op, _, dst, _) =>
                    arithmetic(self, op, w, dst, src, crate::cpu::effect::arithmetic_flags_written(op)),
                Instruction::BitTest(op, _, dst, _) => bits::test(self, op, w, dst, src),
                _ => unreachable!(),
            }
            self.local(CPU);
            self.local(FLAGS);
            self.memarg(0x37, 3, frame::FLAG_OFFSET);
            self.local(RESULT);
        } else {
            self.store_input(ins, src, w);
        }
        let store = match w {
            Width::Byte => 0x3c,
            Width::Word => 0x3d,
            Width::Dword => 0x3e,
            Width::Qword => 0x37,
        };
        self.memarg(store, 0, 0);
        self.i32(1); // committed, no watch
        self.op(0x05);
    }
}

// (frame, address, width, access) -> (pointer, page, bias). Zero pointer
// rejects this word. Zero bias with a pointer admits just this word.
// The layout assertions live beside the fields in memory/pages.rs.
pub(super) fn lookup() -> Bytes {
    const FRAME: u32 = 0;
    const VA: u32 = 1;
    const WIDTH: u32 = 2;
    const ACCESS: u32 = 3;
    const CACHE: u32 = 4;
    const SLOT: u32 = 5;
    const OFFSET: u32 = 6;
    const PAGE_DESC: u32 = 7;
    const DATA: u32 = 8;
    const TABLE: u32 = 9;
    let mut b = Bytes::default();
    b.0.extend([1, 6, 0x7f, 0x02, 0x40]); // six i32 locals, miss block
    b.local(FRAME);
    b.memarg(0x28, 2, WORDS);
    b.op(0x22);
    b.u(CACHE.into());
    b.op(0x45);
    b.reject();

    b.local(VA);
    b.op(0xa7);
    b.i32(PAGE as i32 - 1);
    b.op(0x71);
    b.op(0x22);
    b.u(OFFSET.into());
    b.local(WIDTH);
    b.op(0x6a);
    b.i32(PAGE as i32);
    b.op(0x4b); // offset + width > PAGE
    b.reject();

    b.local(CACHE);
    b.local(VA);
    b.op(0xa7);
    b.i32(12);
    b.op(0x76);
    b.local(ACCESS);
    b.i32(SALT as i32);
    b.op(0x6c);
    b.op(0x73);
    b.i32(SLOTS as i32 - 1);
    b.op(0x71);
    b.i32(24);
    b.op(0x6c);
    b.op(0x6a);
    b.set(SLOT); // slot relative to the epoch, 8 bytes before its fields
    b.local(SLOT);
    b.memarg(0x29, 3, 8);
    b.local(CACHE);
    b.memarg(0x29, 3, 0);
    b.op(0x52); // stale translation
    b.reject();

    b.local(SLOT);
    b.memarg(0x29, 3, 16);
    b.local(VA);
    b.i64(!(PAGE as u64 - 1));
    b.op(0x83);
    b.local(ACCESS);
    b.op(0xad);
    b.op(0x84);
    b.op(0x52); // wrong virtual page or access class
    b.reject();

    b.local(FRAME);
    b.memarg(0x28, 2, WORDS + 4);
    b.local(SLOT);
    b.memarg(0x28, 2, 24);
    b.i32(12 - 4); // physical byte base -> 16-byte page descriptor
    b.op(0x76);
    b.op(0x6a);
    b.set(PAGE_DESC);
    // A previous walk may have changed the executable mapping.
    // An internal transfer needs the same epoch proof as a store.
    b.local(FRAME);
    b.memarg(0x28, 2, WORDS + 8);
    b.memarg(0x29, 3, 0);
    b.local(FRAME);
    b.memarg(0x29, 3, WORDS + 16);
    b.op(0x52);
    b.reject();
    b.local(ACCESS);
    b.i32(WRITE.into());
    b.op(0x46);
    b.op(0x04);
    b.byte(0x40);
    b.local(PAGE_DESC);
    b.memarg(0x2d, 0, 8); // observed code bytes
    b.op(0x0d);
    b.u(1);
    // The scalar store consumes the masks for exactly the entries it
    // overlaps. A word spans at most two. An allocated table alone
    // does not mean either entry is still under observation.
    b.local(PAGE_DESC);
    b.memarg(0x28, 2, 4);
    b.op(0x22);
    b.u(TABLE.into());
    b.op(0x04);
    b.byte(0x40);
    for last in [false, true] {
        b.local(TABLE);
        b.local(OFFSET);
        if last {
            b.local(WIDTH);
            b.op(0x6a);
            b.i32(1);
            b.op(0x6b);
        }
        b.i32(3);
        b.op(0x76);
        b.op(0x6a);
        b.memarg(0x2d, 0, 0);
    }
    b.op(0x72);
    b.op(0x0d);
    b.u(2);
    b.op(0x0b);
    b.op(0x0b);

    b.local(PAGE_DESC);
    b.memarg(0x28, 2, 0);
    b.op(0x22);
    b.u(DATA.into());
    b.op(0x45);
    b.reject(); // demand-zero backing remains the owner's responsibility
    b.local(DATA);
    b.local(OFFSET);
    b.op(0x6a);
    b.local(VA);
    b.i64(!(PAGE as u64 - 1));
    b.op(0x83);
    // A table check covered only the entries touched by this store.
    // Retain no write authority for the rest of a partially watched page.
    b.i32(0);
    b.local(DATA);
    b.local(VA);
    b.op(0xa7);
    b.i32(-(PAGE as i32));
    b.op(0x71);
    b.op(0x6b);
    b.local(TABLE);
    b.op(0x1b);
    b.op(0x0f);
    b.op(0x0b);
    b.i32(0);
    b.i64(0);
    b.i32(0);
    b.op(0x0b);
    b
}
