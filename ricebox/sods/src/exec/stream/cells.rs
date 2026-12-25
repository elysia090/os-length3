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

pub(crate) mod count;
mod whole;
pub(crate) use whole::Whole;

const LIMIT: usize = 8;
const STEPS: usize = 160;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Start(u8),
    Loaded(u8),
    Fixed,
    /// A vector register, whose lanes are cells of its bytes.
    Vector(u8),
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
    // A system call that only answers: its number and the answer.
    call: Option<(u32, u64)>,
    // An inner loop that ends here, shown by one of its laps: their length
    // and number.
    counted: Option<(u32, u64)>,
}

/// Memory at known addresses that a lap uses as plain words. A word read
/// before the lap writes it is claimed: the lap must leave it with the
/// value it had. A word the lap writes first is not state at all, since
/// each lap replaces it. Any other word has to be a cell.
struct Words<'a> {
    start: &'a dyn Fn(u64, Width) -> Option<u64>,
    now: std::collections::HashMap<u64, (Width, Option<u64>)>,
    // One width serves each aligned eight bytes.
    grain: std::collections::HashMap<u64, Width>,
    claims: Vec<(u64, Width, u64)>,
    written: std::collections::HashSet<u64>,
    // The words that must be cells, and one more found on this pass.
    cells: &'a std::collections::HashSet<u64>,
    promote: Option<u64>,
    // The bits of a cell's word that come back after the lap.
    kept: &'a std::collections::HashMap<u64, Bits>,
    given: Vec<(u8, u64, Bits)>,
}

impl Words<'_> {
    fn enter(&mut self, at: u64, w: Width) -> Option<()> {
        if at & u64::from(w.bits() / 8 - 1) != 0 { return None; }
        (*self.grain.entry(at >> 3).or_insert(w) == w).then_some(())
    }

    fn load(&mut self, at: u64, w: Width) -> Option<u64> {
        self.enter(at, w)?;
        match self.now.get(&at) {
            Some(&(_, Some(v))) => Some(v),
            Some(_) => { self.promote = Some(at); None }
            None => {
                let v = (self.start)(at, w)?;
                self.claims.push((at, w, v));
                self.now.insert(at, (w, Some(v)));
                Some(v)
            }
        }
    }

    fn store(&mut self, at: u64, w: Width, v: Option<u64>) -> Option<()> {
        self.enter(at, w)?;
        self.now.insert(at, (w, v));
        self.written.insert(at);
        Some(())
    }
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
    // Bits of registers the lap was built for; a grant needs them.
    claims: Box<[(u8, Bits)]>,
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
// SYSCALL leaves its return address in RCX and the flags in R11.
const CLOBBERED: u16 = 1 << 1 | 1 << 11;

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

/// The registers an operation reads to compute its result. A cell's
/// placeholder is no register, so its operation has no answer.
fn sources(op: Op) -> Option<u16> {
    let real = |v: Operand| !matches!(v, Operand::Register(r) if r.index >= 16);
    if destinations(op) >> 16 != 0 || !match op {
        Op::Move(_, _, v) | Op::PopCount(_, _, v) | Op::Extend { src: v, .. } | Op::BitScan(_, _, _, v) => real(v),
        Op::Arithmetic(_, _, r, v) => real(Operand::Register(r)) && real(v),
        Op::Product(_, _, a, b) => real(a) && real(b),
        Op::Address(_, _, a) => a.base.is_none_or(|b| b < 16) && a.index.is_none_or(|x| x < 16),
        _ => true,
    } { return None; }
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
    // Operations on known words of memory: the flags they change, and to what.
    sets: Vec<(u32, u64, u64)>,
    // The return address each cell holds now.
    holds: [Option<u64>; LIMIT],
    // The bits of each register known now, as a mask and their values,
    // and those the lap was given at its start.
    known: [Bits; 16],
    claims: [Bits; 16],
    // The lanes of vector registers, for a lap that advances only as a
    // whole: one instruction may then be several operations. `extra` are
    // those after an instruction's first, and whether each changes flags
    // that the instruction keeps; `aligned` are cells that must be aligned.
    lane: Option<Width>,
    extra: Vec<(u32, Op, bool)>,
    // Lanes whose new word the tape does not hold.
    lost: u16,
    aligned: Vec<u8>,
    words: Option<Words<'a>>,
    spare: &'a [u8],
}

impl Rename<'_> {
    fn new<'s>(spare: &'s [u8], claims: &[Bits; 16]) -> Rename<'s> {
        Rename {
            cells: Vec::new(), origin: std::array::from_fn(|r| Some(Origin::Start(r as u8))), shift: [0; 16],
            saved: [None; LIMIT], written: 0, bases: 0,
            last: 0, delta: 0, stack: Vec::new(), calls: Vec::new(), targets: Vec::new(), tops: Vec::new(), divides: Vec::new(), guards: Vec::new(), sets: Vec::new(), holds: [None; LIMIT],
            known: *claims, claims: *claims, lane: None, extra: Vec::new(), lost: 0, aligned: Vec::new(), words: None, spare,
        }
    }

    fn cell(&mut self, a: Address, width: Width, next: u64, write: bool, constant: bool) -> Option<Register> {
        if a.narrow { return None; }
        let full = |r: u8| self.known[usize::from(r)].full();
        let mut displacement = a.displacement as i64 as u64;
        // A register whose every bit is known adds its word.
        if let Some(x) = a.index {
            if !full(x) { return None; }
            displacement = displacement.wrapping_add(self.known[usize::from(x)].value << a.scale);
        }
        let (origin, offset) = match (a.rip, a.base) {
            (true, _) => (Origin::Fixed, next.wrapping_add(displacement)),
            (false, None) => (Origin::Fixed, displacement),
            (false, Some(b)) if full(b) => {
                self.bases |= 1 << b;
                let moved = if b == 4 { self.delta as u64 } else { 0 };
                (Origin::Fixed, displacement.wrapping_add(self.known[usize::from(b)].value).wrapping_add(moved))
            }
            (false, Some(b)) => {
                self.bases |= 1 << b;
                let moved = if b == 4 { self.delta } else { self.shift[usize::from(b)] } as u64;
                (self.origin[usize::from(b)]?, displacement.wrapping_add(moved))
            }
        };
        self.place(Cell { origin, segment: a.segment, offset, width, written: write, constant })
    }

    /// The register that stands for a cell, old or new.
    fn place(&mut self, new: Cell) -> Option<Register> {
        let Cell { origin, segment, offset, width, written: write, constant } = new;
        let span = |c: &Cell| { let s = i128::from(c.offset as i64); (s, s + i128::from(c.bytes())) };
        let (lo, hi) = span(&new);
        let k = match self.cells.iter().position(|c| c.origin == origin && c.segment == segment
            && { let (l, h) = span(c); l < hi && lo < h })
        {
            Some(k) if self.cells[k].offset == offset && self.cells[k].width == width
                && self.cells[k].constant == constant => k,
            Some(_) => return None,
            // A word before now, it has to be a cell on the next pass.
            None if origin == Origin::Fixed && self.words.as_ref().is_some_and(|w| w.now.contains_key(&offset)) => {
                self.words.as_mut()?.promote = Some(offset);
                return None;
            }
            None if self.cells.len() < LIMIT => {
                self.cells.push(new);
                let k = self.cells.len() - 1;
                if let Some(words) = &mut self.words && let Some(&s) = self.spare.get(k) && origin == Origin::Fixed {
                    let bits = match words.kept.get(&offset) {
                        Some(&bits) => bits,
                        None => (words.start)(offset, width).map_or(Bits::default(), |v| Bits::word(if width == Width::Byte { v << 56 } else { v })),
                    };
                    self.known[usize::from(s)] = bits;
                    words.given.push((k as u8, offset, bits));
                }
                k
            }
            None => return None,
        };
        self.cells[k].written |= write;
        if write { self.saved[k] = None; }
        self.last = k as u8;
        let index = self.spare.get(k).copied().unwrap_or(16 + k as u8);
        Some(Register { index, high: false })
    }

    /// The address of an operand, where every register in it is known,
    /// if the word there is not a cell.
    fn word(&self, a: Address, next: u64) -> Option<u64> {
        let words = self.words.as_ref()?;
        if a.narrow || a.segment != Segment::Flat { return None; }
        let full = |r: u8| { let b = self.known[usize::from(r)]; b.full().then(|| b.value.wrapping_add(if r == 4 { self.delta as u64 } else { 0 })) };
        let base = if a.rip { next } else { a.base.map_or(Some(0), full)? };
        let index = a.index.map_or(Some(0), full)?;
        let at = base.wrapping_add(index << a.scale).wrapping_add(a.displacement as i64 as u64);
        let cell = self.cells.iter().any(|c| c.origin == Origin::Fixed && c.segment == Segment::Flat && at.wrapping_sub(c.offset) < c.bytes());
        (!cell && !words.cells.contains(&at)).then_some(at)
    }

    /// The value of an operand of width `w`, where its bits are known.
    fn value(&self, o: Operand, w: Width) -> Option<u64> {
        match o {
            Operand::Immediate(v) => Some(v & w.mask()),
            Operand::Register(r) if r.index < 16 && r.index != 4 => {
                let (b, shift) = (self.known[usize::from(r.index)], if r.high { 8 } else { 0 });
                (b.mask >> shift & w.mask() == w.mask()).then_some(b.value >> shift & w.mask())
            }
            _ => None,
        }
    }

    /// An operand, or the word it loads.
    fn source(&mut self, o: Operand, w: Width, next: u64) -> Option<Operand> {
        match o {
            Operand::Memory(a) => match self.word(a, next) {
                Some(at) => self.words.as_mut()?.load(at, w).map(Operand::Immediate),
                None => Some(o),
            },
            o => Some(o),
        }
    }

    /// The instruction with each word it loads replaced by the word, and
    /// a store to a word done: then nothing of it is left.
    fn forward(&mut self, ordinal: u32, v: Visit) -> Option<Instruction> {
        use Instruction::*;
        use Operand::{Immediate, Memory, Register as Reg};
        if self.words.is_none() { return Some(v.instruction); }
        let next = v.next;
        if let Mov(w, Memory(a), src) = v.instruction && let Some(at) = self.word(a, next) {
            let value = self.value(src, w);
            self.words.as_mut()?.store(at, w, value)?;
            return Some(Nop);
        }
        // Both sides known, the result and its flags are too.
        if let Alu(op, w, Memory(a), src) = v.instruction && !matches!(op, crate::arch::x86::decode::Alu::Adc | crate::arch::x86::decode::Alu::Sbb)
            && let Some(at) = self.word(a, next) && let Some(y) = self.value(src, w)
        {
            let x = self.words.as_mut()?.load(at, w)?;
            let (result, flags) = Cpu::arithmetic_result(0, op, w, x, y);
            if writes_destination(op) { self.words.as_mut()?.store(at, w, Some(result))?; }
            let changed = Op::Arithmetic(op, w, Register { index: 0, high: false }, Immediate(y)).written_arithmetic_flags();
            self.sets.push((ordinal, changed, flags));
            return Some(Nop);
        }
        Some(match v.instruction {
            Mov(w, d @ Reg(_), s) => Mov(w, d, self.source(s, w, next)?),
            Alu(op, w, d @ Reg(_), s) => Alu(op, w, d, self.source(s, w, next)?),
            Multiply(w, r, a, b) => Multiply(w, r, self.source(a, w, next)?, self.source(b, w, next)?),
            Conditional(cc, w, r, s) => Conditional(cc, w, r, self.source(s, w, next)?),
            Extend(width, from, signed, dst, s) => match self.source(s, from, next)? {
                Immediate(x) => {
                    let shift = 64 - from.bits();
                    let x = if signed { ((x << shift) as i64 >> shift) as u64 } else { x };
                    Mov(width, Reg(dst), Immediate(x & width.mask()))
                }
                s => Extend(width, from, signed, dst, s),
            },
            Divide(signed, w, s) => match self.source(s, w, next)? {
                // The renamed division takes a register or a cell.
                Immediate(_) => return None,
                s => Divide(signed, w, s),
            },
            // A transfer through a known word goes where it went.
            Indirect(calls, target) => {
                let target = self.source(target, Width::Qword, next)?;
                match self.value(target, Width::Qword) {
                    Some(to) if to == v.successor => {
                        let d = to.wrapping_sub(next) as i64;
                        if calls { Call(d) } else { Jump(d) }
                    }
                    Some(_) => return None,
                    None => v.instruction,
                }
            }
            i => i,
        })
    }

    /// One lane of a vector register.
    fn lane(&mut self, r: u8, byte: u64, write: bool) -> Option<Register> {
        self.place(Cell { origin: Origin::Vector(r), segment: Segment::Flat, offset: byte, width: self.lane?, written: write, constant: false })
    }

    /// A vector instruction as one operation on each of its lanes. An
    /// addition is an address and a copy a move, which keep the flags;
    /// the other operations change flags the instruction does not.
    fn vector(&mut self, ordinal: u32, i: Instruction, next: u64) -> Option<()> {
        use crate::arch::x86::decode::{Alu, Shift, VectorOp};
        use Instruction::*;
        use Operand::{Immediate, Memory, Register as Reg};
        let w = self.lane?;
        let bytes = u64::from(w.bits() / 8);
        let lanes = (0..16).step_by(bytes as usize);
        let same = |r: u8, src: Operand| matches!(src, Reg(s) if s.index == r);
        match i {
            VectorScalar(true, width @ (Width::Qword | Width::Dword), r, Reg(g)) if width.bits() <= w.bits() && !g.high => {
                let low = self.lane(r, 0, true)?;
                self.extra.push((ordinal, Op::Move(width, low, Reg(g)), false));
                for byte in lanes.skip(1) {
                    let d = self.lane(r, byte, true)?;
                    self.extra.push((ordinal, Op::Move(Width::Qword, d, Immediate(0)), false));
                }
            }
            VectorShift(kind, width, r, count) if u64::from(width) == bytes => for byte in lanes {
                let d = self.lane(r, byte, true)?;
                let op = match (kind, u32::from(count)) {
                    (_, 0) => continue,
                    (Shift::Arithmetic, n) => Op::Shift(kind, w, d, n.min(w.bits() - 1) as u8),
                    (_, n) if n >= w.bits() => Op::Move(Width::Qword, d, Immediate(0)),
                    _ => Op::Shift(kind, w, d, count),
                };
                self.extra.push((ordinal, op, op.written_arithmetic_flags() != 0));
            },
            // The low half of each product. Nothing may read the high half
            // before a lap writes it again.
            VectorBinary(VectorOp::MulUnsignedDwords, r, Reg(s)) if w == Width::Dword => for byte in [0, 8] {
                let (s, d) = (self.lane(s.index, byte, false)?, self.lane(r, byte, true)?);
                self.extra.push((ordinal, Op::Product(w, d, Reg(d), Reg(s)), true));
                let high = self.lane(r, byte + 4, true)?;
                if high.index >= 16 { return None; }
                self.lost |= 1 << high.index;
            },
            VectorBinary(VectorOp::Xor | VectorOp::Sub(_), r, src) if same(r, src) => for byte in lanes {
                let d = self.lane(r, byte, true)?;
                self.extra.push((ordinal, Op::Move(Width::Qword, d, Immediate(0)), false));
            },
            VectorLoad(..) | VectorStore(..) | VectorBinary(..) => for byte in lanes {
                let (dst, src, exact) = match i {
                    VectorLoad(r, src, aligned) => (Reg(Register { index: r, high: false }), src, aligned),
                    VectorStore(dst, r, aligned) => (dst, Reg(Register { index: r, high: false }), aligned),
                    VectorBinary(_, r, src) => (Reg(Register { index: r, high: false }), src, true),
                    _ => unreachable!(),
                };
                let mut operand = |o: Operand, write: bool| match o {
                    Reg(r) => self.lane(r.index, byte, write).map(Reg),
                    Memory(a) => {
                        let a = Address { displacement: a.displacement.checked_add(byte as i32)?, ..a };
                        if let Some(at) = self.word(a, next) {
                            if exact && byte == 0 && at & 15 != 0 { return None; }
                            if !write { return self.words.as_mut()?.load(at, w).map(Immediate); }
                            return Some(Immediate(at));
                        }
                        let cell = self.cell(a, w, next, write, false)?;
                        if exact && byte == 0 { self.aligned.push(self.last); }
                        Some(Reg(cell))
                    }
                    Immediate(_) => None,
                };
                let (s, d) = (operand(src, false)?, operand(dst, true)?);
                let d = match d {
                    Reg(d) => d,
                    // A store to a word no lap reads first.
                    Immediate(at) => {
                        let value = self.value(s, w);
                        self.words.as_mut()?.store(at, w, value)?;
                        continue;
                    }
                    Memory(_) => return None,
                };
                let logic = |op| Some((Op::Arithmetic(op, w, d, s), true));
                let (op, dirty) = match i {
                    VectorBinary(op, ..) => match op {
                        VectorOp::Add(n) if u64::from(n) == bytes => {
                            let sum = Address { base: Some(d.index), index: None, scale: 0, displacement: 0, rip: false, segment: Segment::Flat, narrow: false };
                            Some(match s {
                                Reg(s) => (Op::Address(w, d, Address { index: Some(s.index), ..sum }), false),
                                s => (Op::Arithmetic(Alu::Add, w, d, s), true),
                            })
                        }
                        VectorOp::Sub(n) if u64::from(n) == bytes => logic(Alu::Sub),
                        VectorOp::Xor => logic(Alu::Xor),
                        VectorOp::And => logic(Alu::And),
                        VectorOp::Or => logic(Alu::Or),
                        _ => None,
                    },
                    _ => Some((Op::Move(w, d, s), false)),
                }?;
                self.extra.push((ordinal, op, dirty));
            },
            _ => return None,
        }
        Some(())
    }

    fn top(&mut self, write: bool, constant: bool) -> Option<Register> {
        let a = Address { base: Some(4), index: None, scale: 0, displacement: 0, rip: false, segment: Segment::Flat, narrow: false };
        self.cell(a, Width::Qword, 0, write, constant)
    }

    /// The meaning of one visit on registers and cells.
    fn rename(&mut self, ordinal: u32, v: Visit) -> Option<Op> {
        use Instruction::*;
        use Operand::{Immediate, Memory, Register as Reg};
        let (next, i) = (v.next, self.forward(ordinal, v)?);
        self.lost = 0;
        let mut loaded = None;
        let mut aliased = None;
        let mut divided = 0;
        let mut clobbered = 0;
        let op = match i {
            VectorScalar(..) | VectorBinary(..) | VectorShift(..) | VectorLoad(..) | VectorStore(..) => {
                self.vector(ordinal, i, next)?;
                clobbered = u32::from(self.lost);
                Op::Nop
            }
            // The answer depends on the number alone. The registers the
            // transfer clobbers are the whole lap's to account for.
            Syscall if self.lane.is_some() => {
                let (number, answer) = v.call?;
                if !self.known[0].full() || self.known[0].value as u32 != number { return None; }
                clobbered = u32::from(CLOBBERED);
                Op::Move(Width::Qword, Register { index: 0, high: false }, Immediate(answer))
            }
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
            Jump(d) if self.words.is_some() => Op::Branch { cc: None, displacement: d },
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
        let written = destinations(op) | divided | clobbered;
        let before = self.known;
        for r in 0..16 { if written & (1 << r) != 0 { self.known[r] = Bits::default(); } }
        if divided == 0 && let Some((r, bits)) = Bits::after(op, next, &before) { self.known[r] = bits; }
        // The lanes of a vector operation follow each other.
        for k in self.extra.iter().rposition(|e| e.0 != ordinal).map_or(0, |k| k + 1)..self.extra.len() {
            let (_, op, _) = self.extra[k];
            let before = self.known;
            for r in 0..16 { if destinations(op) & (1 << r) != 0 { self.known[r] = Bits::default(); } }
            if let Some((r, bits)) = Bits::after(op, next, &before) { self.known[r] = bits; }
        }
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
        // The bits the lap was given are known again at its end, with the
        // same values: by induction every lap sees them.
        let again = self.claims.iter().zip(&self.known)
            .all(|(c, k)| c.mask & !k.mask == 0 && (c.value ^ k.value) & c.mask == 0);
        again && self.delta == 0 && self.targets.iter().all(fixed) && self.cells.iter().all(|c| match c.origin {
            // A register written in the lap must end it holding its own
            // start again, as a pop of its pushed word leaves it.
            Origin::Start(r) => r == 4 || self.origin[usize::from(r)] == Some(Origin::Start(r)) && self.shift[usize::from(r)] == 0,
            Origin::Loaded(k) => !self.cells[usize::from(k)].written,
            Origin::Fixed | Origin::Vector(_) => true,
        })
    }
}

/// Some bits of a register: those set in `mask` have the values in `value`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Bits {
    mask: u64,
    value: u64,
}

impl Bits {
    fn full(self) -> bool { self.mask == u64::MAX }
    fn word(value: u64) -> Self { Self { mask: u64::MAX, value } }
    /// The low `n` bits of a word.
    fn low(value: u64, n: u32) -> Self {
        let mask = if n >= 64 { u64::MAX } else { (1u64 << n) - 1 };
        Self { mask, value: value & mask }
    }
    /// The low bits of a claim that the lap's end repeats, if not all.
    fn again(self, end: Self) -> Option<Self> {
        let agree = end.mask & !(self.value ^ end.value);
        (self.mask & !agree != 0).then(|| Self::low(self.value, agree.trailing_ones().min(self.run())))
    }
    // The low bits known without a gap.
    fn run(self) -> u32 { self.mask.trailing_ones() }

    /// The register an operation writes and the bits of it that follow
    /// from the bits known before. Only whole doublewords and words.
    fn after(op: Op, next: u64, before: &[Bits; 16]) -> Option<(usize, Self)> {
        use crate::arch::x86::decode::Alu as A;
        // An operation on known words alone is run.
        if !matches!(op, Op::Move(..) | Op::Address(..) | Op::Branch { .. } | Op::Jump(_)) && op.read_flags() == 0
            && let Some(inputs) = sources(op) && op.load().is_none()
            && (0..16).all(|r| inputs >> r & 1 == 0 || before[r].full())
            && let d @ 1.. = destinations(op) as u16 && d.is_power_of_two()
        {
            let mut cpu = Cpu::default();
            for (word, b) in cpu.registers.iter_mut().zip(before) { *word = b.value; }
            op.apply_with(&mut cpu, next, 0);
            let r = d.trailing_zeros() as usize;
            return Some((r, Self::word(cpu.registers[r])));
        }
        let of = |v: Operand| match v {
            Operand::Immediate(i) => Self::word(i),
            Operand::Register(r) if r.index < 16 && !r.high => before[usize::from(r.index)],
            _ => Self::default(),
        };
        let (w, r, bits) = match op {
            Op::Move(w, d, v) => (w, d, of(v)),
            Op::Arithmetic(alu, w, d, v) => {
                let (a, b) = (before[usize::from(d.index & 15)], match alu { A::Inc | A::Dec => Self::word(1), _ => of(v) });
                let low = |f: fn(u64, u64) -> u64| {
                    let n = a.run().min(b.run());
                    Self::low(f(a.value, b.value), n)
                };
                let bits = match alu {
                    A::And => {
                        let mask = (a.mask & b.mask) | (a.mask & !a.value) | (b.mask & !b.value);
                        Self { mask, value: a.value & b.value & mask }
                    }
                    A::Or => {
                        let mask = (a.mask & b.mask) | (a.mask & a.value) | (b.mask & b.value);
                        Self { mask, value: (a.value | b.value) & mask }
                    }
                    A::Xor => { let mask = a.mask & b.mask; Self { mask, value: (a.value ^ b.value) & mask } }
                    A::Add | A::Inc => low(u64::wrapping_add),
                    A::Sub | A::Dec => low(u64::wrapping_sub),
                    _ => return None,
                };
                (w, d, bits)
            }
            Op::Address(w, d, a) if a.segment == crate::arch::x86::decode::Segment::Flat => {
                // A cell's placeholder is no register.
                let known = |r: u8| before.get(usize::from(r)).copied().unwrap_or_default();
                let base = if a.rip { Self::word(next) } else { a.base.map_or(Self::word(0), known) };
                let index = a.index.map_or(Self::word(0), known);
                if !base.full() || !index.full() { return None; }
                (w, d, Self::word(base.value.wrapping_add(index.value << a.scale).wrapping_add(a.displacement as i64 as u64)))
            }
            _ => return None,
        };
        if r.index >= 16 || r.high { return None; }
        let bits = match w {
            Width::Qword => bits,
            // A doubleword write clears the high half.
            Width::Dword => Self { mask: bits.mask | 0xffff_ffff_0000_0000, value: bits.value & 0xffff_ffff },
            _ => return None,
        };
        Some((usize::from(r.index), bits))
    }
}

/// Each move whose word matters only in bits the given bits fix becomes
/// a move of that word. A move changes no flag, so the lap is the same
/// wherever the word is read.
fn fold(ops: &mut [Op], lap: &[Visit], claims: &[Bits; 16]) {
    use crate::arch::x86::decode::Alu as A;
    // The bits of each register that a later operation or the lap's end
    // can see, after each operation.
    let mut demanded = vec![[0u64; 16]; ops.len()];
    let mut live = [u64::MAX; 16];
    for (k, &op) in ops.iter().enumerate().rev() {
        demanded[k] = live;
        let all = |r: Register, live: &mut [u64; 16]| if r.index < 16 { live[usize::from(r.index)] = u64::MAX; };
        let read = |v: Operand, live: &mut [u64; 16], bits: u64| match v {
            Operand::Register(r) if r.index < 16 && !r.high => live[usize::from(r.index)] |= bits,
            Operand::Register(r) => all(r, live),
            Operand::Memory(a) => { for r in a.base.into_iter().chain(a.index) { live[usize::from(r)] = u64::MAX; } }
            Operand::Immediate(_) => {}
        };
        match op {
            Op::Move(w, d, v) if d.index < 16 && !d.high && matches!(w, Width::Qword | Width::Dword) => {
                let want = live[usize::from(d.index)] & w.mask();
                live[usize::from(d.index)] = 0;
                read(v, &mut live, want);
            }
            // Its result and flags come from the bits of the mask alone.
            Op::Arithmetic(A::And, w @ (Width::Qword | Width::Dword), d, Operand::Immediate(m)) if d.index < 16 && !d.high => {
                live[usize::from(d.index)] = m & w.mask();
            }
            op => {
                let written = destinations(op);
                for r in 0..16 { if written & 1 << r != 0 && op.registers() & 1 << r == 0 { live[r] = 0; } }
                for r in 0..16 { if op.registers() & 1 << r != 0 { live[r] = u64::MAX; } }
            }
        }
    }
    let mut known = *claims;
    for (k, op) in ops.iter_mut().enumerate() {
        let before = known;
        // A mask that keeps every bit of a known word keeps the word: the
        // register with itself gives the same result and flags.
        if let Op::Arithmetic(A::And, w, r, Operand::Immediate(m)) = *op
            && r.index < 16 && !r.high
            && let b = before[usize::from(r.index)]
            && b.full() && b.value & w.mask() & !m == 0
        {
            *op = Op::Arithmetic(A::And, w, r, Operand::Register(r));
        }
        for r in 0..16 { if destinations(*op) & 1 << r != 0 { known[r] = Bits::default(); } }
        let Some((r, bits)) = Bits::after(*op, lap[k].next, &before) else { continue };
        known[r] = bits;
        if matches!(op, Op::Move(..) | Op::Address(..)) && demanded[k][r] & !bits.mask == 0 {
            *op = Op::Move(Width::Qword, Register { index: r as u8, high: false }, Operand::Immediate(bits.value));
            known[r] = Bits::word(bits.value);
        }
    }
}

/// The memory operand of an instruction, for the forms a lap renames.
fn address(i: Instruction) -> Option<Address> {
    use Instruction::*;
    let memory = |o: Operand| if let Operand::Memory(a) = o { Some(a) } else { None };
    match i {
        Mov(_, a, b) | Alu(_, _, a, b) => memory(a).or(memory(b)),
        Multiply(_, _, a, b) => memory(a).or(memory(b)),
        Extend(_, _, _, _, a) | Conditional(_, _, _, a) | Indirect(_, a) | Divide(_, _, a) => memory(a),
        _ => None,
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
        Syscall => 1 | CLOBBERED,
        VectorScalar(_, _, _, a) => operand(a),
        VectorShift(..) => 0,
        // Only a memory operand names general registers.
        VectorBinary(_, _, a) | VectorLoad(_, a, _) | VectorStore(a, _, _) => if let Operand::Memory(_) = a { operand(a) } else { 0 },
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
        path.push(Visit { pc: op.pc, next, successor: 0, instruction: op.rule.instruction, held, call: None, counted: None });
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

/// The address of each cell and the word it holds.
struct Bound {
    at: [u64; LIMIT],
    value: [u64; LIMIT],
}

/// Find and read the cells of a lap whose claims hold and whose indirect
/// targets are the ones it was built for. A byte goes to the top.
fn bind(cells: &[Cell], targets: &[(u8, u64)], claims: &[(u8, Bits)], cpu: &Cpu, memory: &crate::mem::Memory) -> Option<Bound> {
    if claims.iter().any(|&(r, b)| (cpu.registers[usize::from(r)] ^ b.value) & b.mask != 0) { return None; }
    let mut at = [0u64; LIMIT];
    let mut places = [None; LIMIT];
    let mut value = [0u64; LIMIT];
    for (k, c) in cells.iter().enumerate() {
        let base = match c.origin {
            Origin::Start(r) => cpu.registers[usize::from(r)],
            Origin::Loaded(j) => value[usize::from(j)],
            Origin::Fixed => 0,
            Origin::Vector(r) => {
                let from = c.offset as usize;
                let mut word = [0u8; 8];
                word[..c.bytes() as usize].copy_from_slice(&cpu.vectors[usize::from(r)][from..from + c.bytes() as usize]);
                value[k] = u64::from_le_bytes(word);
                continue;
            }
        };
        let a = base.wrapping_add(c.offset).wrapping_add(cpu.segment_base(c.segment));
        // Cells that alias one physical place under two addresses overlap.
        let place = memory.plain_cell(a, c.bytes() as usize, c.written)?;
        if cells[..k].iter().zip(places).any(|(d, p)| p.is_some_and(|p| place < p + d.bytes() && p < place + c.bytes())) {
            return None;
        }
        places[k] = Some(place);
        at[k] = a;
        value[k] = memory.read(a, c.bytes() as usize).ok()?;
        if c.width == Width::Byte { value[k] <<= 56; }
    }
    for &(g, target) in targets {
        let word = if usize::from(g) < LIMIT { value[usize::from(g)] } else { cpu.registers[usize::from(g) - LIMIT] };
        if word != target { return None; }
    }
    Some(Bound { at, value })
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
        Self::claimed(lap, bare, &[Bits::default(); 16])
    }

    /// The same, given the bits of some registers at the lap's start.
    fn claimed(lap: &[Visit], bare: bool, claims: &[Bits; 16]) -> Option<Self> {
        let mut first = Rename::new(&[], claims);
        let mut used = 0u16;
        for (k, &v) in lap.iter().enumerate() {
            first.rename(k as u32, v)?;
            used |= registers(v.instruction);
        }
        used |= first.bases | 1 << 4;
        if !first.check() { return None; }
        let spare: Box<[u8]> = (0..16u8).filter(|r| used & (1 << r) == 0).take(first.cells.len()).collect();
        if spare.len() < first.cells.len() { return None; }
        let mut rename = Rename::new(&spare, claims);
        let mut ops = lap.iter().enumerate().map(|(k, &v)| rename.rename(k as u32, v)).collect::<Option<Vec<_>>>()?;
        if claims.iter().any(|c| c.mask != 0) { fold(&mut ops, lap, claims); }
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
            claims: (0..16u8).filter(|&r| claims[usize::from(r)].mask != 0).map(|r| (r, claims[usize::from(r)])).collect(),
        })
    }

    pub(crate) fn operands(&self) -> u16 { self.operands }
    pub(crate) fn length(&self) -> u32 { self.tape.length }
    pub(crate) fn closes(&self) -> bool { self.tape.closes() }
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
        let Bound { at, value } = bind(&self.cells, &self.targets, &self.claims, cpu, memory)?;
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

/// An operation that `Composed::observe` can follow on registers alone.
fn observed(instruction: Instruction) -> bool {
    Op::lower(instruction).is_some_and(|op| op.load().is_none() && !matches!(op, Op::Jump(_)))
}

impl Composed {
    pub(crate) fn at(plan: &Plan, tail: usize) -> Option<Self> {
        let path = walk(plan, tail, 1, |_| Some(false))?;
        let (_, body) = path.split_last()?;
        if !body.iter().any(|v| matches!(v.instruction, Instruction::Branch(..) | Instruction::Conditional(..))) { return None; }
        // Every lap runs what precedes the first branch, and `observe`
        // follows register operations only.
        if !path.iter().take_while(|v| !matches!(v.instruction, Instruction::Branch(..))).all(|v| observed(v.instruction)) {
            return None;
        }
        // If no path of one lap closes, no sequence of paths does.
        const CHOICES: u32 = 4;
        let closes = |arms: u32| {
            let mut made = 0;
            let lap = walk(plan, tail, 1, |_| { made += 1; Some(arms.checked_shr(made - 1).unwrap_or(0) & 1 != 0) });
            made > CHOICES || lap.and_then(|lap| Cells::build(&lap, true)).is_some_and(|lap| lap.closes())
        };
        if !(0..1 << CHOICES).any(closes) { return None; }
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
                if !observed(op.rule.instruction) { return None; }
                let effect = Op::lower(op.rule.instruction)?;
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

/// A lap whose cells move with a period: their addresses come from
/// registers the lap changes. Given the bits of those registers at its
/// start, `period` laps are one lap on fixed cells, if the same bits come
/// back at its end. The bits are those of the registers when the lap is
/// offered; one lap is built for each set of them.
pub(crate) struct Rotated {
    tail: usize,
    operands: u16,
    length: u32,
    built: std::cell::RefCell<Vec<(Vec<(u8, Bits)>, Option<Cells>)>>,
    rest: std::cell::Cell<u8>,
}

const PERIOD: usize = 8;

impl Rotated {
    pub(crate) fn at(plan: &Plan, tail: usize) -> Option<Self> {
        let path = walk(plan, tail, 1, |_| Some(false))?;
        // An address from a register the lap writes.
        let written = path.iter().filter_map(|v| Op::lower(v.instruction)).fold(0u32, |m, op| m | destinations(op));
        let moving = path.iter().any(|v| address(v.instruction).is_some_and(|a|
            a.base.into_iter().chain(a.index).any(|r| r != 4 && written & 1 << r != 0)));
        if !moving { return None; }
        // The stack pointer too: a pushed word is a cell at its address.
        let operands = plan.operations.iter().fold(1 << 4, |m, op| m | registers(op.rule.instruction));
        Some(Self { tail, operands, length: path.len() as u32, built: Default::default(), rest: Default::default() })
    }

    pub(crate) fn operands(&self) -> u16 { self.operands }
    pub(crate) fn length(&self) -> u32 { self.length }

    /// The registers whose start values an address of the path depends on.
    fn feeding(path: &[Visit]) -> u16 {
        let mut need = 0u16;
        for v in path.iter().rev() {
            if let Some(op) = Op::lower(v.instruction) {
                let written = destinations(op) as u16;
                if need & written != 0 {
                    need = need & !written | sources(op).unwrap_or(0) | (registers(v.instruction) & !written);
                }
            }
            if let Some(a) = address(v.instruction) {
                need |= a.base.map_or(0, |b| 1 << b) | a.index.map_or(0, |x| 1 << x);
            }
        }
        need & !(1 << 4)
    }

    /// The most bits of each fed register, from `cpu`, that come back after
    /// the path: the low bits of a sum depend only on low bits.
    fn claims(path: &[Visit], need: u16, cpu: &Cpu) -> [Bits; 16] {
        let mut claims = [Bits::default(); 16];
        for r in (0..16).filter(|r| need >> r & 1 != 0) { claims[r] = Bits::word(cpu.registers[r]); }
        loop {
            let mut known = claims;
            for v in path {
                let Some(op) = Op::lower(v.instruction) else { continue };
                let before = known;
                for r in 0..16 { if destinations(op) & 1 << r != 0 { known[r] = Bits::default(); } }
                if let Some((r, bits)) = Bits::after(op, v.next, &before) { known[r] = bits; }
            }
            let mut changed = false;
            for r in 0..16 {
                let (c, k) = (claims[r], known[r]);
                if c.mask & !k.mask != 0 || (c.value ^ k.value) & c.mask != 0 {
                    // Fewer claims never leave more known, so no smaller
                    // set keeps a bit that this one loses.
                    let agree = (k.mask & !(c.value ^ k.value)).trailing_ones();
                    claims[r] = Bits::low(c.value, agree.min(c.run().saturating_sub(1)));
                    changed = true;
                }
            }
            if !changed { return claims; }
        }
    }

    pub(crate) fn apply(
        &self, plan: &Plan, cpu: &mut Cpu, memory: &mut crate::mem::Memory, index: &mut SpanIndex, left: u32,
    ) -> Option<(u32, u64)> {
        if self.rest.get() != 0 {
            self.rest.set(self.rest.get() - 1);
            return None;
        }
        // A lap already built for the bits the registers hold now.
        {
            let built = self.built.borrow();
            let fits = |claims: &[(u8, Bits)]| claims.iter().all(|&(r, b)| (cpu.registers[usize::from(r)] ^ b.value) & b.mask == 0);
            if let Some((_, lap)) = built.iter().find(|(c, _)| fits(c)) {
                let lap = lap.as_ref()?;
                return lap.apply(cpu, memory, index, left);
            }
        }
        let found = (1..=PERIOD).find_map(|period| {
            let path = trace(plan, self.tail, period, cpu, memory)?;
            let claims = Self::claims(&path, Self::feeding(&path), cpu);
            let lap = Cells::claimed(&path, true, &claims)?;
            Some(lap)
        });
        let mut built = self.built.borrow_mut();
        if built.len() >= 8 { built.remove(0); }
        let Some(lap) = found else {
            self.rest.set(15);
            return None;
        };
        built.push((lap.claims.to_vec(), Some(lap)));
        built.last()?.1.as_ref()?.apply(cpu, memory, index, left)
    }
}

/// The path of `laps` laps from `cpu`, run on a copy: each branch, move
/// and jump through memory goes where the copy goes. Only the choice of
/// path comes from here; the lap built on it proves every step.
fn trace(plan: &Plan, tail: usize, laps: usize, cpu: &Cpu, memory: &crate::mem::Memory) -> Option<Vec<Visit>> {
    let Inside(head) = plan.operations.get(tail)?.taken else { return None };
    let (mut at, mut path, mut seen) = (head as usize, Vec::<Visit>::new(), 0);
    let mut copy = cpu.clone();
    loop {
        let op = plan.operations.get(at)?;
        if path.len() >= STEPS || op.rule.length == 0 { return None; }
        if let Some(last) = path.last_mut() { last.successor = op.pc; }
        let next = op.pc + u64::from(op.rule.length);
        let i = op.rule.instruction;
        let held = match i { Instruction::Conditional(cc, ..) => Some(copy.condition(cc)), _ => None };
        path.push(Visit { pc: op.pc, next, successor: 0, instruction: i, held, call: None, counted: None });
        if at == tail {
            seen += 1;
            if seen == laps {
                path.last_mut()?.successor = plan.operations[head as usize].pc;
                return Some(path);
            }
        }
        let word = |a: Address, w: Width| {
            let address = copy.address_with_stack(a, next, None);
            memory.read(address, (w.bits() / 8) as usize).ok()
        };
        let to = match i {
            Instruction::Indirect(false, Operand::Memory(a)) => Some(word(a, Width::Qword)?),
            _ => match Op::lower(i) {
                Some(effect) => {
                    let loaded = match effect.load() { Some((w, a)) => word(a, w)?, None => 0 };
                    effect.apply_with(&mut copy, next, loaded)
                }
                None => None,
            },
        };
        let edge = match i {
            Instruction::Branch(..) if at != tail => if to.is_some() { op.taken } else { op.fallthrough },
            Instruction::Indirect(false, _) => {
                let to = to?;
                [op.taken, op.fallthrough].into_iter().filter_map(|t| if let Inside(j) = t { Some(j) } else { None })
                    .chain(plan.fanout(at))
                    .find(|&j| plan.operations.get(j as usize).is_some_and(|o| o.pc == to)).map(Inside)?
            }
            _ => op.taken,
        };
        let Inside(j) = edge else { return None };
        at = j as usize;
    }
}
