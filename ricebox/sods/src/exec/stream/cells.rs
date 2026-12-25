//! A lap whose memory operands name fixed cells. Each cell lies at a
//! constant offset from an origin that no lap changes: a register the lap
//! never writes, the stack pointer where the lap's calls, returns, pushes
//! and pops have moved it, a word read from a cell the lap never writes,
//! or the instruction itself. The lap then acts on its registers and these
//! cells, and every other byte keeps its value (`Execution.cells_frame`).
//! Renamed into registers the lap does not use, it is a register lap, so
//! the polynomial tape proves and advances it; the cells are read once
//! before and written once after (`Execution.cells_run`). Laps whose arms
//! repeat with a period are composed into one lap of that many laps
//! (`Execution.composed_run`).
use crate::arch::x86::{
    AF, Cpu, PF,
    decode::{Address, Instruction, Operand, Register, Segment, Width},
};
use crate::ir::{Op, writes_destination};
use crate::jit::region::{Plan, Target::Inside};
use crate::mem::index::SpanIndex;
use crate::solver::polynomial::{Polynomial, Step, normalize};

const LIMIT: usize = 8;
const STEPS: usize = 160;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Start(u8),
    Loaded(u8),
    Fixed,
}

#[derive(Clone, Copy)]
struct Cell {
    origin: Origin,
    segment: Segment,
    offset: u64,
    width: Width,
    written: bool,
    // A return address: only calls write it and only returns read it.
    constant: bool,
}

impl Cell {
    fn bytes(self) -> u64 { u64::from(self.width.bits() / 8) }
}

/// One instruction on the lap's path and the address the path goes to next.
#[derive(Clone, Copy)]
struct Visit {
    pc: u64,
    next: u64,
    successor: u64,
    instruction: Instruction,
    // Whether a conditional move's condition holds on this path.
    held: Option<bool>,
}

pub(crate) struct Cells {
    tape: Polynomial,
    cells: Box<[Cell]>,
    spare: Box<[u8]>,
    slice: Box<[Slice]>,
    // The addresses of the lap's operations up to the last in the slice.
    head: Box<[u64]>,
    // Each step's address and the stack pointer's offset after it, when
    // the lap moves the stack pointer.
    stack: Box<[(u64, i64)]>,
    // Each call: its cell, its step and the address it stores.
    calls: Box<[(u8, u32, u64)]>,
    // An indirect transfer's operand, a cell or (above the cells) a
    // register no lap writes, and the target the lap went to.
    targets: Box<[(u8, u64)]>,
    operands: u16,
}

/// An operation of the lap's straight head whose inputs no lap changes.
/// It computes the same word in every lap, so it runs once before the
/// skip and the lap reads its result as a constant (`Execution.slice_run`).
#[derive(Clone, Copy)]
struct Slice {
    ordinal: u32,
    work: Work,
    next: u64,
    targets: u16,
}

/// What one step of the lap computes: an operation, or a division, which
/// only a slice holds, since the tape has no division.
#[derive(Clone, Copy)]
enum Work {
    Op(Op),
    Divide(bool, Width, Operand),
}

const RAX_RDX: u16 = 1 | 1 << 2;

impl Work {
    fn op(self) -> Op { match self { Self::Op(op) => op, Self::Divide(..) => Op::Nop } }
    fn targets(self) -> u16 {
        match self { Self::Op(op) => destinations(op) as u16, Self::Divide(..) => RAX_RDX }
    }
    fn sources(self) -> Option<u16> {
        match self {
            Self::Op(op) => sources(op),
            Self::Divide(_, Width::Qword | Width::Dword, v) => Some(RAX_RDX | from(v)),
            Self::Divide(..) => None,
        }
    }
    fn registers(self) -> u16 {
        match self { Self::Op(op) => op.registers(), Self::Divide(_, _, v) => RAX_RDX | from(v) }
    }
    // A division leaves the flags as they were.
    fn read_flags(self) -> u64 { self.op().read_flags() }
    fn written_flags(self) -> u64 { self.op().written_arithmetic_flags() }
    fn branch(self) -> bool { matches!(self, Self::Op(Op::Branch { .. } | Op::Jump(_))) }

    /// Run it; a division that would fault has no result.
    fn run(self, cpu: &mut Cpu, next: u64) -> Option<()> {
        match self {
            Self::Op(op) => { op.apply_with(cpu, next, 0); }
            Self::Divide(signed, w, v) => {
                let b = match v { Operand::Register(r) => cpu.read(r, w), Operand::Immediate(i) => i, Operand::Memory(_) => return None };
                let (low, high) = Cpu::divide(signed, w, cpu.registers[0], cpu.registers[2], b)?;
                cpu.write(Register { index: 0, high: false }, w, low);
                cpu.write(Register { index: 2, high: false }, w, high);
            }
        }
        Some(())
    }
}

fn from(v: Operand) -> u16 {
    match v {
        Operand::Register(r) if r.index < 16 => 1 << r.index,
        Operand::Register(_) | Operand::Immediate(_) => 0,
        Operand::Memory(a) => a.base.map_or(0, |b| 1 << b) | a.index.map_or(0, |x| 1 << x),
    }
}

/// The registers an operation reads to compute its result.
fn sources(op: Op) -> Option<u16> {
    let bit = |r: Register| 1u16 << r.index;
    let address = |a: Address| a.base.map_or(0, |b| 1 << b) | a.index.map_or(0, |x| 1 << x);
    let full = |w| matches!(w, Width::Qword | Width::Dword);
    Some(match op {
        // A register less itself is zero whatever it held.
        Op::Arithmetic(crate::arch::x86::decode::Alu::Xor | crate::arch::x86::decode::Alu::Sub, w, r, Operand::Register(v))
            if full(w) && v == r => 0,
        Op::Move(w, _, v) | Op::PopCount(w, _, v) if full(w) => from(v),
        Op::Extend { width, src, .. } if full(width) => from(src),
        Op::Product(w, _, a, b) if full(w) => from(a) | from(b),
        Op::Address(w, _, a) if full(w) => address(a),
        Op::Arithmetic(_, w, r, v) | Op::BitScan(_, w, r, v) if full(w) => bit(r) | from(v),
        Op::Shift(_, w, r, _) | Op::ByteSwap(w, r) if full(w) => bit(r),
        _ => return None,
    })
}

/// The invariant slice of a renamed lap: operations before its first
/// branch whose inputs no lap writes, or the slice wrote before. Every
/// writer of a slice register is in the slice; nothing reads it before
/// its first writer, and only the slice reads it before its last. The
/// flags the slice writes are replaced before any reader.
fn slice(lap: &[Visit], works: &[Work]) -> Vec<Slice> {
    let written = works.iter().fold(0u16, |m, w| m | w.targets());
    let mut writers = [0u8; 16];
    for w in works {
        for (r, n) in writers.iter_mut().enumerate() { *n += (w.targets() >> r & 1) as u8; }
    }
    let head = works.iter().position(|w| w.branch()).unwrap_or(works.len());
    let mut banned = 0u64;
    loop {
        let (mut defined, mut read, mut exposed, mut found) = (0u16, 0u16, 0u16, Vec::<Slice>::new());
        for (k, &work) in works[..head].iter().enumerate() {
            let targets = work.targets();
            let inputs = work.sources();
            // Each target is either new to the slice and unread so far, or
            // the slice's own and read by nothing else since.
            let fresh = (0..16).filter(|r| targets >> r & 1 != 0).all(|r| {
                let bit = 1u16 << r;
                if defined & bit != 0 { exposed & bit == 0 } else { read & bit == 0 }
            });
            let taken = banned & 1 << k == 0 && targets != 0 && targets & 1 << 4 == 0
                && work.read_flags() == 0 && fresh
                && inputs.is_some_and(|i| i & written & !defined == 0);
            if taken {
                defined |= targets;
                found.push(Slice { ordinal: k as u32, work, next: lap[k].next, targets });
            } else {
                exposed |= work.registers() & !targets | inputs.unwrap_or(u16::MAX);
            }
            read |= inputs.unwrap_or(u16::MAX) | work.registers() & !targets;
        }
        // A register with a writer outside the slice is not invariant.
        let partial = found.iter().find(|s| (0..16).filter(|r| s.targets >> r & 1 != 0).any(|r| {
            found.iter().filter(|t| t.targets >> r & 1 != 0).count() != usize::from(writers[r])
        }));
        // Each flag the slice writes is written again outside the slice
        // before anything reads it.
        let late = found.iter().find(|s| {
            let mut flags = s.work.written_flags();
            for (j, &w) in works.iter().enumerate().skip(s.ordinal as usize + 1) {
                if flags == 0 { break; }
                if w.read_flags() & flags != 0 || w.branch() { return true; }
                if !found.iter().any(|t| t.ordinal as usize == j) { flags &= !w.written_flags(); }
            }
            flags != 0
        });
        match partial.or(late) {
            Some(s) => banned |= 1 << s.ordinal,
            None => return found,
        }
    }
}

/// The cells of one lap, found in lap order. `spare` names the register
/// that stands for each cell; without it a placeholder above the
/// sixteen general registers does.
struct Rename<'a> {
    cells: Vec<Cell>,
    origin: [Option<Origin>; 16],
    // A register that holds the stack pointer of the lap's start plus this.
    shift: [i64; 16],
    // The origin a pushed register had, while its cell keeps that word.
    saved: [Option<(Origin, i64)>; LIMIT],
    written: u32,
    bases: u16,
    last: u8,
    delta: i64,
    stack: Vec<i64>,
    calls: Vec<(u8, u32, u64)>,
    targets: Vec<(u8, u64)>,
    // Operations on a byte cell, whose parity and adjust flags differ.
    tops: Vec<u32>,
    // Each division and its divisor, renamed.
    divides: Vec<(u32, Work)>,
    // Each conditional move: its condition and whether it held.
    guards: Vec<(u32, u8, bool)>,
    // The return address each cell holds now.
    holds: [Option<u64>; LIMIT],
    spare: &'a [u8],
}

impl Rename<'_> {
    fn new(spare: &[u8]) -> Rename<'_> {
        Rename {
            cells: Vec::new(), origin: std::array::from_fn(|r| Some(Origin::Start(r as u8))), shift: [0; 16],
            saved: [None; LIMIT], written: 0, bases: 0,
            last: 0, delta: 0, stack: Vec::new(), calls: Vec::new(), targets: Vec::new(), tops: Vec::new(), divides: Vec::new(), guards: Vec::new(), holds: [None; LIMIT], spare,
        }
    }

    fn cell(&mut self, a: Address, width: Width, next: u64, write: bool, constant: bool) -> Option<Register> {
        if a.index.is_some() || a.narrow { return None; }
        let displacement = a.displacement as i64 as u64;
        let (origin, offset) = match (a.rip, a.base) {
            (true, _) => (Origin::Fixed, next.wrapping_add(displacement)),
            (false, None) => (Origin::Fixed, displacement),
            (false, Some(b)) => {
                self.bases |= 1 << b;
                let moved = if b == 4 { self.delta } else { self.shift[usize::from(b)] } as u64;
                (self.origin[usize::from(b)]?, displacement.wrapping_add(moved))
            }
        };
        let new = Cell { origin, segment: a.segment, offset, width, written: write, constant };
        let span = |c: &Cell| { let s = i128::from(c.offset as i64); (s, s + i128::from(c.bytes())) };
        let (lo, hi) = span(&new);
        let k = match self.cells.iter().position(|c| c.origin == origin && c.segment == a.segment
            && { let (l, h) = span(c); l < hi && lo < h })
        {
            Some(k) if self.cells[k].offset == offset && self.cells[k].width == width
                && self.cells[k].constant == constant => k,
            Some(_) => return None,
            None if self.cells.len() < LIMIT => { self.cells.push(new); self.cells.len() - 1 }
            None => return None,
        };
        self.cells[k].written |= write;
        if write { self.saved[k] = None; }
        self.last = k as u8;
        let index = self.spare.get(k).copied().unwrap_or(16 + k as u8);
        Some(Register { index, high: false })
    }

    fn top(&mut self, write: bool, constant: bool) -> Option<Register> {
        let a = Address { base: Some(4), index: None, scale: 0, displacement: 0, rip: false, segment: Segment::Flat, narrow: false };
        self.cell(a, Width::Qword, 0, write, constant)
    }

    /// The meaning of one visit on registers and cells.
    fn rename(&mut self, ordinal: u32, v: Visit) -> Option<Op> {
        use Instruction::*;
        use Operand::{Immediate, Memory, Register as Reg};
        let (next, i) = (v.next, v.instruction);
        let mut loaded = None;
        let mut aliased = None;
        let mut divided = 0;
        let op = match i {
            Divide(signed, w @ (Width::Qword | Width::Dword), src @ (Reg(Register { high: false, .. }) | Memory(_))) => {
                let src = match src {
                    Memory(a) => Reg(self.cell(a, w, next, false, false)?),
                    src => src,
                };
                self.divides.push((ordinal, Work::Divide(signed, w, src)));
                divided = u32::from(RAX_RDX);
                Op::Nop
            }
            // An indirect transfer through a word no lap changes always
            // goes where it went in this lap.
            Indirect(call, target @ (Memory(_) | Reg(Register { index: 0..=3 | 5..=15, high: false }))) => {
                let guard = match target {
                    Memory(a) => { self.cell(a, Width::Qword, next, false, false)?; self.last }
                    Reg(r) => LIMIT as u8 + r.index,
                    Immediate(_) => return None,
                };
                self.targets.push((guard, v.successor));
                if call {
                    self.delta -= 8;
                    self.top(true, true)?;
                    self.calls.push((self.last, ordinal, v.next));
                    self.holds[usize::from(self.last)] = Some(v.next);
                }
                Op::Branch { cc: None, displacement: v.successor.wrapping_sub(v.next) as i64 }
            }
            Call(d) => {
                if v.next.wrapping_add_signed(d) != v.successor { return None; }
                self.delta -= 8;
                self.top(true, true)?;
                self.calls.push((self.last, ordinal, v.next));
                self.holds[usize::from(self.last)] = Some(v.next);
                Op::Branch { cc: None, displacement: d }
            }
            Return(0) => {
                self.top(false, true)?;
                if self.holds[usize::from(self.last)] != Some(v.successor) { return None; }
                self.delta += 8;
                Op::Branch { cc: None, displacement: v.successor.wrapping_sub(v.next) as i64 }
            }
            Push(Width::Qword, src @ (Reg(Register { index: 0..=3 | 5..=15, high: false }) | Immediate(_))) => {
                self.delta -= 8;
                let cell = self.top(true, false)?;
                if let Reg(r) = src {
                    let r = usize::from(r.index);
                    self.saved[usize::from(self.last)] = self.origin[r].map(|o| (o, self.shift[r]));
                }
                Op::Move(Width::Qword, cell, src)
            }
            Pop(Width::Qword, Reg(r @ Register { index: 0..=3 | 5..=15, high: false })) => {
                let cell = self.top(false, false)?;
                self.delta += 8;
                loaded = Some((r.index, self.last));
                Op::Move(Width::Qword, r, Reg(cell))
            }
            // The frame pointer becomes the stack pointer, then is popped.
            Leave(Width::Qword) => {
                let (Some(Origin::Start(4)), shift) = (self.origin[5], self.shift[5]) else { return None };
                self.delta = shift;
                let cell = self.top(false, false)?;
                self.delta += 8;
                loaded = Some((5, self.last));
                Op::Move(Width::Qword, Register { index: 5, high: false }, Reg(cell))
            }
            // A copy of the stack pointer is its address in the tape, where
            // the stack pointer never moves.
            Mov(Width::Qword, Reg(r @ Register { index: 0..=3 | 5..=15, high: false }), Reg(Register { index: 4, high: false })) => {
                let a = Address { base: Some(4), index: None, scale: 0, displacement: i32::try_from(self.delta).ok()?, rip: false, segment: Segment::Flat, narrow: false };
                aliased = Some((r.index, self.delta));
                Op::Address(Width::Qword, r, a)
            }
            _ => {
                use crate::arch::x86::decode::Alu as A;
                // A byte cell lives in the top byte of its register. There
                // a word's carry, overflow, sign and zero are the byte's.
                let top = matches!(i, Alu(A::Add | A::Sub | A::Compare | A::And | A::Or | A::Xor | A::Test,
                    Width::Byte, Memory(_), Immediate(_)) | Mov(Width::Byte, Memory(_), Immediate(_)));
                let mut cell = |a, w, write| {
                    if w == Width::Byte && !top { return None; }
                    self.cell(a, w, next, write, false).map(Reg)
                };
                let i = match i {
                    Alu(op, Width::Byte, Memory(a), Immediate(m)) if top =>
                        Alu(op, Width::Qword, cell(a, Width::Byte, writes_destination(op))?, Immediate((m & 0xff) << 56)),
                    Mov(Width::Byte, Memory(a), Immediate(m)) if top =>
                        Mov(Width::Qword, cell(a, Width::Byte, true)?, Immediate((m & 0xff) << 56)),
                    Mov(w, Memory(a), src @ (Reg(_) | Immediate(_))) => Mov(w, cell(a, w, true)?, src),
                    Mov(w, Reg(r), Memory(a)) => {
                        let c = cell(a, w, false)?;
                        if w == Width::Qword && !r.high { loaded = Some((r.index, 0)); }
                        Mov(w, Reg(r), c)
                    }
                    Alu(op, w, Memory(a), src) => Alu(op, w, cell(a, w, writes_destination(op))?, src),
                    Alu(op, w, Reg(r), Memory(a)) => Alu(op, w, Reg(r), cell(a, w, false)?),
                    Multiply(w, r, Memory(a), b) => Multiply(w, r, cell(a, w, false)?, b),
                    Multiply(w, r, a, Memory(b)) => Multiply(w, r, a, cell(b, w, false)?),
                    Extend(width, from, signed, dst, Memory(a)) => Extend(width, from, signed, dst, cell(a, from, false)?),
                    Conditional(cc, w, r, Memory(a)) => Conditional(cc, w, r, cell(a, w, false)?),
                    // Below the sign bit a byte's test sets every flag as
                    // the same test of its doubleword does.
                    Alu(crate::arch::x86::decode::Alu::Test, Width::Byte, Reg(r @ Register { high: false, .. }), Immediate(m))
                        if m < 0x80 && r.index < 16 => Alu(crate::arch::x86::decode::Alu::Test, Width::Dword, Reg(r), Immediate(m)),
                    i => i,
                };
                if let Some((r, _)) = loaded { loaded = Some((r, self.last)); }
                if top && matches!(i, Alu(..)) { self.tops.push(ordinal); }
                // A conditional move resolved on this path is a move, or
                // nothing but the zero extension a doubleword move makes.
                let i = match (i, v.held) {
                    (Conditional(cc, w, r, src), Some(held)) => {
                        self.guards.push((ordinal, cc, held));
                        match (held, w) {
                            (true, _) => Mov(w, Reg(r), src),
                            (false, Width::Dword) => Mov(w, Reg(r), Reg(r)),
                            (false, _) => Nop,
                        }
                    }
                    (Conditional(..), None) => return None,
                    (i, _) => i,
                };
                let op = Op::lower(i)?;
                // The stack pointer's own word is right only where the
                // lap has not moved it.
                if registers(i) & 1 << 4 != 0 && self.delta != 0 || destinations(op) & 1 << 4 != 0 { return None; }
                op
            }
        };
        let written = destinations(op) | divided;
        self.written |= written;
        for r in 0..16 {
            if written & (1 << r) != 0 { (self.origin[r], self.shift[r]) = (None, 0); }
        }
        // A whole word read from a cell can locate another cell; a word
        // pushed and popped back keeps the origin it had.
        if let Some((r, k)) = loaded {
            let r = usize::from(r);
            (self.origin[r], self.shift[r]) = match self.saved[usize::from(k)] {
                Some((o, shift)) => (Some(o), shift),
                None => (Some(Origin::Loaded(k)), 0),
            };
        }
        if let Some((r, delta)) = aliased { (self.origin[usize::from(r)], self.shift[usize::from(r)]) = (Some(Origin::Start(4)), delta); }
        self.stack.push(self.delta);
        Some(op)
    }

    /// Every origin outlives the lap, which leaves the stack where it was.
    fn check(&self) -> bool {
        let fixed = |&(g, _): &(u8, u64)| match self.cells.get(usize::from(g)) {
            Some(c) => !c.written,
            None => self.written & 1 << (g - LIMIT as u8) == 0,
        };
        self.delta == 0 && self.targets.iter().all(fixed) && self.cells.iter().all(|c| match c.origin {
            // A register written in the lap must end it holding its own
            // start again, as a pop of its pushed word leaves it.
            Origin::Start(r) => r == 4 || self.origin[usize::from(r)] == Some(Origin::Start(r)) && self.shift[usize::from(r)] == 0,
            Origin::Loaded(k) => !self.cells[usize::from(k)].written,
            Origin::Fixed => true,
        })
    }
}

/// The registers an instruction names, in any operand or address.
/// A placeholder for a cell names none.
fn registers(i: Instruction) -> u16 {
    use Instruction::*;
    let bit = |r: Register| if r.index < 16 { 1u16 << r.index } else { 0 };
    let operand = |o: Operand| match o {
        Operand::Register(r) => bit(r),
        Operand::Memory(a) => a.base.map_or(0, |b| 1 << b) | a.index.map_or(0, |x| 1 << x),
        Operand::Immediate(_) => 0,
    };
    match i {
        Mov(_, a, b) | Alu(_, _, a, b) => operand(a) | operand(b),
        Multiply(_, r, a, b) => bit(r) | operand(a) | operand(b),
        Extend(_, _, _, r, a) | Conditional(_, _, r, a) => bit(r) | operand(a),
        Push(_, a) | Pop(_, a) => operand(a),
        Call(_) | Return(_) => 0,
        Indirect(_, a) => operand(a),
        Leave(_) => 1 << 5,
        Divide(_, _, a) => RAX_RDX | operand(a),
        i => Op::lower(i).map_or(u16::MAX, Op::registers),
    }
}

/// The registers an operation writes, placeholders included.
fn destinations(op: Op) -> u32 {
    let bit = |r: Register| 1u32 << r.index;
    match op {
        Op::Move(_, r, _) | Op::Address(_, r, _) | Op::Product(_, r, ..) | Op::Extend { dst: r, .. }
        | Op::Shift(_, _, r, _) | Op::ByteSwap(_, r) | Op::Select(_, _, r, _) | Op::Set(_, r)
        | Op::BitScan(_, _, r, _) | Op::PopCount(_, r, _) => bit(r),
        Op::Arithmetic(op, _, r, _) if writes_destination(op) => bit(r),
        Op::Exchange(_, a, b) => bit(a) | bit(b),
        _ => 0,
    }
}

/// `laps` laps of the plan's loop from its head, each ended by the latch
/// at `tail`. `taken` steers every other conditional branch.
fn walk(plan: &Plan, tail: usize, laps: usize, mut taken: impl FnMut(usize) -> Option<bool>) -> Option<Vec<Visit>> {
    let Inside(head) = plan.operations.get(tail)?.taken else { return None };
    let (mut at, mut path, mut seen) = (head as usize, Vec::<Visit>::new(), 0);
    loop {
        let op = plan.operations.get(at)?;
        if path.len() >= STEPS || op.rule.length == 0 { return None; }
        if let Some(last) = path.last_mut() { last.successor = op.pc; }
        let next = op.pc + u64::from(op.rule.length);
        let held = match op.rule.instruction {
            Instruction::Conditional(..) => Some(taken(at)?),
            _ => None,
        };
        path.push(Visit { pc: op.pc, next, successor: 0, instruction: op.rule.instruction, held });
        if at == tail {
            seen += 1;
            if seen == laps {
                path.last_mut()?.successor = plan.operations[head as usize].pc;
                return Some(path);
            }
        }
        let edge = match op.rule.instruction {
            Instruction::Branch(..) if at != tail => if taken(at)? { op.taken } else { op.fallthrough },
            _ => op.taken,
        };
        let Inside(j) = edge else { return None };
        at = j as usize;
    }
}

impl Cells {
    /// The long arm, or with `short` every forward branch taken; each
    /// conditional move held or not as `held` says.
    pub(crate) fn at(plan: &Plan, tail: usize, short: bool, held: bool) -> Option<Self> {
        let end = plan.operations.get(tail)?.pc;
        let (mut skipped, mut moves) = (false, false);
        let path = walk(plan, tail, 1, |i| {
            let op = &plan.operations[i];
            if let Instruction::Conditional(..) = op.rule.instruction {
                moves = true;
                return Some(held);
            }
            let Instruction::Branch(_, d) = op.rule.instruction else { return None };
            let target = (op.pc + u64::from(op.rule.length)).wrapping_add_signed(d);
            let skip = short && target > op.pc && target <= end;
            skipped |= skip;
            Some(skip)
        })?;
        if short && !skipped || !held && !moves { return None; }
        Self::build(&path, false)
    }

    fn build(lap: &[Visit], bare: bool) -> Option<Self> {
        let mut first = Rename::new(&[]);
        let mut used = 0u16;
        for (k, &v) in lap.iter().enumerate() {
            first.rename(k as u32, v)?;
            used |= registers(v.instruction);
        }
        used |= first.bases | 1 << 4;
        if !first.check() { return None; }
        let spare: Box<[u8]> = (0..16u8).filter(|r| used & (1 << r) == 0).take(first.cells.len()).collect();
        if spare.len() < first.cells.len() { return None; }
        let mut rename = Rename::new(&spare);
        let ops = lap.iter().enumerate().map(|(k, &v)| rename.rename(k as u32, v)).collect::<Option<Vec<_>>>()?;
        if !rename.check() { return None; }
        // Each byte operation's parity and adjust flags are replaced
        // before anything reads them, within the lap.
        let replaced = |k: u32| {
            for op in &ops[k as usize + 1..] {
                if op.read_flags() & (PF | AF) != 0 { return false; }
                if op.written_arithmetic_flags() & (PF | AF) == PF | AF { return true; }
            }
            false
        };
        if !rename.tops.iter().all(|&k| replaced(k)) { return None; }
        let mut works: Vec<Work> = ops.iter().map(|&op| Work::Op(op)).collect();
        for &(k, work) in &rename.divides { works[k as usize] = work; }
        let slice = if lap.len() <= 64 { self::slice(lap, &works) } else { Vec::new() };
        if !bare && rename.cells.is_empty() && slice.is_empty() { return None; }
        // The tape has no division: each must run once, in the slice.
        if !rename.divides.iter().all(|&(k, _)| slice.iter().any(|s| s.ordinal == k)) { return None; }
        let steps = lap.iter().zip(&ops).enumerate().map(|(k, (v, &op))| {
            let effect = if slice.iter().any(|s| s.ordinal as usize == k) { Op::Nop } else { normalize(op.instruction())? };
            let step = Step::new(k as u32, v.pc, (v.next - v.pc) as u8, effect);
            Some(match rename.guards.iter().find(|g| g.0 as usize == k) {
                Some(&(_, cc, held)) => step.guarded(cc, held),
                None => step,
            })
        }).collect::<Option<Vec<_>>>()?;
        let Rename { cells, stack, calls, targets, .. } = rename;
        let moved = stack.iter().any(|&d| d != 0);
        let head = slice.last().map_or(0, |s| s.ordinal as usize + 1);
        Some(Self {
            tape: Polynomial::ordinary(steps, true), cells: cells.into(), spare, slice: slice.into(),
            head: lap[..head].iter().map(|v| v.pc).collect(),
            stack: if moved { lap.iter().map(|v| v.pc).zip(stack).collect() } else { Box::default() },
            calls: calls.into(), targets: targets.into(),
            operands: used & !(1 << 4) | first.bases,
        })
    }

    pub(crate) fn operands(&self) -> u16 { self.operands }
    pub(crate) fn length(&self) -> u32 { self.tape.length }
    pub(crate) fn sliced(&self) -> bool { !self.slice.is_empty() }

    /// The slice operations before `end`, in lap order, without their flags.
    fn run_slice(&self, cpu: &mut Cpu, end: u32) -> Option<()> {
        let flags = cpu.flags;
        for s in self.slice.iter().take_while(|s| s.ordinal < end) {
            s.work.run(cpu, s.next)?;
        }
        cpu.flags = flags;
        Some(())
    }

    /// Each register the slice writes, put back to its word in `kept`.
    fn restore(&self, cpu: &mut Cpu, kept: &[u64; 16]) {
        let targets = self.slice.iter().fold(0u16, |m, s| m | s.targets);
        for r in (0..16).filter(|r| targets >> r & 1 != 0) { cpu.registers[r] = kept[r]; }
    }

    /// Bind each cell to its address, read it into its spare register,
    /// advance the register lap, then write the changed cells back. Any
    /// cell that is not plain memory, or two that overlap, refuse the lap.
    pub(crate) fn apply(
        &self, cpu: &mut Cpu, memory: &mut crate::mem::Memory, index: &mut SpanIndex, left: u32,
    ) -> Option<(u32, u64)> {
        let mut at = [0u64; LIMIT];
        let mut places = [0u64; LIMIT];
        let mut value = [0u64; LIMIT];
        for (k, c) in self.cells.iter().enumerate() {
            let base = match c.origin {
                Origin::Start(r) => cpu.registers[usize::from(r)],
                Origin::Loaded(j) => value[usize::from(j)],
                Origin::Fixed => 0,
            };
            let a = base.wrapping_add(c.offset).wrapping_add(cpu.segment_base(c.segment));
            // Cells that alias one physical place under two addresses overlap.
            let place = memory.plain_cell(a, c.bytes() as usize, c.written)?;
            if self.cells[..k].iter().zip(places).any(|(d, p)| place < p + d.bytes() && p < place + c.bytes()) {
                return None;
            }
            places[k] = place;
            at[k] = a;
            value[k] = memory.read(a, c.bytes() as usize).ok()?;
            if c.width == Width::Byte { value[k] <<= 56; }
        }
        for &(g, target) in &self.targets {
            let word = value.get(usize::from(g)).copied().unwrap_or_else(|| cpu.registers[usize::from(g) - LIMIT]);
            if word != target { return None; }
        }
        let mut saved = [0u64; LIMIT];
        for (k, &s) in self.spare.iter().enumerate() {
            saved[k] = cpu.registers[usize::from(s)];
            cpu.registers[usize::from(s)] = value[k];
        }
        let (flags, sp) = (cpu.flags, cpu.registers[4]);
        let kept = cpu.registers;
        // A division that would fault refuses the lap before any change.
        let mut ran = cpu.clone();
        if self.run_slice(&mut ran, u32::MAX).is_none() {
            for (k, &s) in self.spare.iter().enumerate() { cpu.registers[usize::from(s)] = saved[k]; }
            return None;
        }
        cpu.registers = ran.registers;
        // A lap that departs at once is another variant's to take.
        let result = self.tape.prefix(cpu, left, |_| None).filter(|&(paid, _)| paid > 0);
        // Stopped inside the slice, each register holds what the slice
        // wrote before that point in this lap, or else what the lap before
        // left: the whole slice after a complete lap, the old word before.
        let stop = self.head.iter().position(|&pc| pc == cpu.pc);
        if let Some((paid, _)) = result && let Some(p) = stop {
            if paid <= p as u32 { self.restore(cpu, &kept); }
            self.run_slice(cpu, p as u32)?;
        } else if result.is_none() {
            self.restore(cpu, &kept);
            cpu.flags = flags;
        }
        // The last step paid fixes the stack pointer and the return
        // address of the last call made.
        let mut returned = [None; LIMIT];
        if let Some((paid, last)) = result && let Some(i) = self.tape.steps.iter().position(|s| s.pc == last) {
            if let Some(&(_, d)) = self.stack.get(i) { cpu.registers[4] = sp.wrapping_add_signed(d); }
            let earlier = paid as usize > i + 1;
            for (k, word) in returned.iter_mut().enumerate() {
                let made = |reached: bool| self.calls.iter().rev()
                    .find(|c| usize::from(c.0) == k && (!reached || c.1 as usize <= i)).map(|c| c.2);
                *word = made(true).or_else(|| if earlier { made(false) } else { None });
            }
        }
        for (k, (c, &s)) in self.cells.iter().zip(&self.spare).enumerate() {
            let word = if c.constant { returned[k] } else { Some(cpu.registers[usize::from(s)]) };
            if let Some(word) = word && result.is_some() && c.written {
                let word = if c.width == Width::Byte { word >> 56 } else { word };
                let written = memory.write(at[k], c.bytes() as usize, word, index);
                debug_assert!(written.is_ok());
            }
            cpu.registers[usize::from(s)] = saved[k];
        }
        result
    }
}

/// A loop whose arms repeat with a period of two to six laps. That many
/// laps, observed on a copy of the registers, give the arms of one
/// composed lap, and the composed lap is proved like any other: a lap
/// that leaves the observed arms is an exit of the composed lap.
pub(crate) struct Composed {
    tail: usize,
    operands: u16,
    length: u32,
    built: std::cell::RefCell<Vec<(Vec<u64>, Option<Cells>)>>,
    // Arms without a period are left alone for this many more offers.
    rest: std::cell::Cell<u8>,
}

const OBSERVED: usize = 12;

impl Composed {
    pub(crate) fn at(plan: &Plan, tail: usize) -> Option<Self> {
        let path = walk(plan, tail, 1, |_| Some(false))?;
        let (_, body) = path.split_last()?;
        if !body.iter().any(|v| matches!(v.instruction, Instruction::Branch(..) | Instruction::Conditional(..))) { return None; }
        let operands = plan.operations.iter().fold(0, |m, op| m | registers(op.rule.instruction)) & !(1 << 4);
        Some(Self { tail, operands, length: path.len() as u32, built: Default::default(), rest: Default::default() })
    }

    pub(crate) fn operands(&self) -> u16 { self.operands }
    pub(crate) fn length(&self) -> u32 { self.length }

    /// The arms of each observed lap, one bit per inner branch or
    /// conditional move after a leading one. Only register operations
    /// are observed.
    fn observe(&self, plan: &Plan, cpu: &Cpu) -> Option<Vec<u64>> {
        let Inside(head) = plan.operations.get(self.tail)?.taken else { return None };
        let mut copy = cpu.clone();
        let mut laps = Vec::new();
        while laps.len() < OBSERVED {
            let (mut at, mut arms, mut steps) = (head as usize, 1u64, 0);
            loop {
                let op = plan.operations.get(at)?;
                let next = op.pc + u64::from(op.rule.length);
                let effect = Op::lower(op.rule.instruction)?;
                if effect.load().is_some() || matches!(effect, Op::Jump(_)) { return None; }
                if let Op::Select(cc, ..) = effect {
                    if arms >> 62 != 0 { return None; }
                    arms = arms << 1 | u64::from(copy.condition(cc));
                }
                let taken = effect.apply_with(&mut copy, next, 0);
                steps += 1;
                if at == self.tail {
                    if taken.is_none() { return Some(laps); }
                    laps.push(arms);
                    break;
                }
                let edge = match op.rule.instruction {
                    Instruction::Branch(..) => {
                        if arms >> 62 != 0 { return None; }
                        arms = arms << 1 | u64::from(taken.is_some());
                        if taken.is_some() { op.taken } else { op.fallthrough }
                    }
                    _ => op.taken,
                };
                let Inside(j) = edge else { return Some(laps) };
                if steps > STEPS { return None; }
                at = j as usize;
            }
        }
        Some(laps)
    }

    pub(crate) fn apply(
        &self, plan: &Plan, cpu: &mut Cpu, memory: &mut crate::mem::Memory, index: &mut SpanIndex, left: u32,
    ) -> Option<(u32, u64)> {
        if self.rest.get() != 0 {
            self.rest.set(self.rest.get() - 1);
            return None;
        }
        let period = self.observe(plan, cpu).and_then(|laps| {
            let s = (2..=6).find(|&s| laps.len() >= 2 * s && (s..laps.len()).all(|j| laps[j] == laps[j - s]))?;
            Some((laps, s))
        });
        let Some((laps, period)) = period else {
            self.rest.set(15);
            return None;
        };
        let key = &laps[..period];
        let mut built = self.built.borrow_mut();
        if !built.iter().any(|(k, _)| k == key) {
            if built.len() >= 8 { built.remove(0); }
            let mut arms = key.iter().flat_map(|&word| {
                let n = 63 - word.leading_zeros();
                (0..n).rev().map(move |b| word >> b & 1 != 0)
            });
            let lap = walk(plan, self.tail, period, |_| arms.next());
            built.push((key.to_vec(), lap.and_then(|lap| Cells::build(&lap, true))));
        }
        built.iter().find(|(k, _)| k == key)?.1.as_ref()?.apply(cpu, memory, index, left)
    }
}
