//! Laps that advance only as a whole. The other proofs stop at any
//! instruction, so each instruction is one step of their tape. Here a
//! grant advances some complete laps and leaves at least two more to
//! ordinary execution, which restores everything the lap overwrites
//! before reading: its flags, and the registers a system call clobbers
//! (`Execution.rewritten_run`). One instruction may then be several
//! operations, as a vector addition is one for each lane, and many
//! instructions may be a few: an inner loop whose trip count is known is
//! one affine map of the registers (`Execution.affine_run`).
//!
//! The path comes from running a copy of the registers from the decoded
//! code, so no compiled region has to hold the loop.
//!
//! A lap is first proved with few claims, so that the proof serves many
//! starts. Failing that, every register and word that comes back to its
//! value is claimed (`Execution.claimed_run`), and what follows from the
//! claims is computed once.
use super::{*, count::{Counted, body}};
use crate::exec::stream::PROOF;
use crate::arch::x86::{ARITHMETIC, decode::Alu};
use std::collections::{HashMap, HashSet};

/// The answer of a system call that reads and changes nothing the guest
/// can see, by its number.
pub(crate) type Call<'a> = &'a dyn Fn(u32) -> Option<i64>;

// The longest period, in laps, that is tried. Over the loops of
// `test/coverage/scaling.ts` the longest that advanced had five.
const LAPS: usize = 8;
// The longest period of a lap with many instructions.
const LONG: usize = 2;
// What stays for ordinary execution: the first of these laps rewrites
// every flag, the second every register saved from the flags.
const KEPT: u32 = 2;

/// One operation of a lap, after renaming.
#[derive(Clone, Copy)]
pub(super) struct Micro {
    next: u64,
    pub(super) op: Op,
    taken: bool,
    pub(super) guard: Option<(u8, bool)>,
    // Flags that are not the guest's after this operation.
    pub(super) dirty: u64,
    // The instruction leaves the flags alone, whatever the operation does.
    keeps: bool,
    // Flags known without the operation, and their values.
    sets: Option<(u64, u64)>,
    clobbered: u16,
}

impl Micro {
    pub(super) fn plain(op: Op) -> Self {
        Self { next: 0, op, taken: false, guard: None, dirty: 0, keeps: false, sets: None, clobbered: 0 }
    }

    /// The guest's flags that change here.
    fn written(&self) -> u64 {
        match self.sets {
            Some((changed, _)) => changed,
            None if self.keeps => 0,
            None => self.op.written_arithmetic_flags(),
        }
    }
}

struct Built {
    tape: Polynomial,
    cells: Box<[Cell]>,
    spare: Box<[u8]>,
    targets: Box<[(u8, u64)]>,
    claims: Box<[(u8, Bits)]>,
    // Words of memory outside the cells: those claimed, all those used,
    // and their pages, with whether the lap writes there.
    words: Box<[(u64, Width, u64)]>,
    touched: Box<[(u64, u64)]>,
    pages: Box<[(u64, bool)]>,
    given: Box<[(u8, Bits)]>,
    // The return address that each call of the lap leaves in its cell.
    returns: Box<[(u8, u64)]>,
    aligned: Box<[u8]>,
    // Registers no operand names, for the terms of an affine map and for
    // inner loops with a count.
    scratch: u16,
    // The work of the counted loops so far, and for each that needs it the
    // count expected next and its triangular number.
    work: Option<u8>,
    series: Box<[(u8, u8)]>,
    code: Box<[(u64, Instruction)]>,
    // The guest instructions of a lap outside counted loops, and the last
    // one's address.
    length: u32,
    last: u64,
}

/// A loop head and the laps proved there.
pub(crate) struct Whole {
    head: u64,
    // The instructions of a lap that takes no inner branch.
    length: u32,
    steps: usize,
    built: std::cell::RefCell<Vec<Built>>,
    rest: std::cell::Cell<u32>,
    failed: std::cell::Cell<u32>,
    // What a grant had left when it was too short for a proved lap: only
    // a new grant can have more.
    short: std::cell::Cell<u32>,
    wanted: std::cell::Cell<u32>,
}

impl Whole {
    /// `steps` bounds the instructions one attempt follows.
    pub(crate) fn new(head: u64, steps: usize) -> Self {
        Self { head, length: 0, steps, built: Default::default(), rest: Default::default(), failed: Default::default(), short: Default::default(), wanted: Default::default() }
    }

    /// A loop in the plan around at least one other loop, or on vectors.
    pub(crate) fn around(plan: &Plan, tail: usize) -> Option<Self> {
        // A branch met again goes the other way: an inner loop closed by a
        // jump has its exit inside.
        let mut met = HashSet::new();
        let path = walk(plan, tail, 1, |i| Some(!met.insert(i)))?;
        let (_, body) = path.split_last()?;
        let mut wide = false;
        for v in body {
            match v.instruction {
                Instruction::Branch(_, d) | Instruction::Jump(d) => wide |= d < 0,
                Instruction::Mov(..) | Instruction::Alu(..) | Instruction::Push(..) | Instruction::Pop(..) => {}
                Instruction::VectorBinary(..) | Instruction::VectorShift(..) | Instruction::VectorLoad(..) | Instruction::VectorStore(..) => wide = true,
                i => { Op::lower(i)?; }
            }
        }
        wide.then(|| Self { length: path.len() as u32, ..Self::new(path[0].pc, 1 << 15) })
    }

    pub(crate) fn length(&self) -> u32 { self.length }

    /// The head of the loop that returns to `cpu.pc`: where the last
    /// branch back goes that the lap takes once.
    pub(crate) fn head(cpu: &Cpu, memory: &crate::mem::Memory, call: Call, steps: usize) -> Option<u64> {
        let lap = follow(cpu, memory, call, steps, 1, true)?.pop()?;
        let once = |pc| lap.iter().filter(|v| v.pc == pc).count() == 1;
        let back = |v: &&Visit| v.successor <= v.pc && once(v.pc) && once(v.successor);
        lap.iter().rev().filter(back).find(|v| matches!(v.instruction, Instruction::Branch(..)))
            .or_else(|| lap.iter().rev().filter(back).find(|v| matches!(v.instruction, Instruction::Jump(_))))
            .map(|v| v.successor)
    }

    /// The head of a loop around the one at `cpu.pc`, whose laps keep
    /// ending: where a later branch goes back past this head.
    pub(crate) fn outside(cpu: &Cpu, memory: &crate::mem::Memory, call: Call, steps: usize) -> Option<u64> {
        let head = cpu.pc;
        let path = path(cpu, memory, call, steps, usize::MAX, true, |_| false)?.pop()?;
        path.iter().find(|v| v.pc >= head && v.successor < head && matches!(v.instruction, Instruction::Branch(..) | Instruction::Jump(_)))
            .map(|v| v.successor)
    }

    /// Advance complete laps from the head. The answer is the work paid
    /// and the address of the last instruction it covers.
    pub(crate) fn apply(
        &self, cpu: &mut Cpu, memory: &mut crate::mem::Memory, index: &mut SpanIndex, call: Call, left: u32,
    ) -> Option<(u32, u64)> {
        if cpu.pc != self.head || left <= self.short.get() { return None; }
        self.wanted.set(0);
        let mut ends = false;
        let ready = self.built.borrow().iter().find_map(|b| {
            let done = b.apply(cpu, memory, index, left)?;
            ends |= done == (0, 0);
            (done != (0, 0)).then_some((done, b.last))
        });
        // The few laps before the end, or before another path, run as they
        // are. A new proof is due only once this one has no lap left.
        if ready.is_none() && ends { return None; }
        // Only new proofs wait.
        if ready.is_none() && self.rest.get() != 0 {
            self.rest.set(self.rest.get() - 1);
            return None;
        }
        let proved = ready.is_some();
        // First each inner loop as one map with its count, which may change
        // with every lap, then as the laps it takes now.
        let done = ready.or_else(|| [true, false].into_iter().find_map(|counts| {
            let laps = follow(cpu, memory, call, self.steps, LAPS, counts)?;
            if counts && !laps[0].iter().any(|v| v.counted.is_some()) { return None; }
            (1..=laps.len()).find_map(|period| {
                let path = laps[..period].concat();
                let after = laps[period..].iter().take(period).flatten();
                let (built, done) = [false, true].into_iter().find_map(|all| {
                    let built = Built::new(&path, after.clone(), cpu, memory, all)?;
                    let done = built.apply(cpu, memory, index, left).filter(|d| *d != (0, 0))?;
                    Some((built, done))
                })?;
                let mut kept = self.built.borrow_mut();
                if kept.len() >= 8 { kept.remove(0); }
                let last = built.last;
                kept.push(built);
                Some((done, last))
            })
        }));
        // Each proof in a row that failed, or gained less than it cost,
        // doubles the arrivals until the next.
        let worth = proved || done.as_ref().is_some_and(|((paid, wanted), _)| paid.max(wanted) >= &PROOF);
        self.failed.set(if worth { 0 } else { (self.failed.get() + 1).min(24) });
        if !worth { self.rest.set((1 << self.failed.get()) - 1); }
        let ((paid, wanted), last) = done?;
        // Proved, but the grant ends first: a longer one can follow.
        self.wanted.set(wanted);
        self.short.set(if paid == 0 { left } else { 0 });
        (paid != 0).then_some((paid, last))
    }

    /// The grant that the last proved lap would use, if it was longer.
    pub(crate) fn wanted(&self) -> u32 { self.wanted.get() }

    /// Whether a proved lap ended with a grant, and this one goes further.
    pub(crate) fn waited(&self, left: u32) -> bool { self.wanted.get() != 0 && left > self.short.get() }
}

/// Up to `laps` laps from `cpu.pc` back to it.
fn follow(cpu: &Cpu, memory: &crate::mem::Memory, call: Call, steps: usize, laps: usize, counts: bool) -> Option<Vec<Vec<Visit>>> {
    let head = cpu.pc;
    let mut found = path(cpu, memory, call, steps, laps, counts, |pc| pc == head)?;
    // The last one did not come back.
    found.pop();
    (!found.is_empty()).then_some(found)
}

/// The next instructions from `cpu` on a copy: the registers, and the
/// bytes they store, in runs that end where `ends` says. Only the choice
/// of path comes from here. A path that touches anything but plain
/// memory has no answer. With `counts`, an inner loop with a closed form
/// is one of its laps and their number.
fn path(
    cpu: &Cpu, memory: &crate::mem::Memory, call: Call, steps: usize, laps: usize, counts: bool, ends: impl Fn(u64) -> bool,
) -> Option<Vec<Vec<Visit>>> {
    use Instruction::*;
    use Operand::Memory;
    let mut cpu = cpu.clone();
    let mut code = HashMap::<u64, (Instruction, u8)>::new();
    let mut stored = HashMap::<u64, u8>::new();
    let (mut found, mut lap, mut count) = (Vec::new(), Vec::<Visit>::new(), 0);
    let load = |stored: &HashMap<u64, u8>, a: u64, w: Width| {
        let n = (w.bits() / 8) as usize;
        memory.plain_cell(a, n, false)?;
        let mut bytes = memory.read(a, n).ok()?.to_le_bytes();
        if !stored.is_empty() {
            for (k, b) in bytes[..n].iter_mut().enumerate() {
                if let Some(&v) = stored.get(&a.wrapping_add(k as u64)) { *b = v; }
            }
        }
        Some(u64::from_le_bytes(bytes))
    };
    let store = |stored: &mut HashMap<u64, u8>, a: u64, w: Width, v: u64| {
        for (k, b) in v.to_le_bytes()[..(w.bits() / 8) as usize].iter().enumerate() { stored.insert(a.wrapping_add(k as u64), *b); }
    };
    loop {
        count += 1;
        if count > steps { break; }
        let pc = cpu.pc;
        let (i, length) = match code.get(&pc) {
            Some(&c) => c,
            None => {
                let rule = crate::exec::rules::decode_for_entry(memory, pc, &mut Default::default()).ok()?.rule;
                code.insert(pc, (rule.instruction, rule.length));
                (rule.instruction, rule.length)
            }
        };
        let next = pc.wrapping_add(length.into());
        let mut v = Visit { pc, next, successor: next, instruction: i, held: None, call: None, counted: None };
        let value = |cpu: &Cpu, stored: &HashMap<u64, u8>, o: Operand, w: Width| match o {
            Operand::Register(r) => Some(cpu.read(r, w)),
            Operand::Immediate(x) => Some(x & w.mask()),
            Memory(a) => load(stored, cpu.address_with_stack(a, next, None), w),
        };
        let push = |cpu: &mut Cpu, stored: &mut HashMap<u64, u8>, x: u64| {
            cpu.registers[4] = cpu.registers[4].wrapping_sub(8);
            store(stored, cpu.registers[4], Width::Qword, x);
        };
        match i {
            Syscall => {
                let number = cpu.registers[0] as u32;
                let answer = call(number)? as u64;
                v.call = Some((number, answer));
                (cpu.registers[0], cpu.registers[1], cpu.registers[11]) = (answer, next, cpu.flags);
            }
            // Their registers steer nothing here: a lap that moves a lane
            // to a general register is not one the tape has.
            VectorScalar(true, ..) | VectorBinary(..) | VectorShift(..) | VectorLoad(..) | VectorStore(..) => {}
            Mov(w, Memory(a), src) => {
                let x = value(&cpu, &stored, src, w)?;
                store(&mut stored, cpu.address_with_stack(a, next, None), w, x);
            }
            Alu(op, w, dst @ Memory(a), src) => {
                let (x, y) = (value(&cpu, &stored, dst, w)?, value(&cpu, &stored, src, w)?);
                let at = cpu.address_with_stack(a, next, None);
                let x = cpu.arithmetic(op, w, x, y);
                if writes_destination(op) { store(&mut stored, at, w, x); }
            }
            Push(Width::Qword, src) => {
                let x = value(&cpu, &stored, src, Width::Qword)?;
                push(&mut cpu, &mut stored, x);
            }
            Pop(Width::Qword, Operand::Register(r)) => {
                let x = load(&stored, cpu.registers[4], Width::Qword)?;
                cpu.registers[4] = cpu.registers[4].wrapping_add(8);
                cpu.write(r, Width::Qword, x);
            }
            Leave(Width::Qword) => {
                let x = load(&stored, cpu.registers[5], Width::Qword)?;
                cpu.registers[4] = cpu.registers[5].wrapping_add(8);
                cpu.registers[5] = x;
            }
            Call(d) => {
                push(&mut cpu, &mut stored, next);
                v.successor = next.wrapping_add_signed(d);
            }
            Return(0) => {
                v.successor = load(&stored, cpu.registers[4], Width::Qword)?;
                cpu.registers[4] = cpu.registers[4].wrapping_add(8);
            }
            Indirect(calls, target) => {
                v.successor = value(&cpu, &stored, target, Width::Qword)?;
                if calls { push(&mut cpu, &mut stored, next); }
            }
            _ => {
                let op = Op::lower(i)?;
                if let Conditional(cc, ..) = i { v.held = Some(cpu.condition(cc)); }
                let word = match op.load() {
                    Some((w, a)) => load(&stored, cpu.address_with_stack(a, next, None), w)?,
                    None => 0,
                };
                if let Some(to) = op.apply_with(&mut cpu, next, word) { v.successor = to; }
            }
        }
        cpu.pc = v.successor;
        lap.push(v);
        if counts && v.successor <= v.pc && !ends(cpu.pc) && matches!(i, Branch(..))
            && let Some(first) = lap.iter().rposition(|o| o.pc == v.successor)
            && let Some(body) = body(&lap[first..]) && let Some(counted) = Counted::of(&body)
            && let Some(more) = counted.count(&cpu.registers)
        {
            // The last lap runs as it is, for what it computes anew.
            counted.advance(&mut cpu.registers, more - 1);
            for (op, v) in body.iter().zip(&lap[first..]) { op.apply_with(&mut cpu, v.next, 0); }
            cpu.pc = next;
            let last = lap.last_mut()?;
            (last.successor, last.counted) = (next, Some((body.len() as u32, more + 1)));
        }
        if ends(cpu.pc) {
            found.push(std::mem::take(&mut lap));
            if found.len() == laps || count >= STEPS && found.len() >= LONG { break; }
        }
    }
    found.push(lap);
    Some(found)
}

impl Built {
    /// Prove `path`, some laps from the state `cpu`, as one lap. With
    /// `all`, claim every register and word that comes back. The laps in
    /// `after` show how each count changes.
    fn new<'a>(path: &[Visit], after: impl Iterator<Item = &'a Visit>, cpu: &Cpu, memory: &crate::mem::Memory, all: bool) -> Option<Self> {
        let last = path.last()?;
        if !matches!(last.instruction, Instruction::Branch(..) | Instruction::Jump(_)) || last.successor != path[0].pc { return None; }
        let mut used = 1u16 << 4;
        for v in path { used |= registers(v.instruction); }
        let free: Vec<u8> = (0..16u8).filter(|r| used & 1 << r == 0).collect();
        let start = |at: u64, w: Width| {
            let n = (w.bits() / 8) as usize;
            memory.plain_cell(at, n, false)?;
            memory.read(at, n).ok()
        };
        let counts = |v: &Visit| v.counted.map(|c| c.1);
        let next: Vec<u64> = after.filter_map(counts).collect();
        let steps: Vec<i64> = path.iter().filter_map(counts).zip(next).map(|(a, b)| b.wrapping_sub(a) as i64).collect();
        let mut claims = if all {
            std::array::from_fn(|r| if used & 1 << r != 0 { Bits::word(cpu.registers[r]) } else { Bits::default() })
        } else {
            Rotated::claims(path, Rotated::feeding(path), cpu)
        };
        let (mut cells, mut kept) = (HashSet::new(), HashMap::new());
        // Each pass drops a claim that did not come back, or finds a word
        // that has to be a cell.
        for _ in 0..PASSES {
            let mut rename = Rename::new(&free, &claims);
            // One lane width serves the lap; doublewords where one is added.
            rename.lane = Some(if path.iter().any(|v| narrow(v.instruction)) { Width::Dword } else { Width::Qword });
            if all {
                rename.words = Some(Words {
                    start: &start, now: HashMap::new(), grain: HashMap::new(), claims: Vec::new(), written: HashSet::new(),
                    cells: &cells, promote: None, kept: &kept, given: Vec::new(),
                });
            }
            let micros = translate(&mut rename, path);
            if !all { return Self::prove(path, rename, micros?, &claims, &free, &steps); }
            let words = rename.words.as_ref()?;
            if let Some(at) = words.promote {
                if !cells.insert(at) { return None; }
                continue;
            }
            let micros = micros?;
            let mut lost = Vec::new();
            for (r, c) in claims.iter().enumerate() {
                if let Some(less) = c.again(rename.known[r]) { lost.push((r, less)); }
            }
            let mut fewer = Vec::new();
            for &(k, at, bits) in &words.given {
                if let Some(less) = bits.again(rename.known[usize::from(free[usize::from(k)])]) { fewer.push((at, less)); }
            }
            let changed: Vec<u64> = words.claims.iter().filter(|c| words.now[&c.0].1 != Some(c.2)).map(|c| c.0).collect();
            if lost.is_empty() && fewer.is_empty() && changed.is_empty() {
                return Self::prove(path, rename, micros, &claims, &free, &steps);
            }
            drop(rename);
            for (r, less) in lost { claims[r] = less; }
            kept.extend(fewer);
            cells.extend(changed);
        }
        None
    }

    fn prove(path: &[Visit], rename: Rename, micros: (Vec<Micro>, Vec<(usize, usize)>), claims: &[Bits; 16], free: &[u8], steps: &[i64]) -> Option<Self> {
        if !rename.check() || !rename.divides.is_empty() || !rewritten(&micros.0) { return None; }
        let n = rename.cells.len();
        if free.len() < n { return None; }
        let spare: Box<[u8]> = free[..n].into();
        let mut rest = free[n..].iter().copied();
        let (micros, work, series) = close(path, micros, &mut rest, steps)?;
        // Not one the closed loops use: their words live between operations.
        let scratch = rest.next();
        let all = rename.words.is_some();
        let mut starts = *claims;
        let words = rename.words.as_ref();
        for &(k, _, bits) in words.iter().flat_map(|w| &w.given) { starts[usize::from(spare[usize::from(k)])] = bits; }
        let micros = if all || path.len() > STEPS {
            reduce(&micros, &starts, scratch)?
        } else {
            let mut ops: Vec<Op> = micros.iter().map(|m| m.op).collect();
            let visits: Vec<Visit> = micros.iter().map(|m| Visit { next: m.next, ..path[0] }).collect();
            if starts.iter().any(|c| c.mask != 0) { fold(&mut ops, &visits, &starts); }
            micros.iter().zip(ops).map(|(m, op)| Micro { op, ..*m }).collect()
        };
        if micros.len() > STEPS || !tested(&micros) { return None; }
        let mut code: Vec<(u64, Instruction)> = path.iter().map(|v| (v.pc, v.instruction)).collect();
        code.sort_by_key(|c| c.0);
        code.dedup_by_key(|c| c.0);
        let mut touched: Vec<(u64, u64)> = words.iter().flat_map(|w| w.now.iter().map(|(&at, &(w, _))| (at, u64::from(w.bits() / 8)))).collect();
        touched.sort_unstable();
        let mut pages = std::collections::BTreeMap::new();
        if let Some(w) = words {
            for at in w.now.keys() { *pages.entry(at >> 12).or_insert(false) |= w.written.contains(at); }
        }
        let returns = (0..n as u8)
            .filter_map(|k| rename.calls.iter().rev().find(|c| c.0 == k).map(|c| (k, c.2))).collect();
        Some(Self {
            tape: Polynomial::ordinary(lay(&micros)?, true),
            claims: (0..16u8).filter(|&r| claims[usize::from(r)].mask != 0).map(|r| (r, claims[usize::from(r)])).collect(),
            given: words.iter().flat_map(|w| &w.given).map(|&(k, _, bits)| (k, bits)).collect(),
            words: words.map_or(Box::default(), |w| w.claims.clone().into()),
            touched: touched.into(), pages: pages.into_iter().collect(),
            cells: rename.cells.into(), targets: rename.targets.into(), aligned: rename.aligned.into(),
            returns, scratch: free[n..].iter().fold(0, |m, r| m | 1 << r), work, series, code: code.into(),
            length: path.len() as u32 - path.iter().filter_map(|v| v.counted).map(|c| c.0).sum::<u32>(),
            last: path.last()?.pc, spare,
        })
    }

    /// The claimed words hold their values, the pages the lap writes are
    /// plain, and no two addresses reach one byte.
    fn holds(&self, bound: &Bound, memory: &crate::mem::Memory) -> bool {
        if self.given.iter().any(|&(k, b)| (bound.value[usize::from(k)] ^ b.value) & b.mask != 0) { return false; }
        if self.touched.is_empty() { return true; }
        let mut frames = HashMap::new();
        let mut alone = |page: u64, write: bool| memory.plain_cell(page << 12, 1, write)
            .is_some_and(|frame| *frames.entry(frame).or_insert(page) == page);
        let mine = self.pages.iter().all(|&(page, write)| alone(page, write));
        let apart = self.cells.iter().zip(bound.at).all(|(c, at)| matches!(c.origin, Origin::Vector(_)) || {
            let next = self.touched.partition_point(|t| t.0 < at + c.bytes());
            alone(at >> 12, c.written) && (next == 0 || self.touched[next - 1].0 + self.touched[next - 1].1 <= at)
        });
        mine && apart && self.words.iter().all(|&(at, w, v)| memory.read(at, (w.bits() / 8) as usize) == Ok(v))
    }

    /// The work paid, or none if the grant holds too few laps, and the
    /// work up to where the lap departs, if that is more than the grant.
    /// Both are zero where the few laps before that are all there is.
    fn apply(&self, cpu: &mut Cpu, memory: &mut crate::mem::Memory, index: &mut SpanIndex, left: u32) -> Option<(u32, u32)> {
        let bound = bind(&self.cells, &self.targets, &self.claims, cpu, memory)?;
        if !self.holds(&bound, memory) { return None; }
        let Bound { at, value } = bound;
        if self.aligned.iter().any(|&k| at[usize::from(k)] & 15 != 0) { return None; }
        let same = |&(pc, i): &(u64, Instruction)| crate::exec::rules::decode_for_entry(memory, pc, &mut Default::default())
            .is_ok_and(|r| r.rule.instruction == i);
        if !self.code.iter().all(same) { return None; }
        let mut state = cpu.clone();
        for (&s, v) in self.spare.iter().zip(value) { state.registers[usize::from(s)] = v; }
        // How far the lap goes, then the state before the laps that stay.
        let unit = self.tape.length;
        let most = u32::MAX / unit.max(self.length);
        for r in 0..16 { if self.scratch >> r & 1 != 0 { state.registers[r] = 0; } }
        self.expect(&mut state)?;
        let (paid, _) = self.tape.prefix(&mut state.clone(), most * unit, |_| None)?;
        let ahead = paid / unit;
        if ahead == 0 { return None; }
        if ahead <= KEPT { return Some((0, 0)); }
        // The work of some laps grows with each: no sum of it wraps, since
        // every count is bounded.
        let cost = |laps: u32| {
            let own = u64::from(laps) * u64::from(self.length);
            let Some(w) = self.work.filter(|_| laps != 0) else { return Some(own) };
            let mut state = state.clone();
            let (paid, _) = self.tape.prefix(&mut state, laps * unit, |_| None)?;
            (paid == laps * unit).then(|| own + state.registers[usize::from(w)])
        };
        let all = cost(ahead)?;
        let left = u64::from(left);
        let mut funded = ahead;
        if all > left {
            // The laps that fit, or some fewer: any number of complete laps
            // is right. A guess is on the line between the bounds or, for a
            // cost that bends, at their geometric mean.
            // The bounds met after seven at most in those loops.
            const GUESSES: usize = 12;
            let (mut low, mut high) = ((0, 0), (ahead, all));
            for k in 0..if self.work.is_some() { GUESSES } else { 0 } {
                if high.0 - low.0 <= 1 || low.1 > left - left / 16 { break; }
                let laps = if k % 2 == 0 {
                    low.0 + (u128::from(left - low.1) * u128::from(high.0 - low.0) / u128::from(high.1 - low.1)) as u32
                } else {
                    (u64::from(low.0 + 1) * u64::from(high.0)).isqrt() as u32
                }.clamp(low.0 + 1, high.0 - 1);
                let paid = cost(laps)?;
                if paid <= left { low = (laps, paid); } else { high = (laps, paid); }
            }
            funded = if self.work.is_some() { low.0 } else { (left / u64::from(self.length)) as u32 };
        }
        let wanted = if ahead > funded { all.min(u32::MAX.into()) as u32 } else { 0 };
        let laps = funded.saturating_sub(KEPT);
        if laps == 0 { return Some((0, wanted)); }
        let work = cost(laps)? as u32;
        let (paid, _) = self.tape.prefix(&mut state, laps * unit, |_| None)?;
        if paid != laps * unit { return None; }
        for (k, (c, &s)) in self.cells.iter().zip(&self.spare).enumerate() {
            if !c.written { continue; }
            let word = state.registers[usize::from(s)];
            if let Origin::Vector(r) = c.origin {
                let (from, n) = (c.offset as usize, c.bytes() as usize);
                cpu.vectors[usize::from(r)][from..from + n].copy_from_slice(&word.to_le_bytes()[..n]);
                continue;
            }
            let word = if c.constant { self.returns.iter().find(|r| usize::from(r.0) == k)?.1 }
                else if c.width == Width::Byte { word >> 56 } else { word };
            let written = memory.write(at[k], c.bytes() as usize, word, index);
            debug_assert!(written.is_ok());
        }
        for r in 0..16u8 {
            if !self.spare.contains(&r) && self.scratch >> r & 1 == 0 { cpu.registers[usize::from(r)] = state.registers[usize::from(r)]; }
        }
        Some((work, wanted))
    }

    /// The first count of each loop with a series. The guards of the tape
    /// hold each later one to what is expected.
    fn expect(&self, state: &mut Cpu) -> Option<()> {
        if self.series.is_empty() { return Some(()); }
        let (mut copy, mut left) = (state.clone(), self.series.len());
        for op in self.tape.effects() {
            if let Op::Arithmetic(Alu::Compare, Width::Qword, r, v) = op
                && let Some(&(expected, pairs)) = self.series.iter().find(|s| s.0 == r.index)
            {
                let count = match v {
                    Operand::Register(r) => copy.registers[usize::from(r.index)],
                    Operand::Immediate(v) => v,
                    Operand::Memory(_) => return None,
                };
                let triangle = (u128::from(count) * u128::from(count.wrapping_sub(1)) / 2) as u64;
                for cpu in [&mut *state, &mut copy] {
                    cpu.registers[usize::from(expected)] = count;
                    cpu.registers[usize::from(pairs)] = triangle;
                }
                left -= 1;
                if left == 0 { return Some(()); }
            }
            op.apply_with(&mut copy, 0, 0);
        }
        None
    }
}

// Passes that settle the claims of one lap. Four were the most needed.
const PASSES: usize = 24;

fn narrow(i: Instruction) -> bool {
    use crate::arch::x86::decode::VectorOp;
    matches!(i, Instruction::VectorBinary(VectorOp::Add(4) | VectorOp::Sub(4) | VectorOp::MulUnsignedDwords, ..) | Instruction::VectorShift(_, 4, ..))
}

/// The operations, the register that holds the work of the counted loops,
/// and the registers of each series.
type Closed = (Vec<Micro>, Option<u8>, Box<[(u8, u8)]>);

/// The operations with each counted loop closed: one map of the registers
/// for all its laps.
fn close(
    path: &[Visit], (micros, ends): (Vec<Micro>, Vec<(usize, usize)>), rest: &mut dyn Iterator<Item = u8>, steps: &[i64],
) -> Option<Closed> {
    if ends.is_empty() { return Some((micros, None, Box::default())); }
    // One operation for each instruction, so the work of a lap is right.
    let lengths = path.iter().filter_map(|v| v.counted).map(|c| c.0 as usize);
    if ends.len() > 4 || !lengths.eq(ends.iter().map(|e| e.1 - e.0)) { return None; }
    let (scratch, count, work) = (rest.next()?, rest.next()?, rest.next()?);
    let (mut out, mut from, mut series) = (Vec::new(), 0, Vec::new());
    for (k, &(first, end)) in ends.iter().enumerate() {
        out.extend_from_slice(&micros[from..first]);
        if micros[first..end].iter().any(|m| m.guard.is_some() || m.sets.is_some() || m.dirty != 0 || m.clobbered != 0) { return None; }
        let counted = Counted::of(&micros[first..end].iter().map(|m| m.op).collect::<Vec<_>>())?;
        let own = if counted.series() {
            let (expected, pairs) = (rest.next()?, rest.next()?);
            series.push((expected, pairs));
            Some((expected, pairs, *steps.get(k)?))
        } else {
            None
        };
        counted.emit(&count::Spare { count, scratch, work, series: own }, &mut out)?;
        from = end;
    }
    out.extend_from_slice(&micros[from..]);
    Some((out, Some(work), series.into()))
}

/// The operations of a path, renamed. A jump on the path goes where the
/// path goes, so only the last one and those with a condition stay.
/// Also the operations that each counted loop became.
fn translate(rename: &mut Rename, path: &[Visit]) -> Option<(Vec<Micro>, Vec<(usize, usize)>)> {
    let mut micros = Vec::with_capacity(path.len());
    let (mut ends, mut first) = (Vec::new(), 0);
    for (k, &v) in path.iter().enumerate() {
        let inner = path[k..].iter().take(32).enumerate().find_map(|(j, v)| v.counted.filter(|c| c.0 as usize == j + 1));
        if let Some((n, _)) = inner {
            // What is known in every lap of the loop is known after any of
            // them: only of words it does not change.
            for v in &path[k..k + n as usize] {
                let written = destinations(Op::lower(v.instruction)?);
                for r in 0..16 { if written & 1 << r != 0 { rename.known[r] = Bits::default(); } }
            }
            first = micros.len();
        }
        let (tops, guards, sets, extra) = (rename.tops.len(), rename.guards.len(), rename.sets.len(), rename.extra.len());
        let op = rename.rename(k as u32, v)?;
        let m = Micro {
            next: v.next, op, taken: v.successor != v.next, dirty: if rename.tops.len() > tops { PF | AF } else { 0 }, keeps: false,
            guard: rename.guards.get(guards).map(|&(_, cc, held)| (cc, held)),
            sets: rename.sets.get(sets).map(|s| (s.1, s.2)),
            clobbered: if v.call.is_some() { CLOBBERED } else { rename.lost },
        };
        let steers = matches!(op, Op::Branch { cc: Some(_), .. }) || k + 1 == path.len();
        if steers || m.guard.is_some() || m.sets.is_some() || m.clobbered != 0 || !matches!(op, Op::Nop | Op::Branch { .. }) { micros.push(m); }
        for &(_, op, keeps) in &rename.extra[extra..] {
            let dirty = if keeps { op.written_arithmetic_flags() } else { 0 };
            micros.push(Micro { op, dirty, keeps, guard: None, sets: None, clobbered: 0, ..m });
        }
        if v.counted.is_some() { ends.push((first, micros.len())); }
    }
    Some((micros, ends))
}

/// The registers an operation writes whole, without reading them first.
fn replaced(op: Op) -> u16 {
    sources(op).map_or(0, |s| destinations(op) as u16 & !s)
}

/// Nothing reads a clobbered register before the lap writes it again.
/// The state that crosses the backedge is found by going around twice.
fn rewritten(micros: &[Micro]) -> bool {
    let mut stale = 0u16;
    for _ in 0..2 {
        for m in micros {
            let whole = replaced(m.op);
            if m.op.registers() & !whole & stale != 0 { return false; }
            stale = stale & !whole | m.clobbered;
        }
    }
    true
}

/// Every flag an operation reads was written before it in the same lap,
/// and holds what the guest's flag holds.
fn tested(micros: &[Micro]) -> bool {
    let mut dirty = ARITHMETIC;
    micros.iter().all(|m| {
        let read = m.op.read_flags() | m.guard.map_or(0, |(cc, _)| crate::arch::x86::FlagTest::for_condition(cc).mask());
        let clean = read & dirty == 0;
        dirty = dirty & !m.op.written_arithmetic_flags() | m.dirty;
        clean
    })
}

/// The operations at addresses of their own: a branch the lap takes
/// lands past a gap, and one it does not take leaves the tape.
fn lay(micros: &[Micro]) -> Option<Vec<Step>> {
    const HEAD: u64 = 0x1000;
    let mut at = HEAD;
    micros.iter().enumerate().map(|(k, m)| {
        let pc = at;
        at += 1;
        let op = match m.op {
            Op::Branch { cc, .. } => {
                let displacement = if k + 1 == micros.len() { HEAD.wrapping_sub(at) as i64 }
                    else if m.taken { at += 1; 1 }
                    else { 1 << 40 };
                Op::Branch { cc, displacement }
            }
            // The original address is known; the new one means nothing.
            Op::Address(w, d, a) if a.rip => {
                if a.index.is_some() { return None; }
                Op::Move(w, d, Operand::Immediate(m.next.wrapping_add(a.displacement as i64 as u64) & w.mask()))
            }
            op => op,
        };
        let op = normalize(op.instruction())?;
        let step = Step::new(k as u32, pc, 1, op);
        Some(match m.guard { Some((cc, held)) => step.guarded(cc, held), None => step })
    }).collect()
}

/// A register inside an inner loop, in terms of the registers at the
/// loop's start: a known word, or a sum of multiples of them. A narrow
/// sum is reduced to its low 32 bits.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Value {
    Known(u64),
    Sum { terms: [u64; 16], constant: u64, narrow: bool },
}

impl Value {
    pub(super) fn start(r: usize) -> Self {
        let mut terms = [0; 16];
        terms[r] = 1;
        Self::Sum { terms, constant: 0, narrow: false }
    }
    /// The word an operation of width `w` reads, as a sum before reduction.
    pub(super) fn read(self, w: Width) -> Option<([u64; 16], u64)> {
        match self {
            Self::Known(v) => Some(([0; 16], v & w.mask())),
            Self::Sum { narrow: true, .. } if w == Width::Qword => None,
            Self::Sum { terms, constant, .. } => Some((terms, constant)),
        }
    }
}

/// Evaluate one operation. Where every input is known it runs on `cpu`;
/// otherwise its result is a sum and its flags are unknown.
pub(super) fn evaluate(m: &Micro, state: &mut [Value; 16], cpu: &mut Cpu, flags: &mut u64) -> Option<()> {
    let known = |mask: u16, state: &[Value; 16]| (0..16).all(|r| mask >> r & 1 == 0 || matches!(state[r], Value::Known(_)));
    let tests = |cc| crate::arch::x86::FlagTest::for_condition(cc).mask();
    if let Some((cc, held)) = m.guard && (tests(cc) & !*flags != 0 || cpu.condition(cc) != held) { return None; }
    if let Some((changed, to)) = m.sets {
        cpu.flags = cpu.flags & !changed | to & changed;
        *flags |= changed;
        return Some(());
    }
    match m.op {
        Op::Nop => return Some(()),
        Op::Branch { cc: None, .. } => return Some(()),
        Op::Branch { cc: Some(cc), .. } => return (tests(cc) & !*flags == 0 && cpu.condition(cc) == m.taken).then_some(()),
        Op::Jump(_) => return None,
        _ => {}
    }
    let written = m.written();
    let whole = replaced(m.op);
    if m.op.read_flags() & !*flags == 0 && known(m.op.registers() & !whole, state) {
        let kept = cpu.flags;
        m.op.apply_with(cpu, m.next, 0);
        if m.keeps { cpu.flags = kept; } else { *flags = (*flags | written) & !m.dirty; }
        for r in 0..16 { if destinations(m.op) & 1 << r != 0 { state[r] = Value::Known(cpu.registers[r]); } }
        return Some(());
    }
    let register = |r: u8, w| state[usize::from(r)].read(w);
    let operand = |o: Operand, w: Width| match o {
        Operand::Register(r) => register(r.index, w),
        Operand::Immediate(v) => Some(([0; 16], v & w.mask())),
        Operand::Memory(_) => None,
    };
    let join = |a: ([u64; 16], u64), k: u64, b: ([u64; 16], u64)| {
        let mut terms = a.0;
        for (t, u) in terms.iter_mut().zip(b.0) { *t = t.wrapping_add(k.wrapping_mul(u)); }
        (terms, a.1.wrapping_add(k.wrapping_mul(b.1)))
    };
    let zero = ([0; 16], 0);
    let one = ([0; 16], 1);
    let (w, d, sum) = match m.op {
        Op::Move(w, d, v) => (w, d, operand(v, w)?),
        Op::Address(w, d, a) if !a.rip => {
            let base = a.base.map_or(Some(zero), |b| register(b, w))?;
            let index = a.index.map_or(Some(zero), |x| register(x, w))?;
            (w, d, join(join(base, 1 << a.scale, index), a.displacement as i64 as u64, one))
        }
        Op::Product(w, d, a, b) => {
            let (a, b) = (operand(a, w)?, operand(b, w)?);
            let (a, k) = if b.0 == [0; 16] { (a, b.1) } else if a.0 == [0; 16] { (b, a.1) } else { return None };
            (w, d, join(zero, k, a))
        }
        Op::Arithmetic(op, w, d, v) => {
            let a = register(d.index, w)?;
            (w, d, match op {
                Alu::Add => join(a, 1, operand(v, w)?),
                Alu::Sub => join(a, u64::MAX, operand(v, w)?),
                Alu::Inc => join(a, 1, one),
                Alu::Dec => join(a, u64::MAX, one),
                Alu::Neg => join(zero, u64::MAX, a),
                Alu::Not => join(join(zero, u64::MAX, a), u64::MAX, one),
                // The flags of a test are unknown, its operands unchanged.
                Alu::Compare | Alu::Test => { *flags &= !written; return Some(()); }
                _ => return None,
            })
        }
        Op::Exchange(Width::Qword, a, b) => {
            state.swap(usize::from(a.index), usize::from(b.index));
            cpu.registers.swap(usize::from(a.index), usize::from(b.index));
            return Some(());
        }
        _ => return None,
    };
    *flags &= !written;
    let narrow = match w { Width::Qword => false, Width::Dword => true, _ => return None };
    let r = usize::from(d.index);
    state[r] = if sum.0 == [0; 16] { Value::Known(sum.1 & w.mask()) } else { Value::Sum { terms: sum.0, constant: sum.1, narrow } };
    if let Value::Known(v) = state[r] { cpu.registers[r] = v; }
    Some(())
}

/// The lap with everything computed that its claims decide. Operations
/// become one affine map up to each one that must stay: one that no sum
/// holds, a branch on unknown flags, and what wrote those flags. An inner
/// loop with a known count leaves nothing of its laps.
fn reduce(micros: &[Micro], claims: &[Bits; 16], scratch: Option<u8>) -> Option<Vec<Micro>> {
    const FLAGS: [u64; 6] = [1, 4, 16, 64, 128, 2048];
    let mut stays = vec![false; micros.len()];
    *stays.last_mut()? = true;
    let mut count = 1;
    'pass: while count <= STEPS {
        let start: [Value; 16] = std::array::from_fn(|r| if claims[r].full() { Value::Known(claims[r].value) } else { Value::start(r) });
        // `held` is what the registers of the tape hold now.
        let (mut state, mut held) = (start, start);
        let mut cpu = Cpu::default();
        for (word, bits) in cpu.registers.iter_mut().zip(claims) { *word = bits.value; }
        let (mut flags, mut writer) = (0, [None::<usize>; 6]);
        let mut out = Vec::new();
        for (k, m) in micros.iter().enumerate() {
            let before = flags;
            let done = !stays[k] && evaluate(m, &mut state, &mut cpu, &mut flags).is_some();
            let written = m.written();
            if !done {
                // Nothing on the tape could give these flags.
                if m.sets.is_some() { return None; }
                let mut again = false;
                if !stays[k] { (stays[k], again, count) = (true, true, count + 1); }
                let read = m.op.read_flags() | m.guard.map_or(0, |(cc, _)| crate::arch::x86::FlagTest::for_condition(cc).mask());
                for (bit, &w) in FLAGS.iter().zip(&writer) {
                    // Flags of an earlier lap are nobody's to read.
                    if read & bit != 0 && !stays[w?] { (stays[w?], again, count) = (true, true, count + 1); }
                }
                if again { continue 'pass; }
                emit(&state, &held, scratch, *m, &mut out)?;
                out.push(*m);
                for (r, v) in state.iter_mut().enumerate() {
                    if !matches!(v, Value::Known(_)) { *v = Value::start(r); }
                }
                held = state;
                // A kept operation on known words has a known result.
                flags = before;
                if evaluate(m, &mut state, &mut cpu, &mut flags).is_none() || state.iter().zip(&held).any(|(a, b)| a != b && !matches!(a, Value::Known(_))) {
                    state = held;
                    for (r, v) in state.iter_mut().enumerate() { if destinations(m.op) & 1 << r != 0 { *v = Value::start(r); } }
                    flags = before & !written;
                }
                held = state;
            }
            for (bit, w) in FLAGS.iter().zip(&mut writer) { if written & bit != 0 { *w = Some(k); } }
            if out.len() > STEPS { return None; }
        }
        return Some(out);
    }
    None
}

/// The operations that take each register to its value. A register is
/// written once no other value still needs its old word.
fn emit(state: &[Value; 16], held: &[Value; 16], scratch: Option<u8>, from: Micro, out: &mut Vec<Micro>) -> Option<()> {
    let register = |r: usize| Register { index: r as u8, high: false };
    let mut push = |op: Op| out.push(Micro { op, dirty: op.written_arithmetic_flags(), keeps: true, guard: None, sets: None, clobbered: 0, taken: false, ..from });
    let mut left: Vec<usize> = (0..16).filter(|&r| matches!(state[r], Value::Sum { .. }) && state[r] != Value::start(r)).collect();
    while !left.is_empty() {
        let free = left.iter().position(|&r| left.iter().all(|&o| o == r
            || !matches!(state[o], Value::Sum { terms, .. } if terms[r] != 0)))?;
        let r = left.remove(free);
        let Value::Sum { terms, constant, narrow } = state[r] else { unreachable!() };
        let w = if narrow { Width::Dword } else { Width::Qword };
        let plus = |x: usize, scale: u8, displacement: i32| Op::Address(w, register(r), Address {
            base: Some(r as u8), index: (x < 16).then_some(x as u8), scale, displacement, rip: false, segment: Segment::Flat, narrow: false,
        });
        let d = register(r);
        match terms[r] & w.mask() {
            0 => push(Op::Move(w, d, Operand::Immediate(0))),
            1 => {}
            k => push(Op::Product(w, d, Operand::Register(d), Operand::Immediate(k))),
        }
        for x in (0..16).filter(|&x| x != r) {
            let k = terms[x] & w.mask();
            if k == 0 { continue; }
            if k <= 8 && k.is_power_of_two() {
                push(plus(x, k.trailing_zeros() as u8, 0));
            } else {
                let t = scratch?;
                push(Op::Product(w, register(t.into()), Operand::Register(register(x)), Operand::Immediate(k)));
                push(plus(t.into(), 0, 0));
            }
        }
        let k = constant & w.mask();
        match i32::try_from(k as i64) {
            // The addition also reduces a sum that is one old word.
            Ok(k) => if k != 0 || narrow { push(plus(16, 0, k)) },
            Err(_) => {
                let t = scratch?;
                push(Op::Move(w, register(t.into()), Operand::Immediate(k)));
                push(plus(t.into(), 0, 0));
            }
        }
    }
    for r in 0..16 {
        if let Value::Known(v) = state[r] && held[r] != state[r] {
            push(Op::Move(Width::Qword, register(r), Operand::Immediate(v)));
        }
    }
    Some(())
}
