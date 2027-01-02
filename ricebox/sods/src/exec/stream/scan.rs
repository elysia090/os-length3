//! A single-successor lap with a memory cursor. On a run of equal
//! bytes every comparison and address is invariant except the cursor
//! bound. Prove one lap with no visible effects, then commit its powers.
use crate::{
    arch::x86::Cpu,
    support::inline_storage::InlineBuf,
    mem::{Memory, PAGE, READ, WRITE, pages::{PageWalk, Paged}},
    jit::region::{Plan, Target},
    arch::x86::decode::{Address, Alu, Instruction as I, Operand, Register, Segment, Width},
};
use Operand::{Immediate, Memory as Mem, Register as Reg};
use Width::{Byte, Dword, Qword};

pub(crate) struct Scan {
    order: Box<[u16]>,
    cursor: usize,
}

impl Scan {
    pub(super) fn cost(&self) -> u32 { self.order.len() as u32 }

    pub(super) fn at(plan: &Plan, tail: usize) -> Option<Self> {
        let ops = &plan.operations;
        let Target::Inside(mut at) = ops[tail].taken else { return None };
        if ops.get(at as usize)?.pc >= ops[tail].pc { return None; }
        let mut order = InlineBuf::<u16, 32>::default();
        let mut loads = [None; 16];
        let mut cursor = None;
        loop {
            let i = at as usize;
            if order.len() >= ops.len().min(64) { return None; }
            let op = ops.get(i)?;
            order.push(i.try_into().ok()?);
            if i == tail { break; }
            match op.rule.instruction {
                I::Mov(Qword, Reg(r), Mem(_)) => loads[r.index as usize] = Some(i),
                I::Extend(Dword | Qword, Byte, false, _, Mem(a))
                    if a.index.is_none() && a.displacement == 0 && !a.rip && !a.narrow && a.segment == Segment::Flat => {
                    if cursor.is_some() { return None; }
                    cursor = Some(loads[a.base? as usize]?);
                }
                I::Mov(Qword, Mem(_), Reg(_)) | I::Lea(Dword | Qword, ..)
                | I::Exchange(Dword | Qword, Reg(_), Reg(_))
                | I::Alu(Alu::Compare, ..) | I::Alu(Alu::Inc | Alu::Dec, _, Mem(_), Immediate(1))
                | I::Call(_) | I::Indirect(false, _) | I::Return(0) | I::Jump(_) | I::Branch(..) | I::Nop => {}
                _ => return None,
            }
            at = match (op.taken, op.fallthrough) {
                (Target::Inside(j), Target::Outside(_)) | (Target::Outside(_), Target::Inside(j)) => j,
                (Target::Inside(j), Target::Inside(k)) if j == k => j,
                _ => return None,
            };
        }
        Some(Self { cursor: cursor?, order: order.as_slice().into() })
    }
}

// All locations are physical. Distinct virtual addresses may alias.
// Reads can overlap each other but never a changing cell.
struct Footprint {
    reads: InlineBuf<(usize, usize), 8>,
    writes: InlineBuf<(usize, usize, u64, u64), 4>,
}

fn mapping(ram: &Ram, va: u64, n: usize, access: u8) -> Option<usize> {
    let offset = va as usize % PAGE;
    if n > PAGE - offset { return None; }
    Some(ram.plain_page(va, access)? * PAGE + offset)
}

type Ram = Paged<dyn PageWalk>;

impl Footprint {
    fn read(&mut self, ram: &Ram, va: u64, w: Width) -> Option<u64> {
        let n = 1 << w as usize;
        let at = mapping(ram, va, n, READ)?;
        self.reads.push((at, n));
        Some(load(ram, at, n))
    }

    fn stage(&mut self, ram: &Ram, va: u64, w: Width, step: u64) -> Option<u64> {
        let n = 1 << w as usize;
        let at = mapping(ram, va, n, READ)?;
        if mapping(ram, va, n, WRITE)? != at { return None; }
        let value = load(ram, at, n);
        self.writes.push((at, n, value, step));
        Some(value)
    }

    fn commit(self, ram: &mut Ram, count: u64) -> Option<()> {
        for (i, &(at, n, ..)) in self.writes.iter().enumerate() {
            let overlaps = |p, len| at < p + len && p < at + n;
            if self.reads.iter().any(|&(p, len)| overlaps(p, len))
                || self.writes[..i].iter().any(|&(p, len, ..)| overlaps(p, len)) { return None; }
        }
        for &(at, n, value, step) in self.writes.iter() {
            ram.put(at, &value.wrapping_add(count.wrapping_mul(step)).to_le_bytes()[..n]);
        }
        Some(())
    }
}

fn load(ram: &Ram, at: usize, n: usize) -> u64 {
    let i = at % PAGE;
    crate::mem::load_word(&ram.pages.data(at / PAGE)[i..i+n])
}

fn equal_prefix(bytes: &[u8]) -> usize {
    let repeated = [bytes[0]; 8];
    let mut i = 0;
    while i + 8 <= bytes.len() && bytes[i..i+8] == repeated { i += 8; }
    while i < bytes.len() && bytes[i] == bytes[0] { i += 1; }
    i
}

// A register is constant or increases by one per lap. A value used
// before its first definition must be identical on the next turn.
struct Trial {
    cpu: Cpu,
    defined: u16,
    inputs: u16,
    moving: u16,
    cells: Footprint,
}

impl Trial {
    fn use_reg(&mut self, i: u8) -> bool {
        let bit = 1 << i;
        self.inputs |= bit & !self.defined;
        self.moving & bit != 0
    }

    fn write(&mut self, r: Register, w: Width, value: u64, moving: bool) {
        self.cpu.write(r, w, value);
        self.defined |= 1 << r.index;
        self.moving = (self.moving & !(1 << r.index)) | (u16::from(moving) << r.index);
    }

    fn fixed(&mut self, a: Address, next: u64) -> Option<u64> {
        for i in [a.base, a.index].into_iter().flatten() {
            if self.use_reg(i) { return None; }
        }
        Some(self.cpu.address_with_stack(a, next, None))
    }

    fn value(&mut self, ram: &Ram, src: Operand, w: Width, next: u64) -> Option<u64> {
        match src {
            Immediate(v) => Some(v),
            Reg(r) if !self.use_reg(r.index) => Some(self.cpu.read(r, w)),
            Mem(a) => {
                let at = self.fixed(a, next)?;
                self.cells.read(ram, at, w)
            }
            _ => None,
        }
    }
}

impl Scan {
    pub(super) fn apply(&self, plan: &Plan, cpu: &mut Cpu, memory: &Memory, left: u32) -> Option<(u32, u64, u64)> {
        let mut count = u64::from(left / self.cost());
        if count < 2 || cpu.flags & ((1 << 8) | (1 << 18)) != 0 { return None; }
        let mut ram = memory.word_pages()?.0.try_borrow_mut().ok()?;
        let mut t = Trial {
            cpu: cpu.clone(), inputs: 0, defined: 0, moving: 0,
            cells: Footprint { reads: Default::default(), writes: Default::default() },
        };
        let mut cursor = None;
        let mut advanced = false;
        let mut flags = None;
        for (pos, &id) in self.order.iter().enumerate() {
            let op = &plan.operations[id as usize];
            let next = op.pc.wrapping_add(u64::from(op.rule.length));
            let to = plan.operations[self.order[(pos+1) % self.order.len()] as usize].pc;
            let actual = match op.rule.instruction {
                I::Mov(Qword, Reg(r), Mem(a)) => {
                    let va = t.fixed(a, next)?;
                    let moving = id as usize == self.cursor;
                    let value = if moving {
                        let v = t.cells.stage(&ram, va, Qword, 1)?;
                        cursor = Some((va, v));
                        v
                    } else { t.cells.read(&ram, va, Qword)? };
                    t.write(r, Qword, value, moving);
                    next
                }
                I::Mov(Qword, Mem(a), Reg(r)) => {
                    let (slot, v) = cursor?;
                    if advanced || t.fixed(a, next)? != slot || !t.use_reg(r.index)
                        || t.cpu.read(r, Qword) != v.checked_add(1)? { return None; }
                    advanced = true;
                    next
                }
                I::Lea(w, r, mut a) => {
                    a.segment = Segment::Flat;
                    let moving = a.base.is_some_and(|i| t.use_reg(i));
                    if a.index.is_some_and(|i| t.use_reg(i)) || (moving && (w != Qword || a.narrow || a.rip)) {
                        return None;
                    }
                    let v = t.cpu.address_with_stack(a, next, None);
                    t.write(r, w, v, moving);
                    next
                }
                I::Extend(w, Byte, false, r, Mem(a)) => {
                    let va = cursor?.1;
                    if !t.use_reg(a.base?) || t.cpu.address_with_stack(a, next, None) != va { return None; }
                    let at = mapping(&ram, va, 1, READ)?;
                    let n = (PAGE - at % PAGE).min(count as usize);
                    let bytes = &ram.pages.data(at / PAGE)[at % PAGE..][..n];
                    count = equal_prefix(bytes) as u64;
                    if count < 2 { return None; }
                    t.cells.reads.push((at, count as usize));
                    t.write(r, w, u64::from(bytes[0]), false);
                    next
                }
                I::Exchange(w, Reg(r), Reg(s)) => {
                    if t.use_reg(r.index) || t.use_reg(s.index) { return None; }
                    let (x, y) = (t.cpu.read(r, w), t.cpu.read(s, w));
                    t.write(r, w, y, false);
                    t.write(s, w, x, false);
                    next
                }
                I::Alu(kind @ (Alu::Inc | Alu::Dec), w, Mem(a), Immediate(1)) => {
                    let va = t.fixed(a, next)?;
                    t.cells.stage(&ram, va, w, if kind == Alu::Inc { 1 } else { u64::MAX })?;
                    flags = None;
                    next
                }
                I::Alu(Alu::Compare, w, x, y) => {
                    let b = t.value(&ram, y, w, next)?;
                    if let Reg(r) = x && t.use_reg(r.index) {
                        let v = t.cpu.read(r, w);
                        if w != Qword || v >= b { return None; }
                        count = count.min(b - v);
                        flags = Some(true); // only the unsigned order is constant
                    } else {
                        let a = t.value(&ram, x, w, next)?;
                        t.cpu.arithmetic(Alu::Compare, w, a, b);
                        flags = Some(false);
                    }
                    next
                }
                I::Branch(cc, delta) => {
                    let taken = if flags? {
                        if !matches!(cc, 2 | 3) { return None; }
                        cc == 2
                    } else { t.cpu.condition(cc) };
                    if taken { next.wrapping_add_signed(delta) } else { next }
                }
                I::Call(delta) => {
                    if t.use_reg(4) { return None; }
                    let sp = t.cpu.registers[4].wrapping_sub(8);
                    mapping(&ram, sp, 8, WRITE)?;
                    if t.cells.read(&ram, sp, Qword)? != next { return None; }
                    t.cpu.registers[4] = sp;
                    next.wrapping_add_signed(delta)
                }
                I::Return(0) => {
                    if t.use_reg(4) { return None; }
                    let sp = t.cpu.registers[4];
                    t.cpu.registers[4] = sp.wrapping_add(8);
                    t.cells.read(&ram, sp, Qword)?
                }
                I::Indirect(false, src) => t.value(&ram, src, Qword, next)?,
                I::Jump(delta) => next.wrapping_add_signed(delta),
                I::Nop => next,
                _ => return None,
            };
            if actual != to { return None; }
        }
        if !advanced || flags != Some(false) || count < 2 || cursor?.1.checked_add(count).is_none() {
            return None;
        }
        for (i, v) in t.cpu.registers.iter_mut().enumerate() {
            let moving = t.moving & (1 << i) != 0;
            if t.inputs & (1 << i) != 0 && (moving || *v != cpu.registers[i]) { return None; }
            if moving { *v = v.wrapping_add(count-1); }
        }
        t.cells.commit(&mut ram, count)?;
        cpu.registers = t.cpu.registers;
        cpu.flags = t.cpu.flags;
        let pc = |i| plan.operations[self.order[i] as usize].pc;
        Some((count as u32 * self.cost(), pc(self.order.len()-1), pc(0)))
    }
}
