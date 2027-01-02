//! One page check for all accesses at constant distances from one value.
//! The layout is walked once with a symbolic value, an origin plus a
//! constant, in every register. That follows the stack pointer through
//! PUSH, CALL and RET. The first access of a group checks the range of all
//! of them and keeps the host pointer in a local. The others test only that
//! local. It is zero if the range did not fit one granted page, and every
//! owner call clears it, so it never outlives the grant it came from.
//! Nothing known in front of a CALL holds behind it: the callee ran between.
use super::*;

/// Locals set aside for the pointers of groups alive at the same time.
pub(super) const SLOTS: u32 = 12;
/// A longer range meets a page boundary too often.
const SPAN: i64 = 256;

/// One access of a group: its pointer slot and its distance from the
/// lowest address. The first one also has the length of the range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Site {
    pub(super) slot: u32,
    pub(super) offset: u32,
    pub(super) range: Option<u32>,
}

pub(super) struct Shared {
    pub(super) sites: Vec<Option<Site>>,
    /// The slots an owner call at each operation has to clear.
    pub(super) live: Vec<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Value { origin: u32, offset: i64 }

struct Group { write: bool, origin: u32, low: i64, high: i64, sites: Vec<(usize, i64)> }

#[derive(Clone)]
struct Path { registers: [Value; 16], groups: Vec<usize> }

const SP: usize = 4;

/// The one word an operation moves through a page grant. An operation with
/// two of them takes no part.
fn access(ins: Instruction) -> Option<(Address, Width, bool)> {
    match ins {
        Instruction::Push(_, Operand::Memory(_)) | Instruction::Pop(_, Operand::Memory(_)) => None,
        Instruction::Call(_) | Instruction::Indirect(true, Operand::Register(_)) => Some((stack_address(-8), Width::Qword, true)),
        Instruction::Return(_) => Some((stack_address(0), Width::Qword, false)),
        Instruction::VectorHalf(store, _, _, Operand::Memory(a)) => Some((a, Width::Qword, store)),
        _ => match owner_effect(ins) {
            Some(Effect::Store(w, a, _)) if single_word(ins) => Some((a, w, true)),
            None => memory_operand(ins).map(|(a, w)| (a, w, false)),
            _ => None,
        },
    }
}

/// The general registers an operation may change, apart from the stack
/// pointer of a stack instruction. Unlisted ones may change any.
fn defines(ins: Instruction) -> u16 {
    use Instruction::*;
    use crate::arch::x86::decode::System as S;
    let register = |v: Operand| if let Operand::Register(r) = v { 1u16 << r.index } else { 0 };
    match ins {
        Alu(op, _, dst, _) => if crate::ir::writes_destination(op) { register(dst) } else { 0 },
        Mov(_, dst, _) | Set(_, dst) | Shift(_, _, dst, _) | DoubleShift(_, _, dst, ..) | BitTest(_, _, dst, _)
            | Pop(_, dst) => register(dst),
        Extend(_, _, _, r, _) | Lea(_, r, _) | Conditional(_, _, r, _) | Multiply(_, r, ..) | BitScan(_, _, r, _)
            | PopCount(_, r, _) | ByteSwap(_, r) | VectorMask(r, _) => 1 << r.index,
        Exchange(_, a, b) => register(a) | register(b),
        ExchangeAdd(_, a, r) => register(a) | 1 << r.index,
        CompareExchange(_, a, _) => register(a) | 1,
        ExtendHigh(_) => 1 << 2,
        Divide(..) | WideMultiply(..) => 1 | 1 << 2,
        Leave(_) => 1 << 5,
        String { .. } => 1 | 1 << 1 | 1 << 6 | 1 << 7,
        Nop | Jump(_) | Branch(..) | Carry(_) | Push(..) | PushFlags(_) | Call(_) | Return(_) | Indirect(..)
            | VectorLoad(..) | VectorStore(..) | VectorHalf(..) | VectorBinary(..) | VectorShift(..)
            | System(S::Interrupt(_) | S::SwapGs) => 0,
        _ => u16::MAX,
    }
}

impl Path {
    fn address(&self, a: Address, op: &crate::jit::region::Operation) -> Option<Value> {
        if a.index.is_some() || a.narrow || a.segment != crate::arch::x86::decode::Segment::Flat { return None; }
        let offset = i64::from(a.displacement);
        Some(if a.rip {
            Value { origin: 0, offset: offset.wrapping_add(op.pc.wrapping_add(op.rule.length.into()) as i64) }
        } else if let Some(b) = a.base {
            let v = self.registers[usize::from(b)];
            Value { offset: v.offset.wrapping_add(offset), ..v }
        } else {
            Value { origin: 0, offset }
        })
    }

    fn step(&mut self, op: &crate::jit::region::Operation, fresh: &mut impl FnMut() -> Value) {
        use {Instruction::*, crate::arch::x86::decode::Alu::{Add, Sub}};
        let ins = op.rule.instruction;
        let sp = self.registers[SP];
        let moved = |v: Value, by: i64| Some(Value { offset: v.offset.wrapping_add(by), ..v });
        // The value of the one destination, if it stays symbolic.
        let result = match ins {
            Mov(Width::Qword, Operand::Register(_), Operand::Register(s)) => Some(self.registers[usize::from(s.index)]),
            Alu(Add, Width::Qword, Operand::Register(d), Operand::Immediate(n)) =>
                moved(self.registers[usize::from(d.index)], n as i64),
            Alu(Sub, Width::Qword, Operand::Register(d), Operand::Immediate(n)) =>
                moved(self.registers[usize::from(d.index)], (n as i64).wrapping_neg()),
            Lea(Width::Qword, _, a) => self.address(Address { segment: crate::arch::x86::decode::Segment::Flat, ..a }, op),
            _ => None,
        };
        let stack = match ins {
            Push(Width::Qword, _) | PushFlags(Width::Qword) | Call(_) | Indirect(true, _) => moved(sp, -8),
            Pop(Width::Qword, _) => moved(sp, 8),
            Return(n) => moved(sp, 8 + i64::from(n)),
            Leave(Width::Qword) => moved(self.registers[5], 8),
            Push(..) | PushFlags(_) | Pop(..) | Leave(_) => Some(fresh()),
            _ => None,
        };
        if let Some(v) = stack { self.registers[SP] = v; }
        let mut written = defines(ins);
        while written != 0 {
            self.registers[written.trailing_zeros() as usize] = result.unwrap_or_else(&mut *fresh);
            written &= written - 1;
        }
    }

    /// What two paths into one block agree on.
    fn meet(&mut self, other: &Self, fresh: &mut impl FnMut() -> Value) {
        for (a, b) in self.registers.iter_mut().zip(&other.registers) {
            if a != b { *a = fresh(); }
        }
        self.groups.retain(|g| other.groups.contains(g));
    }
}

/// Who ran before the block behind a call is reached.
#[derive(PartialEq, Eq)]
enum Behind {
    /// Code outside the region: nothing is known any more.
    Callee,
    /// The region itself. Its RET has the edge with what holds there.
    Inside,
}

/// Whether the edge to operation `k` is the one behind the call `op`.
fn behind(op: &crate::jit::region::Operation, k: u32) -> Option<Behind> {
    if !matches!(op.rule.instruction, Instruction::Call(_) | Instruction::Indirect(true, _))
        || matches!(op.taken, Target::Inside(j) if j == k)
        || !matches!(op.fallthrough, Target::Inside(j) if j == k) { return None; }
    Some(if matches!(op.taken, Target::Inside(_)) { Behind::Inside } else { Behind::Callee })
}

impl Shared {
    /// An owner that runs laps at an `offered` latch may change anything.
    pub(super) fn analyze(plan: &Plan, labels: &Labels, offered: impl Fn(usize) -> bool) -> Self {
        let blocks = labels.starts.len() - 1;
        let block = |j: usize| &labels.order[labels.starts[j]..labels.starts[j + 1]];
        // Origin zero is the address zero.
        let mut origins = 0;
        let mut fresh = || { origins += 1; Value { origin: origins, offset: 0 } };
        let mut entry: Vec<Option<Path>> = vec![None; blocks];
        let mut again = vec![false; blocks];
        for j in 0..blocks {
            again[j] |= labels.enters[block(j)[0]];
            let tail = *block(j).last().unwrap();
            for to in plan.inside(tail) {
                let k = labels.rank[to as usize] as usize;
                again[k] |= k <= j || offered(tail) || behind(&plan.operations[tail], to) == Some(Behind::Callee);
            }
        }
        let mut groups: Vec<Group> = Vec::new();
        for j in 0..blocks {
            let mut path = entry[j].take().filter(|_| !again[j])
                .unwrap_or_else(|| Path { registers: core::array::from_fn(|_| fresh()), groups: Vec::new() });
            for &i in block(j) {
                let op = &plan.operations[i];
                let ins = op.rule.instruction;
                if let Some((a, w, write)) = access(ins) && let Some(at) = path.address(a, op) {
                    let end = at.offset.wrapping_add(i64::from(w.bits() / 8));
                    // A writable page is readable too.
                    let found = path.groups.iter().rev().copied().filter(|&g| {
                        let g = &groups[g];
                        g.origin == at.origin && (g.write || !write)
                            && end.max(g.high).wrapping_sub(at.offset.min(g.low)).unsigned_abs() <= SPAN as u64
                    }).max_by_key(|&g| groups[g].write);
                    let g = found.unwrap_or_else(|| {
                        groups.push(Group { write, origin: at.origin, low: at.offset, high: end, sites: Vec::new() });
                        path.groups.push(groups.len() - 1);
                        groups.len() - 1
                    });
                    let g = &mut groups[g];
                    g.low = g.low.min(at.offset);
                    g.high = g.high.max(end);
                    g.sites.push((i, at.offset));
                }
                path.step(op, &mut fresh);
            }
            let tail = *block(j).last().unwrap();
            for to in plan.inside(tail) {
                let k = labels.rank[to as usize] as usize;
                if k <= j || behind(&plan.operations[tail], to).is_some() { continue; }
                match &mut entry[k] {
                    Some(other) => other.meet(&path, &mut fresh),
                    none => *none = Some(path.clone()),
                }
            }
        }
        // A slot serves one group at a time, in layout order.
        let mut position = vec![0; labels.order.len()];
        for (at, &i) in labels.order.iter().enumerate() { position[i] = at; }
        let mut out = Self { sites: vec![None; position.len()], live: vec![0; position.len()] };
        let mut free = [0usize; SLOTS as usize];
        for g in groups.iter().filter(|g| g.sites.len() > 1) {
            let (first, last) = (position[g.sites[0].0], position[g.sites.last().unwrap().0]);
            let Some(slot) = free.iter().position(|&until| until <= first) else { continue };
            free[slot] = last + 1;
            for (n, &(i, at)) in g.sites.iter().enumerate() {
                out.sites[i] = Some(Site {
                    slot: slot as u32, offset: (at - g.low) as u32, range: (n == 0).then_some((g.high - g.low) as u32),
                });
            }
            for at in first..last { out.live[labels.order[at]] |= 1 << slot; }
        }
        out
    }

    /// Leave the groups which operations emitted without a pointer open.
    pub(super) fn skip(&self, b: &mut Bytes, ops: &[usize]) {
        for site in ops.iter().filter_map(|&i| self.sites[i]).filter(|s| s.range.is_some()) {
            b.i32(0);
            b.set(b.1.pointers + site.slot);
        }
    }

    /// The access that covers a run of operations, if they share a group.
    pub(super) fn run(&self, ops: impl Iterator<Item = usize> + Clone) -> Option<Site> {
        let mut sites = ops.map(|i| self.sites[i]);
        let mut all = sites.next()??;
        for site in sites {
            let site = site?;
            if site.slot != all.slot || site.range.is_some() { return None; }
            all.offset = all.offset.min(site.offset);
        }
        Some(all)
    }
}
