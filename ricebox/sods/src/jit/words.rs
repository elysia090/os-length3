//! The paged owner lends one live translation per page residue and
//! access class. A caller retains no bytes or authority of its own.
use super::*;
use crate::{exec::blocks::frame_offset::WORDS, ir::Update};
use crate::mem::{
    PAGE, PAGE_SHIFT, READ, WRITE, pages::word_offset as layout,
    pages::{FILLED, LARGE_PAGE, LARGE_SLOTS, LINE, SALT, SLOTS, STRIDE, STREAMS, WORD_BIAS, WORD_PAGES},
};

const PTR: u32 = super::scoped_read::VALID; // mutually exclusive guard locals

const GRANT: u32 = PTR + 1;
const GRANTS: u32 = GRANT + 1;
pub(super) const ANCHOR: u32 = GRANTS + 1;
const PERIOD: u32 = ANCHOR + 1;

pub(super) fn enter(header: &mut Bytes) {
    header.local(0);
    header.memarg(0x28, 2, WORDS + layout::GRANTS);
    header.set(GRANTS);
}

/// On one CPU a locked update is the same single-word read, change and
/// write as any other update of a plain page. An exchange leaves the
/// previous memory value in the scratch word for the shared register tail.
fn updates(ins: Instruction) -> bool {
    Update::memory(ins).is_some()
}

/// The first lap, last full lap and incomplete suffix always use the
/// original instructions. The middle may discard one isolated RAM effect
/// when the remaining operations already have an exact register solution.
pub(super) struct Projection {
    ops: Vec<crate::jit::region::Operation>,
    orbit: Option<u32>,
}

impl Projection {
    pub(super) fn new(plan: &Plan) -> Option<Self> {
        use Instruction::*;
        use Operand::{Memory, Register};
        let mut site = None;
        let mut read = 0u16;
        let mut written = 0u16;
        for (i, op) in plan.operations.iter().enumerate() {
            let (address, dst) = match op.rule.instruction {
                Mov(_, Register(dst), Memory(a)) | Extend(_, _, _, dst, Memory(a)) => (a, Some(dst)),
                Mov(_, Memory(a), Register(_) | Operand::Immediate(_)) => (a, None),
                Alu(_, _, Register(dst), src) => {
                    written |= 1u16 << dst.index;
                    if let Register(r) = src { read |= 1u16 << r.index; }
                    continue;
                }
                Nop | Jump(_) | Branch(..) => continue,
                _ => return None,
            };
            if site.replace((i, address, dst)).is_some() { return None; }
        }
        let (i, a, dst) = site?;
        let address = [a.base, a.index].into_iter().flatten().fold(0u16, |m, r| m | (1 << r));
        if address & written != 0 { return None; }
        let mut orbit = None;
        if let Some(dst) = dst {
            let bit = 1 << dst.index;
            if written & bit != 0 { return None; }
            if address & bit != 0 {
                // Only the next read may depend on this recurrence.
                if read & bit != 0 { return None; }
                orbit = Some(REGS + u32::from(dst.index));
            }
        }
        let mut ops = plan.operations.clone();
        ops[i].rule.instruction = Nop; // preserve the exact ordinal and cost
        register_block::DecLatch::for_entry(&ops)?;
        Some(Self { ops, orbit })
    }

    pub(super) fn cyclic(&self) -> bool { self.orbit.is_some() }

    pub(super) fn emit(&self, b: &mut Bytes) {
        let latch = register_block::DecLatch::for_entry(&self.ops).unwrap();
        if let Some(r) = self.orbit {
            // The only varying input to the next RAM read is r. Equal
            // full register values on the same live page prove a cycle.
            b.local(PERIOD);
            b.op(0x45);
            b.0.extend([0x04, 0x40]);
            b.local(r);
            b.set(ANCHOR);
            b.op(0x05);
            b.local(r);
            b.local(ANCHOR);
            b.op(0x51);
            b.0.extend([0x04, 0x40]);
            latch.middle(b, GRANT, Some(PERIOD));
            b.0.extend([0x0b, 0x0b]);
            b.local(PERIOD);
            b.i32(1);
            b.op(0x6a);
            b.set(PERIOD);
        } else {
            latch.middle(b, GRANT, None);
        }
    }
}

impl Bytes {
    pub(super) fn forget_words(&mut self) {
        let (first, held) = (self.1.pointers, self.1.shared);
        let mut clear = (GRANT..GRANT + u32::from(self.1.projected)).chain(self.1.windows.pointers())
            .chain((0..shared::SLOTS).filter(|i| held >> i & 1 != 0).map(|i| first + i));
        let Some(last) = clear.next() else { return };
        self.i32(0);
        for slot in clear {
            self.op(0x22); // local.tee leaves zero for the next slot
            self.u(slot.into());
        }
        self.set(last);
    }

    pub(super) fn memarg(&mut self, op: u8, align: u64, offset: u32) {
        self.op(op);
        self.u(align);
        self.u(offset.into());
    }

    pub(super) fn reject(&mut self) {
        self.op(0x0d);
        self.u(0);
    }

    // Leave the unsigned distance from the authorized virtual base.
    fn grant(&mut self, access: u8) -> u32 {
        let bank = if access == WRITE { STREAMS as u32 * STRIDE } else { 0 };
        self.local(LOADED);
        self.local(GRANTS);
        self.local(LOADED);
        self.op(0xa7);
        self.i32((PAGE.ilog2() - STRIDE.ilog2()) as i32);
        self.op(0x76);
        self.i32(((STREAMS as u32 - 1) * STRIDE) as i32);
        self.op(0x71);
        self.op(0x6a);
        self.op(0x22);
        self.u(GRANT.into());
        self.memarg(0x29, 3, bank + WORD_PAGES);
        self.op(0x7d);
        bank
    }

    // Cap the prepaid lap count by an unsigned i32 on the stack.
    fn cap_laps(&mut self, temp: u32) {
        self.set(temp);
        self.local(INDEX);
        self.local(temp);
        self.local(INDEX);
        self.local(temp);
        self.0.extend([0x49, 0x1b]);
        self.set(INDEX);
    }

    /// Lower the existing ordered transfer directly over the current
    /// grants. INDEX counts the extra laps. The last lap still executes
    /// its original induction updates and branch, but all its memory
    /// operations are already covered by the same authorized ranges.
    pub(super) fn copy_laps(
        &mut self, batch: Batch, offer: &crate::exec::stream::Offer,
        span: &crate::exec::stream::SpanCopy, temp: u32, plan: &Plan, block: &[usize],
    ) -> u32 {
        let crate::exec::stream::Bound::Counter(w, hi, lo, step) = offer.distance else {
            unreachable!()
        };
        let (len, done, take) = (temp, temp + 1, temp + 2);
        let width = span.bytes as i32;
        self.i32(0);
        self.set(done); // all refusals precede the first copy
        self.0.extend([0x02, 0x40]);
        self.value(hi, w);
        self.value(lo, w);
        self.op(0x58); // hi <= lo
        self.reject();
        self.value(hi, w);
        self.value(lo, w);
        self.op(0x7d);
        self.i64(1);
        self.op(0x7d);
        if step != 1 { self.i64(step); self.op(0x80); }
        // More than a page of laps is indistinguishable here.
        self.set(LOADED);
        self.local(batch.turns);
        self.i32(1);
        self.op(0x6b);
        self.set(INDEX);
        self.local(LOADED);
        self.op(0xa7);
        self.i32(PAGE as i32);
        self.local(LOADED);
        self.i64(PAGE as u64);
        self.0.extend([0x54, 0x1b]);
        self.cap_laps(len);
        self.local(INDEX);
        self.op(0x45);
        self.reject();

        for (a, access, ptr) in [(span.source, READ, PTR), (span.destination, WRITE, GRANT)] {
            self.address(a, &plan.operations[block[0]], plan.entry);
            self.set(LOADED);
            let bank = self.grant(access);
            self.i64(PAGE as u64 - span.bytes as u64);
            self.op(0x56);
            self.reject();
            if !span.backward { self.i32(PAGE as i32 - width); }
            self.local(LOADED);
            self.op(0xa7);
            self.i32(PAGE as i32 - 1);
            self.op(0x71);
            if !span.backward { self.op(0x6b); }
            self.i32(width);
            self.op(0x6e);
            self.cap_laps(len);
            self.local(LOADED);
            self.op(0xa7);
            self.local(GRANT);
            self.memarg(0x28, 2, bank + WORD_BIAS);
            self.op(0x6a);
            if span.backward { self.i32(width); self.op(0x6a); }
            self.set(ptr);
        }
        self.local(INDEX);
        self.i32(1);
        self.op(0x6a);
        self.i32(width);
        self.op(0x6c);
        self.set(len);

        // The directed physical distance is the available seed. A
        // destructive overlap grows by the completed prefix, exactly
        // as in Transfer::write. A sub-word distance needs real steps.
        self.0.extend([0x02, 0x40]);
        self.local(if span.backward { PTR } else { GRANT });
        self.local(if span.backward { GRANT } else { PTR });
        self.op(0x6b);
        self.set(take);
        self.local(take);
        self.op(0x45);
        self.reject(); // identical backing, no change to bytes
        if span.unit > 1 {
            self.local(take);
            self.i32(span.unit as i32);
            self.0.extend([0x49, 0x0d, 1]);
        }
        self.0.extend([0x03, 0x40]);
        self.local(take);
        self.local(len);
        self.local(take);
        self.local(len);
        self.0.extend([0x49, 0x1b]);
        self.set(take);
        self.local(GRANT);
        self.local(done);
        self.op(if span.backward { 0x6b } else { 0x6a });
        if span.backward { self.local(take); self.op(0x6b); }
        self.local(PTR);
        if span.backward { self.local(take); self.op(0x6b); }
        self.local(take);
        self.0.extend([0xfc, 10, 0, 0]); // memory.copy
        self.local(done);
        self.local(take);
        self.op(0x6a);
        self.set(done);
        self.local(len);
        self.local(take);
        self.op(0x6b);
        self.set(len);
        self.local(take);
        self.i32(1);
        self.op(0x74);
        self.set(take);
        self.local(len);
        self.0.extend([0x0d, 0, 0x0b, 0x0b]);

        // The last stored group contains every final load, even for a
        // destructive overlap. Recover values from the committed bytes
        // in program order, applying the original lane and extension.
        self.local(GRANT);
        self.local(INDEX);
        self.i32(width);
        self.op(0x6c);
        self.op(if span.backward { 0x6b } else { 0x6a });
        if span.backward { self.i32(width); self.op(0x6b); }
        self.set(done);
        let mut offset = if span.backward { span.bytes } else { 0 };
        for &i in block {
            let op = &plan.operations[i];
            let Some((_, w)) = memory_operand(op.rule.instruction) else { continue };
            let bytes = w.bits() as usize / 8;
            if span.backward { offset -= bytes; }
            self.local(done);
            self.load_at(w, offset as u32);
            emit_value(self, op, plan.entry, 0);
            if !span.backward { offset += bytes; }
        }
        debug_assert_eq!(offset, if span.backward { 0 } else { span.bytes });
        for &(reg, width, step) in &span.steps {
            self.local(REGS + u32::from(reg.index));
            self.local(INDEX);
            self.op(0xad);
            self.i64(step as u64);
            self.0.extend([0x7e, 0x7c]);
            self.write(reg, width);
        }
        self.charge_laps(batch, span.cost as usize);
        self.op(0x0b);
        done
    }

    // INDEX extra traversals were prepaid at the layout stride.
    fn charge_laps(&mut self, batch: Batch, cost: usize) {
        self.local(batch.turns);
        self.local(INDEX);
        self.op(0x6b);
        self.set(batch.turns);
        if batch.stride != cost {
            self.local(LEFT);
            self.local(INDEX);
            self.i32(batch.stride as i32 - cost as i32);
            self.0.extend([0x6c, 0x6a]);
            self.set(LEFT);
        }
    }

    /// A zero-terminated byte stream marks entries in a byte table. Run
    /// only extra *nonzero* laps here. Leave a funded, readable byte for
    /// the ordinary block, which produces the final index and flags.
    pub(super) fn table_laps(&mut self, batch: Batch, plan: &Plan, block: &[usize]) {
        use Instruction::*;
        use Operand::{Immediate, Memory, Register as Reg};
        let [load, step, mark, test, branch] = *block else { return };
        let op = |i: usize| plan.operations[i].rule.instruction;
        let Extend(Width::Dword | Width::Qword, Width::Byte, false, key, Memory(source)) = op(load) else { return };
        let Alu(crate::arch::x86::decode::Alu::Add, Width::Qword, Reg(cursor), Immediate(1)) = op(step) else { return };
        let Mov(Width::Byte, Memory(mut table), Immediate(value)) = op(mark) else { return };
        let Alu(crate::arch::x86::decode::Alu::Test, Width::Byte, Reg(a), Reg(b)) = op(test) else { return };
        if !matches!(op(branch), Branch(5, _)) || a != key || b != key || key.high
            || cursor.index == key.index || source.base != Some(cursor.index) || source.index.is_some()
            || source.rip || source.narrow || table.rip || table.narrow || table.scale != 0
            || table.index != Some(key.index) || table.base == Some(cursor.index) || table.base == Some(key.index)
        { return; }
        table.index = None;

        self.0.extend([0x02, 0x40]); // Any refusal runs the original block.
        self.local(batch.turns);
        self.i32(1);
        self.op(0x6b);
        self.set(INDEX);
        self.address(source, &plan.operations[load], plan.entry);
        self.set(LOADED);
        let read = self.grant(READ);
        self.i64(PAGE as u64 - 2);
        self.op(0x56);
        self.reject();
        self.i32(PAGE as i32 - 1);
        self.local(LOADED);
        self.op(0xa7);
        self.i32(PAGE as i32 - 1);
        self.0.extend([0x71, 0x6b]);
        self.cap_laps(PTR);
        self.local(INDEX);
        self.op(0x45);
        self.reject();
        self.local(LOADED);
        self.op(0xa7);
        self.local(GRANT);
        self.memarg(0x28, 2, read + WORD_BIAS);
        self.op(0x6a);
        self.set(PTR);
        self.address(table, &plan.operations[mark], plan.entry);
        self.set(LOADED);
        let write = self.grant(WRITE);
        self.i64(PAGE as u64 - 256);
        self.op(0x56);
        self.reject();
        self.local(LOADED);
        self.op(0xa7);
        self.local(GRANT);
        self.memarg(0x28, 2, write + WORD_BIAS);
        self.op(0x6a);
        self.set(GRANT);

        // Keep the original pointer below the loop. Read and write each
        // byte in order, including when the table aliases the input.
        self.local(PTR);
        self.local(PTR);
        self.local(INDEX);
        self.op(0x6a);
        self.set(INDEX);
        self.0.extend([0x02, 0x40, 0x03, 0x40]);
        self.local(PTR);
        self.memarg(0x31, 0, 0); // i64.load8_u
        self.op(0x22);
        self.u(LOADED.into());
        self.0.extend([0x50, 0x0d, 1]); // leave the terminator to the original lap
        self.local(GRANT);
        self.local(LOADED);
        self.0.extend([0xa7, 0x6a]);
        self.i32(value as u8 as i32);
        self.memarg(0x3a, 0, 0);
        self.local(PTR);
        self.i32(1);
        self.0.extend([0x6a, 0x22]);
        self.u(PTR.into());
        self.local(INDEX);
        self.0.extend([0x47, 0x0d, 0, 0x0b, 0x0b]);

        self.set(INDEX);
        self.local(PTR);
        self.local(INDEX);
        self.op(0x6b);
        self.set(INDEX);
        let src = REGS + u32::from(cursor.index);
        self.local(src);
        self.local(INDEX);
        self.0.extend([0xad, 0x7c]);
        self.set(src);
        self.charge_laps(batch, block.len());
        self.op(0x0b);
    }

    // A scalar and an invariant window use the same grant. Select its
    // slot by page number, then check the entire unsigned byte range.
    // A hit has no second validity check, even for zero pointer bias.
    fn pointer(&mut self, lookup: u64, bytes: i32, access: u8, reject: Option<u8>) {
        self.paged(lookup, bytes, access, reject, None);
    }

    /// With a width, each arm loads the word itself: the pointer of a hit
    /// then needs no register of its own and no second zero extension.
    fn paged(&mut self, lookup: u64, bytes: i32, access: u8, reject: Option<u8>, load: Option<Width>) {
        let Some(site) = self.1.site.take() else { return self.checked_page(lookup, bytes, access, reject, load) };
        let pointer = self.1.pointers + site.slot;
        if let Some(range) = site.range {
            let shift = |b: &mut Self, by: u64| if site.offset != 0 {
                b.local(LOADED);
                b.i64(by);
                b.op(0x7c);
                b.set(LOADED);
            };
            shift(self, u64::from(site.offset).wrapping_neg());
            self.checked_page(lookup, range as i32, access, None, None);
            self.set(pointer);
            shift(self, site.offset.into());
        }
        self.local(pointer);
        self.op(0x45);
        self.likely(false);
        self.0.extend([0x04, if load.is_some() { 0x40 } else { 0x7f }]);
        self.checked_page(lookup, bytes, access, reject.map(|d| d + 1), load);
        self.op(0x05);
        self.local(pointer);
        if let Some(w) = load {
            self.load_at(w, site.offset);
        } else if site.offset != 0 {
            self.i32(site.offset as i32);
            self.op(0x6a);
        }
        self.op(0x0b);
    }

    /// An access with its own check.
    fn checked_page(&mut self, lookup: u64, bytes: i32, access: u8, reject: Option<u8>, load: Option<Width>) {
        let bank = self.grant(access);
        self.i64(PAGE as u64 - bytes as u64);
        self.op(0x56);
        self.likely(false);
        self.0.extend([0x04, if load.is_some() { 0x40 } else { 0x7f }]);
        if self.1.cyclic {
            self.i32(0);
            self.set(PERIOD);
        }
        self.local(0);
        self.local(LOADED);
        self.i32(bytes);
        self.i32(access.into());
        self.local(GRANT);
        if bank != 0 { self.i32(bank as i32); self.op(0x6a); }
        self.op(0x10);
        self.u(lookup);
        if self.1.projected {
            self.i32(0);
            self.set(GRANT);
        }
        if let Some(depth) = reject {
            // Only the lookup can return a null pointer. A page hit
            // needs no second test before the actual memory operation.
            self.op(0x22);
            self.u(PTR.into());
            self.op(0x45);
            self.likely(false);
            self.0.extend([0x0d, depth]);
            self.local(PTR);
        }
        if let Some(w) = load { self.load_at(w, 0); }
        self.op(0x05);
        self.local(LOADED);
        self.op(0xa7);
        self.local(GRANT);
        self.memarg(0x28, 2, bank + WORD_BIAS);
        self.op(0x6a);
        if let Some(w) = load { self.load_at(w, 0); }
        self.op(0x0b);
    }

    // Both read forms leave two blocks open. The success arm may
    // consume one or more fields before read_miss opens the owner arm.
    pub(super) fn read_if(&mut self, lookup: u64, w: Width) {
        self.0.extend([0x02, 0x40, 0x02, 0x40]); // done, owner
        self.paged(lookup, (w.bits() / 8) as i32, READ, Some(1), Some(w));
    }

    /// One grant check covers a run of pushes or pops. The hit arm stores
    /// or loads every word and moves RSP once; a miss runs the originals.
    pub(super) fn stack_run(&mut self, plan: &Plan, ops: &[usize], lookup: u64) {
        let n = ops.len() as u64;
        let pop = matches!(plan.operations[ops[0]].rule.instruction, Instruction::Pop(..));
        let sp = REGS + 4;
        self.0.extend([0x02, 0x40, 0x02, 0x40]); // done, owner
        self.local(sp);
        if !pop { self.i64(8 * n); self.op(0x7d); }
        self.set(LOADED);
        self.pointer(lookup, (8 * n) as i32, if pop { READ } else { WRITE }, Some(1));
        self.set(PTR);
        for (j, &i) in ops.iter().enumerate() {
            let op = &plan.operations[i];
            match op.rule.instruction {
                Instruction::Push(_, src) => {
                    self.local(PTR);
                    self.value(src, Width::Qword);
                    self.memarg(0x37, 0, (8 * (n - 1 - j as u64)) as u32);
                }
                Instruction::Pop(_, Operand::Register(r)) => {
                    self.local(PTR);
                    self.memarg(0x29, 0, 8 * j as u32);
                    self.write(r, Width::Qword);
                }
                _ => unreachable!(),
            }
        }
        self.local(sp);
        self.i64(8 * n);
        self.op(if pop { 0x7c } else { 0x7d });
        self.set(sp);
        self.0.extend([0x0c, 1, 0x0b]);
        self.forget_words();
    }

    /// A write pointer for the address in LOADED, or the owner arm.
    pub(super) fn write_pointer(&mut self, lookup: u64, w: Width) {
        self.pointer(lookup, (w.bits() / 8) as i32, WRITE, Some(1));
    }

    pub(super) fn read_miss(&mut self) {
        self.0.extend([0x0c, 1, 0x0b]);
        self.forget_words();
    }

    /// Load one word into LOADED, or leave the inner of two open blocks.
    pub(super) fn read_word(&mut self, lookup: u64, w: Width) {
        self.paged(lookup, (w.bits() / 8) as i32, READ, Some(1), Some(w));
    }

    /// One string element. Both pages must hit before anything commits.
    /// All but the comparisons keep an outstanding recipe in A, B and RESULT.
    pub(super) fn string_hit(&mut self, lookup: u64, op: crate::arch::x86::decode::StringOp, w: Width) {
        use crate::arch::x86::decode::StringOp::*;
        let bytes = (w.bits() / 8) as i32;
        let compares = matches!(op, Compare | Scan);
        let (source, target) = (!matches!(op, Store | Scan), !matches!(op, Load));
        if source {
            self.local(REGS + 6);
            self.set(LOADED);
            self.read_word(lookup, w);
        }
        if target {
            if source {
                self.local(LOADED);
                self.set(CARRY);
            }
            self.local(REGS + 7);
            self.set(LOADED);
            if compares {
                self.read_word(lookup, w);
                if source { self.local(CARRY); } else { self.value(Operand::Register(Register { index: 0, high: false }), w); }
                self.op(0x22);
                self.u(A.into());
                self.local(LOADED);
                self.op(0x22);
                self.u(B.into());
                self.op(0x7d);
                self.mask(w);
                self.set(RESULT);
                publish_arithmetic(self, Alu::Sub, w, ARITHMETIC);
            } else {
                self.pointer(lookup, bytes, WRITE, Some(1));
                self.local(if source { CARRY } else { REGS });
                self.memarg(match w { Width::Byte => 0x3c, Width::Word => 0x3d, Width::Dword => 0x3e, Width::Qword => 0x37 }, 0, 0);
            }
        } else {
            self.local(LOADED);
            self.write(crate::arch::x86::decode::Register { index: 0, high: false }, w);
        }
        // The size, less twice of it when DF is set.
        for r in [(source, 6), (target, 7)].into_iter().filter(|r| r.0).map(|r| REGS + r.1) {
            self.local(r);
            self.i64(bytes as u64);
            self.local(FLAGS);
            self.i64(crate::arch::x86::DF);
            self.op(0x83);
            self.i64(u64::from((crate::arch::x86::DF as u32).ilog2() - (2 * bytes as u32).ilog2()));
            self.0.extend([0x88, 0x7d, 0x7c]);
            self.set(r);
        }
    }

    fn load_word(&mut self, w: Width) {
        self.local(PTR);
        self.load_at(w, 0);
    }

    fn load_at(&mut self, w: Width, offset: u32) {
        let load = match w {
            Width::Byte => 0x31,
            Width::Word => 0x33,
            Width::Dword => 0x35,
            Width::Qword => 0x29,
        };
        self.memarg(load, 0, offset);
        self.set(LOADED);
    }

    /// Single-word transfers use the same committed lookup as PUSH and
    /// POP. Both arms commit the stack pointer and actual target to
    /// locals. Only the owner arm needs to transport them in the frame.
    /// The target inside this region leaves both blocks around the owner arm.
    pub(super) fn stack_hit(&mut self, lookup: u64, plan: &Plan, i: usize, retired: impl Fn(&mut Self)) {
        let op = &plan.operations[i];
        let next = op.pc.wrapping_add(u64::from(op.rule.length));
        let sp = REGS + 4;
        let pop = matches!(op.rule.instruction, Instruction::Return(_));
        let jump = matches!(op.rule.instruction, Instruction::Indirect(false, _));
        // A target in memory is read first, through its own grant. Both
        // reads and the pushed word must hit before anything commits.
        if let Instruction::Indirect(_, Operand::Memory(a)) = op.rule.instruction {
            self.address(a, op, plan.entry);
            self.set(LOADED);
            self.pointer(lookup, 8, READ, Some(1));
            self.memarg(0x29, 0, 0);
            self.set(CARRY);
        }
        self.local(sp);
        if !pop && !jump {
            self.i64(8);
            self.op(0x7d);
        }
        self.set(LOADED);
        if !jump {
            self.pointer(lookup, 8, if pop { READ } else { WRITE }, Some(1));
            self.set(PTR);
        }
        self.1.stacked = true;

        // Evaluate the target with the original SP, including CALL RSP.
        if pop {
            self.local(PTR);
            self.memarg(0x29, 0, 0);
        } else {
            if !jump {
                self.local(PTR);
                self.location(next, plan.entry);
                self.memarg(0x37, 0, 0);
            }
            match op.rule.instruction {
                Instruction::Call(d) => self.location(next.wrapping_add(d as u64), plan.entry),
                Instruction::Indirect(_, Operand::Memory(_)) => self.local(CARRY),
                Instruction::Indirect(_, src) => self.value(src, Width::Qword),
                _ => unreachable!(),
            }
        }
        self.set(PC);
        self.local(LOADED);
        if let Instruction::Return(extra) = op.rule.instruction {
            self.i64(8 + u64::from(extra));
            self.op(0x7c);
        }
        self.set(sp);
        retired(self);
        if let Target::Inside(j) = op.taken {
            if matches!(op.rule.instruction, Instruction::Call(_)) {
                self.0.extend([0x0c, 2]);
                return;
            }
            self.local(PC);
            self.location(plan.operations[j as usize].pc, plan.entry);
            self.0.extend([0x51, 0x0d, 2]);
        }
        self.i32(2);
        self.set(INDEX);
        self.0.extend([0x0c, 1]);
    }

    /// CLI, STI, POPF, SWAPGS, RDTSC and control register accesses when
    /// nothing else can observe them. Returns whether the hit arm exists:
    /// it falls through committed, and leaves the innermost block otherwise.
    pub(super) fn control_hit(&mut self, ins: Instruction, lookup: Option<u64>, followed: bool, prefix: Prefix<'_>) -> bool {
        use crate::arch::x86::{decode::System, Cpu, IF};
        use crate::exec::blocks::frame_offset::END;
        use core::mem::offset_of;
        let register = |index| Register { index, high: false };
        match (ins, lookup) {
            // POPF in ring 0 reads the stack through its page grant. The
            // owner keeps a miss, a change of TF, RF or AC, and an IF that
            // turns on before interrupts were checked for this grant.
            (Instruction::System(System::PopFlags(Width::Qword)), Some(lookup)) => {
                const WRITABLE: u64 = 0x257fd5;
                const TRAPS: u64 = (1 << 8) | (1 << 16) | (1 << 18);
                self.ring0();
                self.local(REGS + 4);
                self.set(LOADED);
                self.pointer(lookup, 8, READ, Some(1));
                self.memarg(0x29, 0, 0);
                self.i64(WRITABLE);
                self.op(0x83);
                self.local(FLAGS);
                self.i64(!WRITABLE & !0x10000);
                self.op(0x83);
                self.op(0x84);
                self.i64(2);
                self.op(0x84);
                self.op(0x22);
                self.u(B.into());
                self.local(FLAGS);
                self.op(0x85);
                self.i64(TRAPS);
                self.op(0x83);
                self.i64(0);
                self.op(0x52);
                self.reject();
                self.local(B);
                self.local(FLAGS);
                self.i64(u64::MAX);
                self.op(0x85);
                self.op(0x83);
                self.i64(IF);
                self.op(0x83);
                self.op(0x50);
                self.checked();
                self.local(B);
                self.set(FLAGS);
                self.local(REGS + 4);
                self.i64(8);
                self.op(0x7c);
                self.set(REGS + 4);
            }
            // The owner computes the counter from the credit left after
            // this instruction, exactly as below.
            (Instruction::System(System::Tsc), _) => {
                self.local(0);
                self.memarg(0x29, 3, END);
                self.credit();
                self.i32((prefix.offset + prefix.done.len() + 1) as i32);
                self.op(0x6b);
                self.op(0xad);
                self.op(0x7d);
                self.op(0x22);
                self.u(LOADED.into());
                self.write(register(0), Width::Dword);
                self.local(LOADED);
                self.i64(32);
                self.op(0x88);
                self.set(REGS + 2);
            }
            (Instruction::System(System::SwapGs), Some(_)) => {
                self.ring0();
                let (gs, kernel) = (offset_of!(Cpu, gs_base) as u32, offset_of!(Cpu, kernel_gs) as u32);
                self.load(gs);
                self.set(A);
                self.local(CPU);
                self.load(kernel);
                self.memarg(0x37, 3, gs);
                self.local(CPU);
                self.local(A);
                self.memarg(0x37, 3, kernel);
            }
            // STI unmasks only when its successor runs before any boundary,
            // which keeps its one-instruction interrupt shadow, and only
            // while no interrupt is due within the checked grant.
            (Instruction::System(System::Interrupt(on)), Some(_)) if !on || followed => {
                self.ring0();
                if on {
                    self.local(FLAGS);
                    self.i64(IF);
                    self.0.extend([0x83, 0x50, 0x45]); // IF already set
                    self.checked();
                }
                self.local(FLAGS);
                self.i64(if on { IF } else { !IF });
                self.op(if on { 0x84 } else { 0x83 });
                self.set(FLAGS);
            }
            // CR2 is part of the CPU state; only ring 0 may read it.
            (Instruction::System(System::Control(false, 2, r)), Some(_)) => {
                self.ring0();
                self.load(offset_of!(Cpu, cr2) as u32);
                self.set(REGS + u32::from(r));
            }
            // reload_root preserves every proof for an identical CR3.
            // Any change, including just its low bits, goes to the owner.
            (Instruction::System(System::Control(write, 3, r)), Some(_)) => {
                self.ring0();
                self.local(0);
                self.memarg(0x28, 2, WORDS + layout::CACHE);
                self.memarg(0x29, 3, crate::system::pc::CR3_OFFSET);
                if write {
                    self.local(REGS + u32::from(r));
                    self.op(0x52);
                    self.reject();
                } else {
                    self.set(REGS + u32::from(r));
                }
            }
            _ => return false,
        }
        true
    }

    /// The condition on the stack, or interrupts checked for this grant.
    fn checked(&mut self) {
        self.local(0);
        self.memarg(0x2d, 0, crate::exec::blocks::frame_offset::INTERRUPTS_CHECKED);
        self.0.extend([0x72, 0x45]);
        self.reject();
    }

    /// Reject unless the CPU is in ring 0. The word view's clock is the live
    /// execution epoch, whose low bit is the current privilege; a
    /// disabled view has no clock and answers no.
    fn ring0(&mut self) {
        self.local(0);
        self.memarg(0x28, 2, WORDS + layout::CLOCK);
        self.op(0x22);
        self.u(PTR.into());
        self.op(0x45);
        self.reject();
        self.local(PTR);
        self.memarg(0x29, 3, 0);
        self.op(0xa7);
        self.i32(1);
        self.op(0x71);
        self.reject();
    }

    pub(super) fn store_input(&mut self, ins: Instruction, src: Operand, w: Width) {
        match ins {
            Instruction::Set(cc, _) => {
                condition(self, cc);
                self.op(0xad);
            }
            Instruction::VectorScalar(false, _, v, _) | Instruction::VectorLow(false, v, _) => xmm_loop::low_word(self, v, w),
            Instruction::PushFlags(_) => {
                self.local(FLAGS);
                self.i64(crate::arch::x86::PUSHF_MASK);
                self.op(0x83);
            }
            _ => self.value(src, w),
        }
    }

    /// Low halves followed by their high halves, possibly interleaved.
    /// Keep complete loads on the Wasm stack until all ranges pass. The
    /// replay arm can then expose any partial result in the original order.
    pub(super) fn half_loads(&mut self, plan: &Plan, ops: &[usize], lookup: u64, shared: Option<&shared::Shared>) -> Option<usize> {
        let half = |i: usize| match plan.operations[i].rule.instruction {
            Instruction::VectorHalf(false, high, r, Operand::Memory(a)) if !a.rip && !a.narrow => Some((high, r, a)),
            _ => None,
        };
        let (false, first, _) = half(*ops.first()?)? else { return None };
        let (high, second, _) = half(*ops.get(1)?)?;
        let pairs = if high { 1 } else if first != second { 2 } else { return None };
        let run = ops.get(..2 * pairs)?;
        for j in 0..pairs {
            let (_, r, mut a) = half(run[j])?;
            a.displacement = a.displacement.checked_add(8)?;
            if half(run[j + pairs])? != (true, r, a) { return None; }
        }
        self.0.extend([0x02, 0x40, 0x02, 0x40]); // done, replay
        for &i in &run[..pairs] {
            let (_, _, a) = half(i).unwrap();
            self.address(a, &plan.operations[i], plan.entry);
            self.set(LOADED);
            self.local(CPU);
            self.pointer(lookup, 16, READ, Some(1));
            xmm_loop::simd(self, 0); // v128.load
            self.0.extend([0, 0]);
        }
        for &i in run[..pairs].iter().rev() {
            xmm_loop::store_vector(self, half(i).unwrap().1);
        }
        if let Some(shared) = shared { shared.skip(self, run); }
        self.0.extend([0x0c, 1, 0x0b]);
        Some(run.len())
    }

    /// Consecutive full-width XMM moves in one funded block. All addresses
    /// have the same alignment. On a miss no register or byte has changed,
    /// so replay can fault or stop after any individual move.
    pub(super) fn vector_run(&mut self, plan: &Plan, ops: &[usize], lookup: u64) -> Option<usize> {
        let transfer = |i: usize| match plan.operations[i].rule.instruction {
            Instruction::VectorLoad(r, Operand::Memory(a), aligned) => Some((a, false, aligned, r)),
            Instruction::VectorStore(Operand::Memory(a), r, aligned) => Some((a, true, aligned, r)),
            _ => None,
        };
        let (start, store, mut aligned, _) = transfer(*ops.first()?)?;
        if start.rip || start.narrow { return None; }
        let mut count = 1;
        for &i in ops.iter().take(PAGE / 16).skip(1) {
            let Some((a, write, strict, _)) = transfer(i) else { break };
            if write != store || (Address { displacement: start.displacement, ..a }) != start
                || a.displacement.checked_sub(start.displacement) != Some(16 * count as i32)
            { break; }
            aligned |= strict;
            count += 1;
        }
        if count < 2 { return None; }
        self.0.extend([0x02, 0x40, 0x02, 0x40]); // done, replay
        self.address(start, &plan.operations[ops[0]], plan.entry);
        self.set(LOADED);
        self.vector_pointer(lookup, 16 * count as i32, aligned, store);
        for (j, &i) in ops[..count].iter().enumerate() {
            self.vector_move(xmm_loop::offset(transfer(i).unwrap().3), 16 * j as u64, store);
        }
        self.0.extend([0x0c, 1, 0x0b]);
        Some(count)
    }

    /// Check exactly the vector or half being moved. The owner raises
    /// #GP on a misaligned address for an aligned form.
    pub(super) fn vector_hit(&mut self, lookup: u64, ins: Instruction) {
        let (at, bytes, aligned, store) = match ins {
            Instruction::VectorLoad(r, Operand::Memory(_), aligned) => (xmm_loop::offset(r), 16, aligned, false),
            Instruction::VectorStore(Operand::Memory(_), r, aligned) => (xmm_loop::offset(r), 16, aligned, true),
            Instruction::VectorHalf(store, high, r, Operand::Memory(_)) =>
                (xmm_loop::offset(r) + 8 * u64::from(high), 8, false, store),
            _ => unreachable!(),
        };
        self.vector_pointer(lookup, bytes, aligned, store);
        if bytes == 8 {
            // A half load leaves the other lane untouched (unlike MOVQ).
            self.local(if store { PTR } else { CPU });
            self.local(if store { CPU } else { PTR });
            self.memarg(0x29, 0, if store { at as u32 } else { 0 });
            self.memarg(0x37, 0, if store { 0 } else { at as u32 });
        } else {
            self.vector_move(at, 0, store);
        }
    }

    fn vector_pointer(&mut self, lookup: u64, bytes: i32, aligned: bool, store: bool) {
        if aligned {
            self.local(LOADED);
            self.op(0xa7);
            self.i32(15);
            self.op(0x71);
            self.likely(false);
            self.0.extend([0x0d, 0]);
        }
        self.pointer(lookup, bytes, if store { WRITE } else { READ }, Some(1));
        self.set(PTR);
    }

    fn vector_move(&mut self, at: u64, offset: u64, store: bool) {
        let (dst, src) = if store { (PTR, CPU) } else { (CPU, PTR) };
        self.local(dst);
        self.local(src);
        xmm_loop::simd(self, 0); // v128.load
        self.u(0);
        self.u(if store { at } else { offset });
        xmm_loop::simd(self, 11); // v128.store
        self.u(0);
        self.u(if store { offset } else { at });
    }

    // A paged write grant is a present, writable leaf: x86 has no
    // write-only page, so the same backing also grants the read of an
    // update. The write probe alone covers both.
    pub(super) fn store_hit(&mut self, lookup: u64, window: Option<(Window, u32)>, w: Width, src: Operand, ins: Instruction) {
        let update = Update::memory(ins);
        let offset = if let Some((win, disp)) = window {
            win.pointer(self, WRITE, lookup);
            self.0.extend([0x45, 0x0d, 0]);
            self.local(win.ptr);
            disp
        } else {
            if update.is_none() && let Some((_, a, _)) = word_store(ins)
                && self.1.windows.row(a, WRITE).is_some() {
                self.run_pointer(lookup, a, (w.bits() / 8) as i32, WRITE);
                self.op(0x22);
                self.u(PTR.into());
                self.0.extend([0x45, 0x0d, 0]);
            } else {
                self.pointer(lookup, (w.bits() / 8) as i32, WRITE, Some(1));
                self.set(PTR);
            }
            self.local(PTR);
            0
        };
        if let Some((update, _, a, _)) = update {
            let dst = Operand::Memory(a);
            self.load_word(w);
            match update {
                Update::Arithmetic(op) => arithmetic(self, op, w, dst, src, crate::ir::arithmetic_flags_written(op)),
                Update::Bit(op) => bits::test(self, op, w, dst, src),
                Update::Shift(op) => bits::shift(self, op, w, dst, src, None, ARITHMETIC),
                Update::Exchange => {
                    self.value(src, w);
                    self.set(RESULT);
                }
                Update::ExchangeAdd =>
                    arithmetic(self, Alu::Add, w, dst, src, crate::ir::arithmetic_flags_written(Alu::Add)),
                Update::CompareExchange => {
                    // Compare the accumulator with memory. Equal stores
                    // the source; otherwise memory keeps its value.
                    let ax = Operand::Register(crate::arch::x86::decode::Register { index: 0, high: false });
                    arithmetic(self, Alu::Compare, w, ax, dst, crate::ir::arithmetic_flags_written(Alu::Compare));
                    self.value(src, w);
                    self.local(LOADED);
                    condition(self, 4);
                    self.op(0x1b);
                    self.set(RESULT);
                }
                Update::RotateCarry(_) => unreachable!("not in a region"),
            }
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
        self.memarg(store, 0, offset);
    }
}

// (frame, address, width, access, grant slot) -> pointer or zero.
// Publish only whole-page permissions after the complete check.
// The layout assertions live beside the fields in memory/pages.rs.
pub(super) fn lookup(lookup: u64) -> Bytes {
    const FRAME: u32 = 0;
    const VA: u32 = 1;
    const WIDTH: u32 = 2;
    const ACCESS: u32 = 3;
    const KEY: u32 = 4;
    const CACHE: u32 = 5;
    const SLOT: u32 = 6;
    const OFFSET: u32 = 7;
    const PAGE_DESC: u32 = 8;
    const DATA: u32 = 9;
    const TABLE: u32 = 10;
    const PHYSICAL: u32 = 11;
    const FIRST: u32 = 12;
    let mut b = Bytes::default();
    b.0.extend([1, 8, 0x7f, 0x02, 0x40]); // eight i32 locals, miss block
    b.local(VA);
    b.op(0xa7);
    b.i32(PAGE as i32 - 1);
    b.op(0x71);
    b.set(OFFSET);
    b.i32(PAGE as i32);
    b.local(OFFSET);
    b.0.extend([0x6b, 0x22]);
    b.u(FIRST.into());
    b.local(WIDTH);
    b.0.extend([0x49, 0x04, 0x40]);
    // Split only once. Each fragment fits a page, so a call on a
    // missing grant takes the ordinary single-page path below.
    b.local(WIDTH);
    b.i32(PAGE as i32);
    b.0.extend([0x4b, 0x0d, 1]);
    let fragment = |b: &mut Bytes, len: u32, ptr: u32| {
        b.local(VA);
        b.i64(!(PAGE as u64 - 1));
        b.op(0x83);
        b.local(KEY);
        b.memarg(0x29, 3, WORD_PAGES);
        b.0.extend([0x51, 0x04, 0x7f]);
        b.local(VA);
        b.op(0xa7);
        b.local(KEY);
        b.memarg(0x28, 2, WORD_BIAS);
        b.0.extend([0x6a, 0x05]);
        for local in [FRAME, VA, len, ACCESS, KEY] { b.local(local); }
        b.op(0x10);
        b.u(lookup);
        b.0.extend([0x0b, 0x22]);
        b.u(ptr.into());
        b.0.extend([0x45, 0x0d, 1]);
    };
    fragment(&mut b, FIRST, DATA);
    b.local(VA);
    b.local(FIRST);
    b.0.extend([0xad, 0x7c, 0x22]);
    b.u(VA.into());
    b.0.extend([0x50, 0x0d, 1]); // wrap
    b.local(WIDTH);
    b.local(FIRST);
    b.op(0x6b);
    b.set(WIDTH);
    // The next residue wraps within the same read or write bank.
    b.local(KEY);
    b.i32(STRIDE as i32);
    b.op(0x6a);
    b.local(VA);
    b.op(0xa7);
    b.i32((STREAMS * PAGE - 1) as i32);
    b.0.extend([0x71, 0x45]);
    b.i32((STREAMS as u32 * STRIDE) as i32);
    b.0.extend([0x6c, 0x6b]);
    b.set(KEY);
    fragment(&mut b, WIDTH, SLOT);
    b.local(DATA);
    b.local(FIRST);
    b.op(0x6a);
    b.local(SLOT);
    b.0.extend([0x47, 0x0d, 1]); // noncontiguous backing
    b.local(DATA);
    b.0.extend([0x0f, 0x0b]);

    b.local(FRAME);
    b.memarg(0x28, 2, WORDS + layout::CACHE);
    b.op(0x22);
    b.u(CACHE.into());
    b.op(0x45);
    b.reject();

    // Read a committed 4 KiB or 2 MiB translation. Both yield the
    // physical 4 KiB slice, never a host pointer to the entire leaf.
    // On a large leaf the low bits of the VA select the slice directly.
    b.0.extend([0x02, 0x40, 0x02, 0x40]); // translated, try small
    for (size, slots, offset) in [
        (PAGE, SLOTS, layout::SMALL),
        (LARGE_PAGE, LARGE_SLOTS, layout::LARGE),
    ] {
        b.local(CACHE);
        b.local(VA);
        b.op(0xa7);
        b.i32(size.ilog2() as i32);
        b.op(0x76);
        b.local(ACCESS);
        b.i32(SALT as i32);
        b.op(0x6c);
        b.op(0x73);
        b.i32(slots as i32 - 1);
        b.op(0x71);
        b.i32(layout::ENTRY_BYTES as i32);
        b.op(0x6c);
        b.op(0x6a);
        b.set(SLOT);
        let miss = if size == PAGE { 0 } else { 1 };
        b.local(SLOT);
        b.memarg(0x29, 3, offset);
        b.local(CACHE);
        b.memarg(0x29, 3, 0);
        b.op(0x52);
        b.0.extend([0x04, 0x40]); // generation or privilege changed
        // An upper-half entry stamped since the last full flush, with the
        // same privilege, is still live: renew it in place. Test the
        // entry's own tag: the slot may hold another page's entry.
        b.local(SLOT);
        b.memarg(0x29, 3, offset + layout::TAG);
        b.i64(63);
        b.op(0x88);
        b.op(0x50);
        b.0.extend([0x0d, miss + 1]);
        b.local(SLOT);
        b.memarg(0x29, 3, offset);
        b.local(CACHE);
        b.memarg(0x29, 3, 0);
        b.op(0x85);
        b.i64(1);
        b.op(0x83);
        b.op(0xa7);
        b.0.extend([0x0d, miss + 1]);
        b.local(SLOT);
        b.memarg(0x29, 3, offset);
        b.i64(!1);
        b.op(0x83);
        b.local(CACHE);
        b.memarg(0x29, 3, layout::UPPER_SINCE);
        b.op(0x54);
        b.0.extend([0x0d, miss + 1]);
        b.local(SLOT);
        b.local(CACHE);
        b.memarg(0x29, 3, 0);
        b.memarg(0x37, 3, offset);
        b.op(0x0b);
        b.local(SLOT);
        b.memarg(0x29, 3, offset + layout::TAG);
        b.local(VA);
        b.i64(!(size as u64 - 1));
        b.op(0x83);
        b.local(ACCESS);
        b.op(0xad);
        b.op(0x84);
        b.0.extend([0x52, 0x0d, miss]); // wrong VA or access class
        b.local(SLOT);
        b.memarg(0x28, 2, offset + layout::BASE);
        if size > PAGE {
            b.local(VA);
            b.op(0xa7);
            b.i32((size - PAGE) as i32);
            b.0.extend([0x71, 0x72]); // aligned base | (va & 0x1ff000)
        }
        b.set(PHYSICAL);
        if size == PAGE { b.0.extend([0x0c, 1]); }
        b.op(0x0b);
    }
    b.local(FRAME);
    b.memarg(0x28, 2, WORDS + layout::PAGES);
    b.local(PHYSICAL);
    b.i32((PAGE_SHIFT - layout::PAGE_BYTES.ilog2()) as i32); // physical page base to descriptor
    b.op(0x76);
    b.op(0x6a);
    b.set(PAGE_DESC);
    // A previous walk may have changed the executable mapping.
    // An internal transfer needs the same epoch proof as a store.
    b.local(FRAME);
    b.memarg(0x28, 2, WORDS + layout::CLOCK);
    b.memarg(0x29, 3, 0);
    b.local(FRAME);
    b.memarg(0x29, 3, WORDS + layout::EXPECTED);
    b.op(0x52);
    b.reject();
    b.local(ACCESS);
    b.i32(WRITE.into());
    b.op(0x46);
    b.op(0x04);
    b.byte(0x40);
    b.local(PAGE_DESC);
    b.memarg(0x2f, 1, layout::CODE); // observed code, a checkpoint to save or no backing
    b.op(0x0d);
    b.u(1);
    // Endpoint checks suffice for at most eight bytes. A wider window
    // on an observed page must defer to individual operations.
    b.local(PAGE_DESC);
    b.memarg(0x2f, 1, layout::WATCHED); // number of live masks
    b.op(0x04);
    b.byte(0x40);
    b.local(WIDTH);
    b.i32(8);
    b.0.extend([0x4b, 0x0d, 2]);
    b.local(PAGE_DESC);
    b.memarg(0x28, 2, layout::TABLE);
    b.set(TABLE);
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
    b.set(DATA); // the shared zero frame before the first store
    // A permission limited to this exact interval cannot evict a live grant.
    b.local(TABLE);
    b.op(0x45);
    b.0.extend([0x04, 0x40]);
    b.local(KEY);
    b.local(VA);
    b.i64(!(PAGE as u64 - 1));
    b.op(0x83);
    b.memarg(0x37, 3, WORD_PAGES);
    b.local(KEY);
    b.local(DATA);
    b.local(VA);
    b.op(0xa7);
    b.i32(-(PAGE as i32));
    b.op(0x71);
    b.op(0x6b);
    b.memarg(0x36, 2, WORD_BIAS);
    // Publish the physical owner only on a successful write refill.
    // Keep the hit sequence unchanged, including across virtual aliases.
    b.local(ACCESS);
    b.i32(WRITE.into());
    b.0.extend([0x46, 0x04, 0x40]);
    b.local(KEY);
    b.local(PHYSICAL);
    b.i32(PAGE_SHIFT as i32);
    b.op(0x76);
    b.memarg(0x36, 2, layout::PFN);
    b.local(PAGE_DESC);
    b.local(PAGE_DESC);
    b.memarg(0x29, 3, layout::ALIASES);
    b.i64(1);
    b.local(VA);
    b.i64(u64::from(PAGE.ilog2() + LINE.ilog2()));
    b.0.extend([0x88, 0x86, 0x84]);
    b.memarg(0x37, 3, layout::ALIASES);
    b.op(0x0b);
    // A successful whole-page refill dirties exactly one line. Mark
    // it here so a grant hit still needs only the original range test.
    // The shift masks its count modulo 64, selecting the page residue.
    b.local(FRAME);
    b.memarg(0x28, 2, WORDS + layout::GRANTS);
    b.local(ACCESS); // READ = 1, WRITE = 2
    b.i32(3);
    b.op(0x74); // i32.shl
    b.op(0x6a);
    b.local(VA); // each half of the address space has its own pair
    b.i64(63);
    b.op(0x88);
    b.op(0xa7);
    b.i32(4);
    b.0.extend([0x74, 0x6a]);
    b.set(SLOT);
    b.local(SLOT);
    b.local(SLOT);
    b.memarg(0x29, 3, FILLED - 8);
    b.i64(1);
    b.local(VA);
    b.i64(u64::from(PAGE.ilog2() + LINE.ilog2()));
    b.op(0x88); // i64.shr_u
    b.op(0x86); // i64.shl
    b.op(0x84); // i64.or
    b.memarg(0x37, 3, FILLED - 8);
    b.op(0x0b);
    b.local(DATA);
    b.local(OFFSET);
    b.op(0x6a);
    b.op(0x0f);
    b.op(0x0b);
    b.i32(0);
    b.op(0x0b);
    b
}

/// Whether the shared string function can run this REP. It handles STOS
/// and MOVS with flat 64-bit addresses.
pub(super) fn repeats(ins: Instruction) -> Option<(bool, Width)> {
    use crate::arch::x86::decode::{Segment, StringOp};
    match ins {
        Instruction::String { op: op @ (StringOp::Store | StringOp::Move), width, repeat: 1.., narrow: false, segment: Segment::Flat } =>
            Some((op == StringOp::Move, width)),
        _ => None,
    }
}

// (frame, kind, limit, flags, rax, rcx, rsi, rdi) -> units paid or zero.
// Run the funded prefix when each operand fits a contiguous span of
// plain RAM. Zero leaves all effects and faults to the owner. Kind is
// one bit for a move and the log2 of the element above it.
pub(super) fn strings(lookup: u64) -> Bytes {
    use crate::exec::blocks::frame_offset::{TICKET, UNRETIRED};
    const FRAME: u32 = 0;
    const KIND: u32 = 1;
    const LIMIT: u32 = 2;
    const DIRECTION: u32 = 3;
    const RAX: u32 = 4;
    const RCX: u32 = 5;
    const RSI: u32 = 6;
    const RDI: u32 = 7;
    const LEN: u32 = 8;
    const DST: u32 = 9;
    const SRC: u32 = 10;
    const SLOT: u32 = 11;
    const BACK: u32 = 12;
    const WIDTH: u32 = 13;
    const GAP: u32 = 14;
    const PARTIAL: u32 = 15;
    // Below this many bytes a loop of vectors beats the bulk operation.
    const BULK: i32 = 256;
    let mut b = Bytes::default();
    b.0.extend([1, 8, 0x7f, 0x02, 0x40]); // eight i32 locals, owner block
    b.local(FRAME);
    b.memarg(0x29, 3, TICKET);
    b.op(0x50);
    b.reject();
    b.local(RCX);
    b.0.extend([0x50, 0x04, 0x40]); // nothing to do, one unit
    b.i32(1);
    b.0.extend([0x0f, 0x0b]);
    // The caller supplies the actual credit, including the REP's slot.
    b.local(RCX);
    b.local(LIMIT);
    b.0.extend([0xad, 0x56, 0x22]); // count > unsigned credit
    b.u(PARTIAL.into());
    b.0.extend([0x04, 0x40]);
    b.local(LIMIT);
    b.0.extend([0x45, 0x0d, 1]);
    b.local(LIMIT);
    b.op(0xad);
    b.set(RCX);
    b.op(0x0b);
    b.local(RCX);
    b.i64(PAGE as u64);
    b.op(0x56);
    b.reject();
    b.i32(1);
    b.local(KIND);
    b.i32(1);
    b.0.extend([0x76, 0x74, 0x22]); // 1 << (kind >> 1)
    b.u(WIDTH.into());
    b.local(RCX);
    b.0.extend([0xa7, 0x6c, 0x22]); // width * count
    b.u(LEN.into());
    b.i32(PAGE as i32);
    b.op(0x4b);
    b.reject();
    // Check the entire interval from its lowest address in either direction.
    // Only the local copies of the indices move before both checks succeed.
    b.local(DIRECTION);
    b.op(0xa7);
    b.i32(crate::arch::x86::DF as i32);
    b.0.extend([0x71, 0x22]);
    b.u(BACK.into());
    b.0.extend([0x04, 0x40]);
    for index in [RSI, RDI] {
        b.local(index);
        b.local(LEN);
        b.local(WIDTH);
        b.0.extend([0x6b, 0xad, 0x7d]);
        b.set(index);
    }
    b.op(0x0b);
    // The same test as a word access, for a length known only here.
    let grant = |b: &mut Bytes, va: u32, access: u8, out: u32, owner: u8| {
        let bank = if access == WRITE { STREAMS as u32 * STRIDE } else { 0 };
        b.local(va);
        b.local(FRAME);
        b.memarg(0x28, 2, WORDS + layout::GRANTS);
        b.local(va);
        b.op(0xa7);
        b.i32((PAGE.ilog2() - STRIDE.ilog2()) as i32);
        b.op(0x76);
        b.i32(((STREAMS as u32 - 1) * STRIDE) as i32);
        b.op(0x71);
        b.op(0x6a);
        b.i32(bank as i32);
        b.0.extend([0x6a, 0x22]);
        b.u(SLOT.into());
        b.memarg(0x29, 3, WORD_PAGES);
        b.op(0x7d);
        b.i32(PAGE as i32);
        b.local(LEN);
        b.0.extend([0x6b, 0xad, 0x56, 0x04, 0x7f]);
        b.local(FRAME);
        b.local(va);
        b.local(LEN);
        b.i32(access.into());
        b.local(SLOT);
        b.op(0x10);
        b.u(lookup);
        b.op(0x05);
        b.local(va);
        b.op(0xa7);
        b.local(SLOT);
        b.memarg(0x28, 2, WORD_BIAS);
        b.0.extend([0x6a, 0x0b, 0x22]);
        b.u(out.into());
        b.0.extend([0x45, 0x0d, owner]);
    };
    // Eight, four, two and one bytes left of a vector. Every offset is
    // a multiple of the next piece, so a fill pattern stays in phase.
    let tail = |b: &mut Bytes, piece: &dyn Fn(&mut Bytes, u32, i32)| {
        for bytes in [8, 4, 2, 1] {
            b.local(LEN);
            b.i32(bytes);
            b.0.extend([0x71, 0x04, 0x40]);
            piece(b, match bytes { 8 => 0x37, 4 => 0x3e, 2 => 0x3d, _ => 0x3c }, bytes);
            b.op(0x0b);
        }
    };
    let bump = |b: &mut Bytes, local: u32, by: i32| {
        b.local(local);
        b.i32(by);
        b.op(0x6a);
        b.set(local);
    };
    let paid = |b: &mut Bytes| {
        // Only the final element of a completed REP retires the instruction.
        b.local(FRAME);
        b.local(FRAME);
        b.memarg(0x28, 2, UNRETIRED);
        b.local(RCX);
        b.op(0xa7);
        b.local(PARTIAL);
        b.0.extend([0x45, 0x6b, 0x6a]);
        b.memarg(0x36, 2, UNRETIRED);
        b.local(RCX);
        b.0.extend([0xa7, 0x0f]);
    };
    let vectors = |b: &mut Bytes, one: &dyn Fn(&mut Bytes)| {
        b.0.extend([0x02, 0x40, 0x03, 0x40]);
        b.local(LEN);
        b.i32(16);
        b.0.extend([0x49, 0x0d, 1]);
        one(b);
        bump(b, DST, 16);
        bump(b, LEN, -16);
        b.0.extend([0x0c, 0, 0x0b, 0x0b]);
    };
    grant(&mut b, RDI, WRITE, DST, 0);

    b.local(KIND);
    b.i32(1);
    b.0.extend([0x71, 0x04, 0x40]);
    grant(&mut b, RSI, READ, SRC, 1);
    // Compare backing pointers, including virtual aliases. As in
    // mem::repeated::expand, a store into the unread part of the source
    // repeats a seed only if the gap covers a whole element.
    b.local(SRC);
    b.local(DST);
    b.op(0x6b);
    b.local(DST);
    b.local(SRC);
    b.op(0x6b);
    b.local(BACK);
    b.0.extend([0x1b, 0x22]); // select the distance in execution order
    b.u(GAP.into());
    b.local(LEN);
    b.0.extend([0x49, 0x04, 0x40]);
    b.local(GAP);
    b.local(WIDTH);
    b.0.extend([0x49, 0x04, 0x40]);
    // With a smaller gap, each load must see the preceding store but
    // none of its own store. Walk whole elements in guest order.
    b.local(GAP);
    b.0.extend([0x04, 0x40]); // identical backing needs no copy
    b.local(BACK);
    b.0.extend([0x04, 0x40]);
    for ptr in [SRC, DST] {
        b.local(ptr);
        b.local(LEN);
        b.local(WIDTH);
        b.0.extend([0x6b, 0x6a]);
        b.set(ptr);
    }
    b.i32(0);
    b.local(WIDTH);
    b.op(0x6b);
    b.set(WIDTH);
    b.op(0x0b);
    for (scale, load, store) in [(1, 0x2f, 0x3b), (2, 0x28, 0x36), (3, 0x29, 0x37)] {
        b.local(KIND);
        b.i32(1 | (scale << 1));
        b.0.extend([0x46, 0x04, 0x40, 0x03, 0x40]);
        b.local(DST);
        b.local(SRC);
        b.memarg(load, 0, 0);
        b.memarg(store, 0, 0);
        for ptr in [SRC, DST] {
            b.local(ptr);
            b.local(WIDTH);
            b.op(0x6a);
            b.set(ptr);
        }
        bump(&mut b, LEN, -(1 << scale));
        b.local(LEN);
        b.0.extend([0x0d, 0, 0x0b, 0x0b]);
    }
    b.op(0x0b);
    paid(&mut b);
    b.op(0x0b);
    // Copy only bytes already available, doubling that span each time.
    // Forward keeps the source start fixed, backward keeps its end fixed.
    b.0.extend([0x03, 0x40]);
    for ptr in [DST, SRC] {
        b.local(ptr);
        b.local(LEN);
        b.local(GAP);
        b.op(0x6b);
        b.i32(0);
        b.local(BACK);
        b.0.extend([0x1b, 0x6a]);
    }
    b.local(GAP);
    b.0.extend([0xfc, 10, 0, 0]); // memory.copy
    b.local(BACK);
    b.0.extend([0x04, 0x40]);
    b.local(SRC);
    b.local(GAP);
    b.op(0x6a);
    b.set(SRC);
    b.op(0x05);
    b.local(DST);
    b.local(GAP);
    b.op(0x6a);
    b.set(DST);
    b.op(0x0b);
    b.local(LEN);
    b.local(GAP);
    b.op(0x6b);
    b.set(LEN);
    b.local(GAP);
    b.i32(1);
    b.0.extend([0x74, 0x22]);
    b.u(GAP.into());
    b.local(LEN);
    b.0.extend([0x49, 0x0d, 0, 0x0b, 0x0b]);
    // Forward vector stores could overwrite a backward move's source.
    b.local(LEN);
    b.i32(BULK);
    b.op(0x4f);
    b.local(BACK);
    b.0.extend([0x72, 0x04, 0x40]);
    for local in [DST, SRC, LEN] { b.local(local); }
    b.0.extend([0xfc, 10, 0, 0, 0x05]); // memory.copy
    vectors(&mut b, &|b| {
        b.local(DST);
        b.local(SRC);
        super::xmm_loop::simd(b, 0); // v128.load
        b.0.extend([0, 0]);
        super::xmm_loop::simd(b, 11); // v128.store
        b.0.extend([0, 0]);
        bump(b, SRC, 16);
    });
    tail(&mut b, &|b, store, bytes| {
        b.local(DST);
        b.local(SRC);
        b.memarg(match bytes { 8 => 0x29, 4 => 0x35, 2 => 0x33, _ => 0x31 }, 0, 0);
        b.memarg(store as u8, 0, 0);
        bump(b, DST, bytes);
        bump(b, SRC, bytes);
    });
    b.op(0x0b);
    paid(&mut b);
    b.op(0x0b);

    // Repeat the element across a word.
    b.0.extend([0x02, 0x40, 0x02, 0x40, 0x02, 0x40, 0x02, 0x40]);
    b.local(KIND);
    b.i32(1);
    b.0.extend([0x76, 0x0e, 3, 0, 1, 2, 3, 0x0b]);
    for (w, ones, out) in [(Width::Byte, 0x0101_0101_0101_0101, 2), (Width::Word, 0x0001_0001_0001_0001, 1), (Width::Dword, 0x1_0000_0001, 0)] {
        b.local(RAX);
        b.mask(w);
        b.i64(ones);
        b.op(0x7e);
        b.set(RAX);
        if out != 0 { b.0.extend([0x0c, out]); }
        b.op(0x0b);
    }
    // Equal bytes take the bulk fill.
    b.local(LEN);
    b.i32(BULK);
    b.op(0x4f);
    b.local(RAX);
    b.local(RAX);
    b.i64(8);
    b.0.extend([0x89, 0x51, 0x71, 0x04, 0x40]);
    b.local(DST);
    b.local(RAX);
    b.op(0xa7);
    b.local(LEN);
    b.0.extend([0xfc, 11, 0, 0x05]); // memory.fill
    vectors(&mut b, &|b| {
        for at in [0, 8] {
            b.local(DST);
            b.local(RAX);
            b.memarg(0x37, 0, at);
        }
    });
    tail(&mut b, &|b, store, bytes| {
        b.local(DST);
        b.local(RAX);
        b.memarg(store as u8, 0, 0);
        bump(b, DST, bytes);
    });
    b.op(0x0b);
    paid(&mut b);
    b.op(0x0b);
    b.i32(0);
    b.op(0x0b);
    b
}

/// The union of scalar fields must cover one checked word. A later
/// read may close an earlier gap. Stop at a changed address register. An intervening
/// LEA is replayed in order and cannot overwrite the address. The slower
/// case still commits each original operation in guest order.
fn fields(plan: &Plan, ops: &[usize]) -> Option<(Address, Width, usize)> {
    let (mut start, _) = memory_operand(plan.operations[ops[0]].rule.instruction)?;
    if start.narrow || start.rip { return None; }
    let mut end = i64::from(start.displacement);
    let mut covered = 0u16;
    let mut best = None;
    for (i, &ordinal) in ops.iter().take(8).enumerate() {
        let (dst, a, width) = match plan.operations[ordinal].rule.instruction {
            Instruction::Extend(_, w, _, dst, Operand::Memory(a))
            | Instruction::Mov(w, Operand::Register(dst), Operand::Memory(a)) => (dst, a, w),
            Instruction::Lea(Width::Dword | Width::Qword, r, _)
                if start.base != Some(r.index) && start.index != Some(r.index) => continue,
            _ => break,
        };
        if (Address { displacement: start.displacement, ..a }) != start { break; }
        let at = i64::from(a.displacement);
        let next = at + i64::from(width.bits() / 8);
        let old = i64::from(start.displacement);
        let low = old.min(at);
        end = end.max(next);
        let bytes = end - low;
        if bytes > 8 { break; }
        if at < old { start = a; }
        covered = (covered << (old - low)) | (((1u16 << (next - at)) - 1) << (at - low));
        if i > 0 && covered == (1 << bytes) - 1 {
            let w = match bytes { 2 => Some(Width::Word), 4 => Some(Width::Dword), 8 => Some(Width::Qword), _ => None };
            if let Some(w) = w { best = Some((start, w, i + 1)); }
        }
        if covered == 255 || a.base == Some(dst.index) || a.index == Some(dst.index) { break; }
    }
    best
}

impl Bytes {
    // The local addend belongs to one run of authorized pages. Extend
    // only after the next page has independently passed the ordinary
    // lookup and has the same linear-memory bias. Length zero is empty,
    // so even an addend of zero works. Owner calls clear every length.
    fn run_pointer(&mut self, lookup: u64, a: Address, width: i32, access: u8) {
        let Some((bias, len, base)) = self.1.windows.row(a, access) else {
            self.pointer(lookup, width, access, None);
            return;
        };
        self.local(LOADED);
        self.local(base);
        self.op(0x7d);
        self.local(len);
        self.i32(width);
        self.0.extend([0x6b, 0xad, 0x56]); // unsigned offset > len - width
        self.local(len);
        self.0.extend([0x45, 0x72, 0x04, 0x7f]);
        self.pointer(lookup, width, access, None);
        self.op(0x22);
        self.u(PTR.into());
        if access == WRITE {
            // A watched page can authorize one word without publishing a
            // full grant. That pointer is never borrowed for another word.
            self.0.extend([0x45, 0x45]);
            self.local(GRANT);
            self.memarg(0x29, 3, STREAMS as u32 * STRIDE + WORD_PAGES);
            self.local(LOADED);
            self.i64(!(PAGE as u64 - 1));
            self.0.extend([0x83, 0x51, 0x71]);
        }
        self.0.extend([0x04, 0x40]);
        self.local(LOADED);
        self.i64(!(PAGE as u64 - 1));
        self.op(0x83);
        self.local(base);
        self.op(0x7d);
        self.local(len);
        self.0.extend([0xad, 0x51]);
        self.local(bias);
        self.local(PTR);
        self.local(LOADED);
        self.0.extend([0xa7, 0x6b, 0x46, 0x71]);
        self.0.extend([0x04, 0x40]);
        self.local(len);
        self.i32(PAGE as i32);
        self.op(0x6a);
        self.set(len);
        self.op(0x05);
        self.local(LOADED);
        self.i64(!(PAGE as u64 - 1));
        self.op(0x83);
        self.set(base);
        self.i32(PAGE as i32);
        self.set(len);
        self.local(PTR);
        self.local(LOADED);
        self.0.extend([0xa7, 0x6b]);
        self.set(bias);
        self.0.extend([0x0b, 0x0b]);
        self.local(PTR);
        self.op(0x05);
        self.local(LOADED);
        self.op(0xa7);
        self.local(bias);
        self.0.extend([0x6a, 0x0b]);
    }

    pub(super) fn read_window(&mut self, lookup: u64, start: Address, word: Width) {
        if self.1.windows.row(start, READ).is_none() {
            self.read_if(lookup, word);
            return;
        }
        self.0.extend([0x02, 0x40, 0x02, 0x40]);
        self.run_pointer(lookup, start, (word.bits() / 8) as i32, READ);
        self.op(0x22);
        self.u(PTR.into());
        self.op(0x45);
        self.likely(false);
        self.0.extend([0x0d, 0]); // miss enters the owner arm
        self.local(PTR);
        self.load_at(word, 0);
    }

    /// A funded prefix may have a single checked read on a page hit.
    /// A miss replays the original reads, retaining the exact fault PC.
    pub(super) fn read_fields(
        &mut self, prefix: Prefix<'_>, block: &[usize], depth: u32, lookup: u64, shared: Option<&shared::Shared>,
    ) -> Option<usize> {
        let (plan, k) = (prefix.plan, prefix.done.len());
        let (start, word, count) = fields(plan, &block[k..])?;
        if let Some(shared) = shared {
            let reads = block[k..k + count].iter().copied()
                .filter(|&i| memory_operand(plan.operations[i].rule.instruction).is_some());
            self.1.site = shared.run(reads.clone());
            // Without a common pointer keep the separate accesses, each
            // of which may be the first of its group.
            if self.1.site.is_none() && reads.clone().any(|i| shared.sites[i].is_some()) { return None; }
            self.1.shared = reads.fold(0, |live, i| live | shared.live[i]);
        }
        self.address(start, &plan.operations[block[k]], plan.entry);
        self.set(LOADED);
        self.read_window(lookup, start, word);
        self.local(LOADED);
        self.set(CARRY); // keep A, B and RESULT for an outstanding status recipe
        for &j in &block[k..k + count] {
            let op = &plan.operations[j];
            let Some((a, w)) = memory_operand(op.rule.instruction) else {
                emit_value(self, op, plan.entry, 0);
                continue;
            };
            self.local(CARRY);
            let shift = (a.displacement - start.displacement) * 8;
            if shift != 0 { self.i64(shift as u64); self.op(0x88); }
            self.mask(w);
            self.set(LOADED);
            emit_value(self, op, plan.entry, 0);
        }
        self.read_miss();
        for (offset, &j) in block[k..k + count].iter().enumerate() {
            let op = &plan.operations[j];
            let Some((a, w)) = memory_operand(op.rule.instruction) else {
                emit_value(self, op, plan.entry, 0);
                continue;
            };
            let prefix = Prefix { done: &block[..k + offset], ..prefix };
            guarded_operand(self, a, w, op, plan.entry, ReadGuard::Ordinary,
                |b, _| prefix.require(b, op.pc, depth + 1));
            emit_value(self, op, plan.entry, 0);
        }
        self.op(0x0b);
        Some(k + count)
    }
}

/// A range is a translation, never a cached value. Read and write
/// permissions have independent bounds and can refer to different pages.
#[derive(Default, Clone, Copy)]
pub(super) struct Windows {
    pub(super) read: Option<Window>,
    write: Option<Window>,
    pub(super) dynamic: u32,
    pub(super) tag_base: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    base: u8,
    low: i32,
    high: i64,
    ptr: u32,
}

impl Windows {
    fn fixed(self) -> u8 {
        u8::from(self.read.is_some()) + u8::from(self.write.is_some())
    }

    pub(super) fn locals(self) -> u8 {
        self.fixed() + 2 * self.dynamic.count_ones() as u8
    }

    fn row(self, a: Address, access: u8) -> Option<(u32, u32, u32)> {
        let bit = 1u32 << (Window::base(a)? + if access == WRITE { 16 } else { 0 });
        if self.dynamic & bit == 0 { return None; }
        let i = (self.dynamic & (bit - 1)).count_ones();
        let bias = ANCHOR + 2 + u32::from(self.fixed()) + 2 * i;
        Some((bias, bias + 1, self.tag_base + i))
    }

    pub(super) fn store(self, a: Address, w: Width, ins: Instruction) -> Option<(Window, u32)> {
        if updates(ins) { return None; }
        self.write?.offset(a, w)
    }

    fn pointers(self) -> core::ops::Range<u32> {
        let start = ANCHOR + 2;
        start..start + u32::from(self.locals())
    }

    /// Select the most reused invariant base per permission in a single
    /// pass. Even a partial register definition changes the base.
    pub(super) fn plan(plan: &Plan, first: u32) -> Self {
        let mut written = 0u16;
        let mut ranges = [[(0usize, i32::MAX, i64::MIN); 16]; 2];
        for op in &plan.operations {
            use Instruction::*;
            let ins = op.rule.instruction;
            match ins {
                Alu(crate::arch::x86::decode::Alu::Compare | crate::arch::x86::decode::Alu::Test, ..)
                | Jump(_) | Branch(..) | Nop | Mov(_, Operand::Memory(_), _)
                | Alu(_, _, Operand::Memory(_), _) | Set(_, Operand::Memory(_))
                | Shift(_, _, Operand::Memory(_), _) => {}
                Push(..) | PushFlags(_) => written |= 1 << 4,
                Pop(_, Operand::Register(r)) => written |= (1 << 4) | (1 << r.index),
                Exchange(_, Operand::Register(a), Operand::Register(b)) =>
                    written |= (1 << a.index) | (1 << b.index),
                Mov(_, Operand::Register(r), _) | Extend(_, _, _, r, _) | Lea(_, r, _)
                | Set(_, Operand::Register(r)) | Conditional(_, _, r, _)
                | Alu(_, _, Operand::Register(r), _) | Shift(_, _, Operand::Register(r), _) =>
                    written |= 1 << r.index,
                _ => return Self::default(),
            }
            let access = match memory_operand(ins) {
                Some((a, w)) => Some((0, a, w)),
                None => word_store(ins).filter(|_| !updates(ins)).map(|(w, a, _)| (1, a, w)),
            };
            if let Some((kind, a, w)) = access && let Some(base) = Window::base(a) {
                let (n, low, high) = &mut ranges[kind][base as usize];
                *n += 1;
                *low = (*low).min(a.displacement);
                *high = (*high).max(i64::from(a.displacement) + i64::from(w.bits() / 8));
            }
        }
        let cyclic = plan.has_backedge();
        let select = |kind: usize, ptr| ranges[kind].iter().copied().enumerate()
            .filter(|&(r, (n, lo, hi))|
                (n > 1 || cyclic && n == 1) && written & (1 << r) == 0 && hi - i64::from(lo) <= PAGE as i64)
            .max_by_key(|&(_, (n, ..))| n)
            .map(|(r, (_, low, high))| Window { base: r as u8, low, high, ptr });
        let read = select(0, first);
        let write = select(1, first + u32::from(read.is_some()));
        let mut dynamic = 0;
        for (i, &(n, _, _)) in ranges.iter().flatten().enumerate() {
            if written & (1 << (i % 16)) != 0 && n >= 2 && cyclic {
                dynamic |= 1 << i;
            }
        }
        Self { read, write, dynamic, tag_base: 0 }
    }
}

impl Window {
    fn base(a: Address) -> Option<u8> {
        if a.rip || a.narrow || a.segment != crate::arch::x86::decode::Segment::Flat || a.index.is_some() {
            return None;
        }
        a.base
    }

    pub(super) fn offset(self, a: Address, w: Width) -> Option<(Self, u32)> {
        let end = i64::from(a.displacement) + i64::from(w.bits() / 8);
        (Some(self.base) == Self::base(a) && a.displacement >= self.low && end <= self.high)
            .then(|| (self, (a.displacement - self.low) as u32))
    }

    pub(super) fn begin(self, b: &mut Bytes, offset: u32, w: Width, lookup: u64) {
        b.0.extend([0x02, 0x40, 0x02, 0x40]);
        self.pointer(b, READ, lookup);
        b.local(self.ptr);
        b.load_at(w, offset);
    }

    fn pointer(self, b: &mut Bytes, access: u8, lookup: u64) {
        b.local(self.ptr);
        b.0.extend([0x45, 0x04, 0x40]);
        b.local(REGS + u32::from(self.base));
        if self.low != 0 {
            b.i64(self.low as i64 as u64);
            b.op(0x7c);
        }
        b.set(LOADED);
        b.pointer(lookup, (self.high - i64::from(self.low)) as i32, access, (access == READ).then_some(2));
        b.set(self.ptr);
        b.op(0x0b);
        if access == WRITE { b.local(self.ptr); }
    }
}
