//! Initial, immutable direct control flow. Discovery is by PC, not by byte
//! ownership: an instruction may start inside another instruction. The local
//! decoder interns equal byte strings. A straight run can represent many
//! distinct PCs with one instruction and a verified repetition count.
//! This is not a trace: both successors are scheduled before any CPU runs.
use super::*;
use crate::{
    arch::x86::Cpu,
    cache::preparation_records::{self, RuleRecord},
    mem::Memory,
    jit::region::Operation,
    exec::rules::{RuleStore, Work},
    arch::x86::decode::{Address, RULE_SEQ},
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod register_span;
use register_span::{Reached, RegisterSpans};
mod latch;
mod resident;

const LIMIT: usize = 4096;

// Relative function zero is the checked load; 1..=N are block entries.
// Only those first N definitions occupy the table. Private callees follow.
// Fixed-width function relocations let the two containers use the very
// same emitted bodies. Neither wrapping nor owner binding runs a decoder.
#[derive(Default)]
pub(crate) struct Object {
    pub count: u32,
    pub definitions: u32,
    pub records: Vec<u8>,
    code: Vec<u8>,
    fixes: Vec<u32>,
}
fn lowers(i: Instruction) -> bool {
    pure_or_guarded(i) || matches!(i, Instruction::Alu(Alu::Not, _, Operand::Register(_), _))
}
fn successors(pc: u64, record: RuleRecord) -> [Option<u64>; 2] {
    let next = pc.wrapping_add(u64::from(record.rule.length));
    match record.rule.instruction {
        Instruction::Jump(d) => [Some(next.wrapping_add(d as u64)), None],
        Instruction::Branch(_, d) => [Some(next), Some(next.wrapping_add(d as u64))],
        Instruction::Syscall => [Some(next), None],
        _ if record.rule.flags & RULE_SEQ != 0 => [Some(next), None],
        _ => [None, None],
    }
}
// A cycle containing a resident-only operation must keep all its edges
// visible to the existing region builder (e.g. a vector or byte-copy loop).
// Iterative two-pass SCCs keep overlapping starts distinct and bound the
// native stack even for a long chain ending in a back edge.
#[inline(never)]
fn mixed_cycles(graph: &BTreeMap<u64, RuleRecord>) -> BTreeSet<u64> {
    let mut blocked = BTreeSet::new();
    if graph.values().all(|r| lowers(r.rule.instruction)) {
        return blocked;
    }
    let mut reverse = BTreeMap::<u64, Vec<u64>>::new();
    let mut order = Vec::new();
    let mut stack = Vec::new();
    let mut seen = BTreeSet::new();
    for &start in graph.keys() {
        stack.push((start, false));
        while let Some((pc, finish)) = stack.pop() {
            if finish {
                order.push(pc);
                continue;
            }
            if !seen.insert(pc) {
                continue;
            }
            stack.push((pc, true));
            for to in successors(pc, graph[&pc]).into_iter().flatten() {
                if graph.contains_key(&to) {
                    reverse.entry(to).or_default().push(pc);
                    stack.push((to, false));
                }
            }
        }
    }
    let mut component = Vec::new();
    for start in order.into_iter().rev() {
        if !seen.remove(&start) {
            continue;
        }
        component.clear();
        component.push(start);
        let mut i = 0;
        let mut mixed = false;
        while i < component.len() {
            let pc = component[i];
            i += 1;
            mixed |= !lowers(graph[&pc].rule.instruction);
            if let Some(incoming) = reverse.get(&pc) {
                component.extend(incoming.iter().copied().filter(|p| seen.remove(p)));
            }
        }
        if mixed && component.len() > 1 {
            blocked.extend(component.iter().copied());
        }
    }
    blocked
}

fn put(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}
fn word(input: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(input.split_off(..4)?.try_into().ok()?))
}
fn index(value: u32) -> [u8; 5] {
    let group = |n| ((value >> n) as u8) | 128;
    [
        group(0),
        group(7),
        group(14),
        group(21),
        (value >> 28) as u8,
    ]
}
/// The back edges whose loops are proved. A host with compiled laps
/// advances such a loop any number of laps in one step, where an entry
/// body would still run every lap.
#[inline(never)]
fn proved_loops(graph: &BTreeMap<u64, RuleRecord>) -> BTreeSet<u64> {
    use crate::jit::region::{Exit, ExitKind, Plan, Target};
    let mut proved = BTreeSet::new();
    for (&pc, record) in graph {
        let Instruction::Branch(_, d) = record.rule.instruction else { continue };
        let head = pc.wrapping_add(u64::from(record.rule.length)).wrapping_add(d as u64);
        if head > pc { continue; }
        let body: Vec<_> = graph.range(head..=pc).map(|(&pc, r)| (pc, r.rule)).collect();
        if body.len() > crate::jit::region::OBSERVED_LIMIT { continue; }
        let at = |target: u64| match body.binary_search_by_key(&target, |r| r.0) {
            Ok(i) => Target::Inside(i as u32),
            Err(_) => Target::Outside(Exit { pc: target, kind: ExitKind::Cold }),
        };
        let operations = body.iter().map(|&(pc, rule)| {
            let next = pc + u64::from(rule.length);
            let (taken, fallthrough) = match rule.instruction {
                Instruction::Branch(_, d) | Instruction::Jump(d) | Instruction::Call(d) =>
                    (at(next.wrapping_add(d as u64)), at(next)),
                _ => (at(next), Target::Outside(Exit { pc: next, kind: ExitKind::Cold })),
            };
            Operation { pc, rule, taken, fallthrough }
        }).collect();
        let plan = Plan { entry: head, operations, dependencies: Vec::new(), handoffs: 0, fanout: Vec::new(), tree: false };
        if crate::exec::stream::Lap::at(&plan, body.len() - 1).is_some_and(|lap| lap.solved()) {
            proved.insert(pc);
        }
    }
    proved
}

impl Object {
    pub fn discover(memory: &Memory, entry: u64) -> Self {
        let image = memory.address_view();
        let mut seen = BTreeSet::from([entry]);
        let mut todo = VecDeque::from([entry]);
        let mut trie = RuleStore::default();
        let mut work = Work::default();
        let mut graph = BTreeMap::new();
        let mut has_backedge = false;
        let mut frontier = BTreeSet::new();
        while let Some(pc) = todo.pop_front() {
            // A missing/dead/unsupported destination cannot fault the current
            // instruction. It remains a precise exit at that PC, if ever taken.
            // A page may end in zeroes past PT_LOAD. Such padding is not
            // part of the immutable input; a real transfer there keeps the
            // resident page semantics instead of discovering padding as code.
            if image.resolve(pc, 1, crate::mem::EXECUTE).is_none() {
                continue;
            }
            let Ok(hit) = trie.resolve(memory, pc, &mut work) else {
                continue;
            };
            let record = trie.record_copy(hit.id);
            if !record.shareable() {
                // The current owner resolves this exact PC on the scalar path.
                // Even non-lowered exits would otherwise enter the packet.
                frontier.insert(pc);
                continue;
            }
            graph.insert(pc, record);
            let outgoing = successors(pc, record);
            for next in outgoing.into_iter().flatten() {
                // Record the edge once, including a self-loop or an already
                // discovered target. A repetition contains only forward steps.
                has_backedge |= next <= pc;
                if !seen.contains(&next) {
                    if seen.len() == LIMIT {
                        frontier.insert(next);
                    } else {
                        seen.insert(next);
                        todo.push_back(next);
                    }
                }
            }
        }
        let blocked = if has_backedge { mixed_cycles(&graph) } else { BTreeSet::new() };
        let proved = if has_backedge { proved_loops(&graph) } else { BTreeSet::new() };
        let mut ids = BTreeMap::new();
        for (&pc, r) in &graph {
            if lowers(r.rule.instruction) && !blocked.contains(&pc) {
                ids.insert(pc, ids.len() as u32 + 1);
            }
        }
        let count = ids.len() as u32;
        let mut out = Self {
            count,
            ..Default::default()
        };
        // Reuse a single body buffer. A canonical body length precedes every
        // body; adjust only this body's relocations after its length is known.
        let mut b = Bytes::default();
        let mut code = Bytes::default();
        let mut records = Vec::new();
        let mut edges = 0;
        let mut latches = latch::Bodies::default();
        for (&pc, &record) in &graph {
            let id = ids.get(&pc).copied();
            let encoded = preparation_records::record_bytes(&record);
            records.extend_from_slice(&pc.to_le_bytes());
            records.push(u8::from(id.is_some()));
            put(&mut records, encoded.len() as u32);
            records.extend_from_slice(&encoded);
            if id.is_none() { continue; }
            b.0.clear();
            let first_fix = out.fixes.len();
            emit(&mut b, pc, record, Some(&mut out.fixes));
            let [next, taken] = successors(pc, record);
            // Forward-only transfers can pass the remaining grant directly.
            let straight = taken.is_none() && next.is_some_and(|p| p > pc);
            if !straight {
                b.0.extend_from_slice(&[0x20, 1, 0x41, 1, 0x6b, 0x21, 1]);
            }
            let mut edge = |b: &mut Bytes, dest, latch_rule| {
                if let Some(&id) = ids.get(&dest) {
                    edges += 1;
                    // Return the first taken back edge to the optional hosted
                    // specialization policy. Bare roots never take this cut.
                    if dest <= pc {
                        b.0.extend_from_slice(&[0x20, 0, 0x28, 2, 16, 0x04, 0x40]);
                        b.local(0);
                        b.i64(pc);
                        store(b, 24);
                        leave(b, dest);
                        b.op(0x0b);
                        // A hosting owner advances a proved loop by its lap.
                        if proved.contains(&pc) {
                            b.0.extend_from_slice(&[0x20, 0, 0x28, 2, 32, 0x04, 0x40]);
                            b.local(0);
                            b.i64(dest);
                            store(b, 40);
                            b.local(0);
                            b.i64(pc);
                            store(b, 48);
                            leave(b, dest);
                            b.op(0x0b);
                        }
                        if let Some(rule) = latch_rule && dest < pc {
                            latches.emit(
                                b, &graph, &ids, dest, pc, rule,
                                Some(&mut out.fixes),
                            );
                        }
                    }
                    b.local(0);
                    b.local(1);
                    if straight {
                        b.i32(1);
                        b.op(0x6b);
                    }
                    b.op(0x12); // return_call: loops consume no host stack.
                    out.fixes.push(b.0.len() as u32);
                    b.0.extend_from_slice(&index(id));
                } else {
                    if straight {
                        b.0.extend_from_slice(&[0x20, 1, 0x41, 1, 0x6b, 0x21, 1]);
                    }
                    leave(b, dest);
                }
            };
            if let Instruction::Branch(cc, _) = record.rule.instruction {
                condition(&mut b, cc);
                b.0.extend_from_slice(&[0x04, 0x40]);
                edge(&mut b, taken.unwrap(), (cc == 5).then_some(&record.rule));
                b.op(0x0b);
            }
            edge(&mut b, next.unwrap(), None);
            b.op(0x0b);
            code.u(b.0.len() as u64);
            for fix in &mut out.fixes[first_fix..] {
                *fix += code.0.len() as u32;
            }
            code.0.extend_from_slice(&b.0);
        }
        out.definitions = out.count + latches.append(&mut code);
        out.code = code.0;
        let metrics = [
            graph.len() as u32,
            work.fetched as u32,
            work.decoded as u32,
            out.count,
            edges,
            out.code.len() as u32,
        ];
        for n in metrics {
            put(&mut out.records, n);
        }
        put(&mut out.records, frontier.len() as u32);
        for pc in frontier {
            out.records.extend_from_slice(&pc.to_le_bytes());
        }
        out.records.extend_from_slice(&records);
        out
    }
    pub fn link(&self, first: u32, read: u32) -> Option<Vec<u8>> {
        let mut code = self.code.clone();
        for &fix in &self.fixes {
            let slot = code.get_mut(fix as usize..)?.first_chunk_mut::<5>()?;
            let mut id = 0u32;
            for &b in slot.iter().rev() {
                id = (id << 7) | u32::from(b & 127);
            }
            if id > self.definitions {
                return None;
            }
            *slot = index(if id == 0 {
                read
            } else {
                first.checked_add(id - 1)?
            });
        }
        Some(code)
    }
    // The portable fixed image links this peer into each owner.
    // An active element segment fills only the fresh range reserved for it.
    fn append_module(&self, wasm: &mut Bytes) {
        wasm.0.extend_from_slice(b"\0asm\x01\0\0\0");
        wasm.section(
            1,
            Bytes::from(vec![
                2, 0x60, 4, 0x7f, 0x7e, 0x7f, 0x7f, 1, 0x7f, 0x60, 2, 0x7f, 0x7f, 1, 0x7f,
            ]),
        );
        let mut imports = Bytes::from(vec![4]);
        for (name, desc) in [
            ("read", &[0, 0][..]),
            ("table", &[1, 0x70, 0, 0]),
            ("memory", &[2, 0, 0]),
            ("base", &[3, 0x7f, 0]),
        ] {
            imports.name("entry");
            imports.name(name);
            imports.0.extend_from_slice(desc);
        }
        wasm.section(2, imports);
        let mut functions = Bytes::default();
        functions.u(self.definitions.into());
        functions
            .0
            .extend(std::iter::repeat_n(1, self.definitions as usize));
        wasm.section(3, functions);
        let mut elements = Bytes::from(vec![1, 0, 0x23, 0, 0x0b]);
        elements.u(self.count.into());
        for id in 1..=self.count {
            elements.u(id.into());
        }
        wasm.section(9, elements);
        // A nonempty code section is a ULEB function count and the bodies.
        let count_bytes = self.definitions.ilog2() / 7 + 1;
        wasm.byte(10);
        wasm.u(u64::from(count_bytes) + self.code.len() as u64);
        wasm.u(self.definitions.into());
        // All metadata is complete; only the exact body bytes remain.
        wasm.0.reserve_exact(self.code.len());
        wasm.0.extend_from_slice(&self.code);
    }
    pub(crate) fn discovery_work(&self) -> [u32; 7] {
        std::array::from_fn(|i| {
            u32::from_le_bytes(self.records[4 * i..4 * i + 4].try_into().unwrap())
        })
    }

    pub fn packet(&self) -> Vec<u8> {
        let header = 4 * size_of::<u32>();
        let fix_bytes = std::mem::size_of_val(self.fixes.as_slice());
        let raw = header + self.records.len() + fix_bytes + self.code.len();
        let mut out = Vec::with_capacity(raw);
        put(&mut out, self.count);
        put(&mut out, self.records.len() as u32);
        put(&mut out, self.fixes.len() as u32);
        put(&mut out, self.code.len() as u32);
        out.extend_from_slice(&self.records);
        for &fix in &self.fixes {
            put(&mut out, fix);
        }
        out.extend_from_slice(&self.code);
        let mut packet = Bytes::from(out);
        if self.count != 0 {
            self.append_module(&mut packet);
        }
        packet.0
    }
    pub fn unpack(mut input: &[u8]) -> Option<Self> {
        let count = word(&mut input)?;
        let n = word(&mut input)? as usize;
        let k = word(&mut input)? as usize;
        let l = word(&mut input)? as usize;
        if count > LIMIT as u32 || k > LIMIT * 3 {
            return None;
        }
        let records = input.split_off(..n)?.to_vec();
        let fixes = (0..k)
            .map(|_| word(&mut input))
            .collect::<Option<Vec<_>>>()?;
        if l != input.len() { return None; }
        let definitions = crate::host::definition_count(input).ok()?;
        // Each helper requires its own distinct ADD/SUB, DEC and JNZ.
        if definitions < count || definitions - count > count / 3 { return None; }
        Some(Self {
            count,
            definitions,
            records,
            fixes,
            code: input.to_vec(),
        })
    }
}

fn store(b: &mut Bytes, at: u32) {
    b.op(0x37);
    b.u(3);
    b.u(at.into());
}
fn leave(b: &mut Bytes, pc: u64) {
    b.local(CPU);
    b.i64(pc);
    store(b, 128);
    b.local(1);
    b.op(0x0f);
}
fn addr_mask(a: Address) -> u32 {
    a.base
        .into_iter()
        .chain(a.index)
        .fold(0, |m, r| m | (1 << r))
}
fn mask(src: Operand) -> u32 {
    match src {
        Operand::Register(r) => 1 << r.index,
        Operand::Memory(a) => addr_mask(a),
        Operand::Immediate(_) => 0,
    }
}
fn load_registers(b: &mut Bytes, mut regs: u32) {
    while regs != 0 {
        let r = regs.trailing_zeros();
        b.load(8 * r);
        b.set(REGS + r);
        regs &= regs - 1;
    }
}
fn prologue(b: &mut Bytes) {
    b.0.extend_from_slice(&[4, 17, 0x7e, 1, 0x7f, 7, 0x7e, 4, 0x7f]);
    b.0.extend_from_slice(&[0x20, 0, 0x28, 2, 0]);
    b.set(CPU);
}
fn emit(b: &mut Bytes, pc: u64, record: RuleRecord, fixes: Option<&mut Vec<u32>>) {
    let rule = record.rule;
    let op = rule.instruction;
    prologue(b);
    b.0.extend_from_slice(&[0x20, 1, 0x45, 0x04, 0x40]);
    leave(b, pc);
    b.op(0x0b);
    // A full immediate write has no use for the old destination value.
    if let Instruction::Mov(
        w @ (Width::Qword | Width::Dword), Operand::Register(r), Operand::Immediate(value),
    ) = op {
        b.local(CPU);
        b.i64(value & w.mask());
        store(b, u32::from(r.index) * 8);
        return;
    }
    let (mut regs, dst, flags) = match op {
        Instruction::Mov(_, Operand::Register(r), src) => (mask(src), Some(r.index), false),
        Instruction::Alu(a, _, Operand::Register(r), src) => {
            (mask(src), Some(r.index), a != Alu::Not)
        }
        Instruction::Lea(_, r, a) => (addr_mask(a), Some(r.index), false),
        Instruction::Carry(_) => (0, None, true),
        _ => (0, None, false),
    };
    if let Some(dst) = dst {
        regs |= 1 << dst;
    }
    load_registers(b, regs);
    if flags || matches!(op, Instruction::Branch(..)) {
        b.load(136);
        b.set(FLAGS);
    }
    let operation = Operation { pc, rule, taken: Target::Inside(0), fallthrough: Target::Inside(0) };
    if let Some((a, w)) = memory_operand(op) {
        // A resumed owner may have a scoped address callback. Its operand is
        // consumed by the resident fault/permission path exactly once.
        b.0.extend_from_slice(&[0x20, 0, 0x28, 2, 20, 0x45, 0x04, 0x40]);
        leave(b, pc);
        b.op(0x0b);
        b.0.extend_from_slice(&[0x20, 0, 0x28, 2, 4]);
        b.address(a, &operation, 0);
        b.i32((w.bits() / 8) as i32);
        b.0.extend_from_slice(&[0x20, 0, 0x41, 8, 0x6a, 0x10]);
        if let Some(fixes) = fixes { fixes.push(b.0.len() as u32); }
        b.0.extend_from_slice(&index(0));
        b.0.extend_from_slice(&[0x45, 0x04, 0x40]);
        leave(b, pc); // The failed load owes the precise resident fault.
        b.0.extend_from_slice(&[0x0b, 0x20, 0, 0x29, 3, 8]);
        b.set(LOADED);
    }
    if let Instruction::Alu(Alu::Not, w, d @ Operand::Register(r), _) = op {
        b.value(d, w);
        b.i64(u64::MAX);
        b.op(0x85);
        b.write(r, w);
    } else {
        emit_pure(b, &operation, 0);
    }
    if let Some(r) = dst {
        b.local(CPU);
        b.local(REGS + u32::from(r));
        store(b, u32::from(r) * 8);
    }
    if flags {
        b.local(CPU);
        b.local(FLAGS);
        store(b, 136);
    }
}

#[repr(C)]
struct Frame {
    cpu: *mut Cpu,
    memory: *mut Memory,
    scratch: u64,
    watch: u32,
    local: u32,
    edge: u64,
    hosted: u32,
    proved: u64,
    proved_end: u64,
}
enum Continuation {
    FirstHost,
    Pending(u64),
    Ready(resident::Prefix),
}
/// One immutable list of starts against one protected directory. This
/// caches only the intersection, never permission to execute code bytes.
#[derive(Default)]
pub(crate) struct Overlap(std::cell::Cell<Option<(u64, bool)>>);
impl Overlap {
    pub(crate) fn check(&self, revision: u64, inspect: impl FnOnce() -> bool) -> bool {
        if let Some((r, hit)) = self.0.get() && r == revision { return hit; }
        let hit = inspect();
        self.0.set(Some((revision, hit)));
        hit
    }
}

/// The uninstalled peer belongs to exactly this owner and start address.
#[derive(Default)]
pub(crate) struct Binding {
    first: u32,
    spans: Option<RegisterSpans>,
    overlap: Overlap,
    resident: Option<resident::Prefix>,
    continuation: Option<Continuation>,
    // The last continuation prefix. A loop around a syscall resumes at the
    // same entry each time; its bytes are proved again on every run.
    recent: Option<resident::Prefix>,
    // An entry with no prefix. Leaving a continuation out is always exact.
    barren: Option<u64>,
    entries: Vec<(u64, RuleRecord)>,
    // Proved loops, first and last address, that this owner advances by
    // their laps instead.
    proved: Vec<(u64, u64)>,
    exits: Vec<RuleRecord>,
    ranges: Vec<(u64, Vec<u8>)>,
    pub frontier: Vec<u64>,
    pub metrics: [u32; 6],
    pub enabled: bool,
    pub calls: u64,
    pub retired: u64,
    pub checked_calls: u64,
    pub checked_retired: u64,
    pub checked_exits: u64,
    pub other_span_retired: u64,
}
// Always prove the current owner's executable bytes. The proof ends at
// the next control transfer, memory effect or host boundary.
fn executable_bytes(memory: &Memory, start: u64, bytes: &[u8]) -> Option<()> {
    let mut at = 0;
    while at < bytes.len() {
        let (page, _) = memory.fetch_slice(start.checked_add(at as u64)?).ok()??;
        let n = page.len().min(bytes.len() - at);
        if page[..n] != bytes[at..at + n] {
            return None;
        }
        at += n;
    }
    Some(())
}

impl Binding {
    /// The fresh owner already has these decoded operations. It does not
    /// serialize them or instantiate another Wasm module to execute them.
    pub(crate) fn resident(memory: &Memory, pc: u64) -> Option<Self> {
        let (prefix, syscall, work) = resident::Prefix::discover(memory, pc, true)?;
        let metrics = [prefix.starts(), work.fetched as u32, work.decoded as u32, 0, 0, 0];
        Some(Self {
            first: 0,
            spans: None,
            continuation: prefix.is_open().then_some(Continuation::FirstHost),
            resident: Some(prefix),
            entries: Vec::new(),
            exits: syscall.into_iter().collect(),
            ranges: Vec::new(),
            frontier: Vec::new(),
            metrics,
            enabled: false,
            calls: 0,
            retired: 0,
            ..Self::default()
        })
    }

    pub fn new(first: u32, mut input: &[u8]) -> Option<Self> {
        let mut metrics = [0; 6];
        for n in &mut metrics {
            *n = word(&mut input)?;
        }
        if metrics[0] > LIMIT as u32 {
            return None;
        }
        let n = word(&mut input)? as usize;
        if n > 2 * LIMIT {
            return None;
        }
        let mut frontier = Vec::with_capacity(n);
        for _ in 0..n {
            frontier.push(u64::from_le_bytes(input.split_off(..8)?.try_into().ok()?));
        }
        let mut entries = Vec::new();
        let mut exits = Vec::new();
        for _ in 0..metrics[0] {
            let pc = u64::from_le_bytes(input.split_off(..8)?.try_into().ok()?);
            let id = input.split_off(..1)?[0];
            let len = word(&mut input)? as usize;
            let record = preparation_records::read_record(input.split_off(..len)?)?;
            if entries.last().is_some_and(|&(prev, _)| prev >= pc) {
                return None;
            }
            match id {
                0 => exits.push(record),
                1 if lowers(record.rule.instruction) => entries.push((pc, record)),
                _ => return None,
            }
        }
        first.checked_add(metrics[3])?;
        if !input.is_empty() || entries.len() != metrics[3] as usize {
            return None;
        }
        Some(Self {
            first,
            spans: None,
            resident: None,
            continuation: None,
            entries,
            exits,
            frontier,
            ranges: Vec::new(),
            metrics,
            enabled: false,
            calls: 0,
            retired: 0,
            ..Self::default()
        })
    }
    pub fn activate(&mut self, store: &mut RuleStore) -> bool {
        if self.enabled || !self.entries.iter().all(|(_, r)| store.learn(*r)) {
            return false;
        }
        if !self.exits.drain(..).all(|r| store.learn(r)) {
            return false;
        }
        // Each connected run of executable bytes needs only one page lookup
        // per page, including runs with overlapping instruction encodings.
        for &(pc, record) in &self.entries {
            let bytes = record.bytes.as_slice();
            if let Some((start, data)) = self.ranges.last_mut()
                && let Ok(at) = usize::try_from(pc - *start)
                && at <= data.len()
            {
                let shared = (data.len() - at).min(bytes.len());
                if data[at..at + shared] != bytes[..shared] {
                    return false;
                }
                data.extend_from_slice(&bytes[shared..]);
            } else {
                self.ranges.push((pc, bytes.to_vec()));
            }
        }
        self.enabled = true;
        true
    }
    /// Count the shortest verified register-only route to DEC; JNZ. An
    /// unproved edge or any write to even a subregister disqualifies it.
    pub fn demand(&self, cpu: &Cpu, branch: u64) -> Option<u64> {
        let first = self
            .entries
            .binary_search_by_key(&cpu.pc, |&(pc, _)| pc)
            .ok()?;
        let last = self
            .entries
            .binary_search_by_key(&branch, |&(pc, _)| pc)
            .ok()?;
        if last <= first
            || last - first >= 64
            || !matches!(
                self.entries[last].1.rule.instruction,
                Instruction::Branch(5, _)
            )
        {
            return None;
        }
        let (dec, r) = self.entries[last - 1];
        if dec + u64::from(r.rule.length) != branch {
            return None;
        }
        let (width, reg) = match r.rule.instruction {
            Instruction::Alu(Alu::Dec, w, Operand::Register(r), _)
            | Instruction::Alu(Alu::Sub, w, Operand::Register(r), Operand::Immediate(1)) => (w, r),
            _ => return None,
        };
        let range = &self.entries[first..last];
        let remaining = cpu.read(reg, width);
        let mut laps = remaining.saturating_sub(1);
        let mut costs = [0u8; 64];
        costs[range.len() - 1] = 2;
        for i in (0..range.len() - 1).rev() {
            let (pc, record) = range[i];
            let op = record.rule.instruction;
            if !register_only(op) {
                continue;
            }
            match op {
                Instruction::Jump(0) => continue,
                Instruction::Alu(Alu::Compare | Alu::Test, ..) => {}
                Instruction::Mov(_, Operand::Register(r), _)
                | Instruction::Lea(_, r, _)
                | Instruction::Alu(_, _, Operand::Register(r), _)
                    if r.index == reg.index =>
                {
                    continue;
                }
                _ => {}
            }
            let cost = |pc| {
                range
                    .binary_search_by_key(&pc, |&(p, _)| p)
                    .ok()
                    .map_or(0, |k| costs[k])
            };
            let [next, taken] = successors(pc, record);
            let mut n = cost(next?);
            if let Some(taken) = taken {
                n = n.min(cost(taken));
            }
            // CMP counter,imm; JE outside cannot leave until the descending
            // counter reaches imm. Charge only laps strictly before then.
            // Prove the pair at CMP, never at JE: another edge may enter JE
            // with unrelated flags. Such an edge still has zero proved cost.
            if n == 0
                && let Instruction::Alu(Alu::Compare, w, Operand::Register(r), Operand::Immediate(v)) = op
                && w == width && r == reg
                && let (at, jump) = range[i + 1]
                && at == next?
                && matches!(jump.rule.instruction, Instruction::Branch(4, _))
                && let [Some(resume), Some(exit)] = successors(at, jump)
                && exit > branch && cost(resume) != 0
            {
                let stop = v & width.mask();
                if stop <= remaining {
                    laps = laps.min(remaining - stop);
                }
                n = cost(resume) + 1;
            }
            if n != 0 {
                costs[i] = n + 1;
            }
        }
        Some(laps.saturating_mul(u64::from(costs[0])))
    }

    /// Only a genuinely completed syscall can give this owner a new
    /// continuation. Unvisited code after it is not prepared at launch.
    pub(crate) fn completed_syscall(&mut self, at: u64, next: u64) {
        if self.enabled
            && (matches!(self.continuation, Some(Continuation::FirstHost))
                || self.resident.as_ref().is_some_and(|p| p.ends_at(at))
                || matches!(&self.continuation, Some(Continuation::Ready(p)) if p.ends_at(at))
                || self.frontier.binary_search(&next).is_ok())
        {
            if let Some(Continuation::Ready(p)) = self.continuation.replace(Continuation::Pending(next)) {
                self.recent = Some(p);
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn resume(&mut self, cpu: &mut Cpu, memory: &Memory, left: u32, work: &mut Work,
    ) -> Option<u32> {
        if matches!(self.continuation, Some(Continuation::Pending(pc)) if pc == cpu.pc) {
            self.continuation = None;
            if let Some(prefix) = self.recent.take_if(|p| p.entry() == cpu.pc) {
                self.continuation = Some(Continuation::Ready(prefix));
            } else if self.barren != Some(cpu.pc) {
                match resident::Prefix::discover(memory, cpu.pc, false) {
                    Some((prefix, _, measured)) => {
                        work.fetched += measured.fetched;
                        work.decoded += measured.decoded;
                        work.rule_hits += measured.rule_hits;
                        // The certified prefix retires nothing at its boundary.
                        // Resolve the final syscall only if execution actually
                        // reaches it; this grant need not re-import its rule.
                        self.continuation = Some(Continuation::Ready(prefix));
                    }
                    None => self.barren = Some(cpu.pc),
                }
            }
        }
        match self.continuation.as_ref()? {
            Continuation::FirstHost | Continuation::Pending(_) => None,
            Continuation::Ready(prefix) => self.apply_prefix(prefix, cpu, memory, left),
        }
    }

    pub(crate) fn has_certified_span(&self, pc: u64) -> bool {
        if !self.enabled { return false; }
        match &self.continuation {
            None => self.resident.as_ref().is_some_and(|p| p.pure_host_prefix() && p.contains_boundary(pc)),
            Some(Continuation::Pending(at)) => *at == pc,
            Some(Continuation::Ready(p)) => p.pure_host_prefix() && p.contains_boundary(pc),
            Some(Continuation::FirstHost) => false,
        }
    }

    pub(crate) fn next_grant(&self, cpu: &Cpu, memory: &Memory, index: &crate::mem::index::SpanIndex) -> u32 {
        if !self.enabled { return 0; }
        let Some(Reached::Checked(cut)) = self.spans.as_ref().and_then(|p| p.at(cpu.pc)) else { return 0 };
        let Ok(current) = cut.authorize(memory, index, cpu) else { return 0 };
        crate::exec::checked_cut::next_grant(current, cpu)
    }

    /// Entry dispatch always precedes a graph successor, including a
    /// refusal or a pending continuation left by an actual host call.
    pub(crate) fn claims(&self, pc: u64) -> bool {
        if !self.enabled { return false; }
        if self.spans.as_ref().is_some_and(|spans| spans.at(pc).is_some()) { return true; }
        self.resident.as_ref().is_some_and(|p| p.contains_boundary(pc))
            || self.entries.binary_search_by_key(&pc, |e| e.0).is_ok() && !self.in_proved(pc)
            || match &self.continuation {
                Some(Continuation::Pending(start)) => pc == *start,
                Some(Continuation::Ready(p)) => p.contains_boundary(pc),
                _ => false,
            }
    }

    // Loops nest, so the few ranges are searched in full.
    fn in_proved(&self, pc: u64) -> bool {
        self.proved.iter().any(|&(head, end)| head <= pc && pc <= end)
    }

    pub(crate) fn has_checked_cut(&self, pc: u64) -> bool {
        self.enabled && self.spans.as_ref().is_some_and(|spans| spans.protects(pc))
    }

    pub(crate) fn protection_revision(&self) -> u64 {
        self.spans.as_ref().map_or(0, |s| s.revision)
    }

    pub(crate) fn has_protected_starts(&self) -> bool {
        self.enabled && self.spans.as_ref().is_some_and(RegisterSpans::has_protected)
    }

    pub(crate) fn remember_reached_span(
        binding: &mut Option<Box<Self>>, memory: &Memory, index: &mut crate::mem::index::SpanIndex, pc: u64,
        instruction: Instruction, work: &mut Work, known: Option<(&RuleStore, u32)>, checked: bool, state: &[u64;16],
    ) -> Result<bool, crate::exec::CutRefusal> {
        if binding.as_ref().is_some_and(|entry| !entry.enabled) { return Ok(false); }
        let Some(draft) = register_span::Draft::discover(memory, pc, instruction, work, known, checked)
            else { return Ok(false); };
        let binding = binding.get_or_insert_with(|| Box::new(Self { enabled: true, ..Self::default() }));
        binding.spans.get_or_insert_with(RegisterSpans::default).admit_at(draft, memory, index, state)
    }

    pub(crate) fn host_next(&self, memory: &Memory, pc: u64) -> Option<u64> {
        match &self.continuation {
            None => self.resident.as_ref()?.host_next(memory, pc),
            Some(Continuation::Ready(p)) => p.host_next(memory, pc),
            _ => None,
        }
    }

    fn apply_prefix(&self, prefix: &resident::Prefix, cpu: &mut Cpu, memory: &Memory, left: u32) -> Option<u32> {
        let directory = self.spans.as_ref().filter(|s| s.has_protected());
        prefix.run_until(cpu, memory, left, |first, last, step| {
            directory?.first_protected_on(first, last, step)
        })
    }

    fn run_resident(&mut self, cpu: &mut Cpu, memory: &Memory, left: u32) -> Option<u32> {
        let prefix = self.resident.as_ref()?;
        let retired = self.apply_prefix(prefix, cpu, memory, left)?;
        self.calls += 1;
        self.retired += u64::from(retired);
        Some(left - retired)
    }

    fn run_continuation(&mut self, cpu: &mut Cpu, memory: &Memory, left: u32, work: &mut Work) -> Option<u32> {
        let retired = self.resume(cpu, memory, left, work)?;
        self.calls += 1;
        self.retired += u64::from(retired);
        Some(left - retired)
    }

    pub fn run(
        &mut self,
        cpu: &mut Cpu,
        memory: &mut Memory,
        index: &crate::mem::index::SpanIndex,
        left: u32,
        watch: bool,
        hosted: bool,
        work: &mut Work,
        hot: &mut crate::exec::profile::HotLoops,
    ) -> Result<Option<(u32, u64)>, crate::exec::CutRefusal> {
        if !self.enabled || memory.is_external() {
            return Ok(None);
        }
        match self.spans.as_ref().and_then(|p| p.at(cpu.pc)) {
            Some(Reached::Refused(reason)) => {
                if !self.spans.as_ref().unwrap().owns_authority(memory, index) {
                    return Err(crate::exec::CutRefusal::Owner);
                }
                return Err(reason);
            }
            Some(Reached::Checked(cut)) => {
                // A selected cut is never passed to a resident or region evaluator.
                // Even an invalidated cut keeps its named stop at the exact PC.
                let checked = cut.authorize(memory, index, cpu)?;
                let applied = crate::exec::checked_cut::publish(checked, cpu, left)?;
                if applied.returned {
                    hot.leave();
                }
                self.calls += 1;
                self.retired += u64::from(applied.paid);
                self.checked_calls += 1;
                self.checked_retired += u64::from(applied.paid);
                self.checked_exits += u64::from(applied.exit);
                return Ok(Some((left - applied.paid, 0)));
            }
            _ => {}
        }
        if let Some(rest) = self.run_resident(cpu, memory, left) {
            return Ok(Some((rest, 0)));
        }
        if matches!(&self.continuation, Some(Continuation::Pending(_) | Continuation::Ready(_)))
            && let Some(rest) = self.run_continuation(cpu, memory, left, work)
        {
            return Ok(Some((rest, 0)));
        }
        if let Some(spans) = &self.spans
            && let Some(Reached::Other(span)) = spans.at(cpu.pc)
        {
            let Some(retired) = spans.run_other(span, cpu, memory, left, hot)? else { return Ok(None); };
            self.calls += 1;
            self.retired += u64::from(retired);
            self.other_span_retired += u64::from(retired);
            return Ok(Some((left - retired, 0)));
        }
        if hosted && self.in_proved(cpu.pc) {
            return Ok(None);
        }
        let Ok(id) = self.entries.binary_search_by_key(&cpu.pc, |&(p, _)| p) else {
            return Ok(None);
        };
        // A generated entry routes among these known operation starts.
        // Until it can report a funded boundary internally, do not invoke
        // a table containing a protected operation from another entry.
        if self.has_protected_starts() && self.overlap.check(self.protection_revision(), || {
            self.entries.iter().any(|&(pc, _)| self.has_checked_cut(pc))
        }) {
            return Ok(None);
        }
        // Only register writes and checked RAM reads occur until the next
        // owner boundary. Calls, stores and syscalls always end the grant.
        // Static bytes never confer permission to execute a different map.
        for (start, bytes) in &self.ranges {
            if executable_bytes(memory, *start, bytes).is_none() {
                return Ok(None);
            }
        }
        {
            type Entry = unsafe extern "C" fn(*mut Frame, u32) -> u32;
            // SAFETY: The trusted image builder installs contiguous typed
            // functions in the owner's table. They borrow this owner and its
            // scratch only during this synchronous, callback-free invocation.
            let slot = id as u32;
            let local = u32::from(memory.local_read_scope());
            let mut frame = Frame {
                cpu,
                memory,
                scratch: 0,
                watch: u32::from(watch),
                local,
                edge: 0,
                hosted: u32::from(hosted),
                proved: 0,
                proved_end: 0,
            };
            let f: Entry = unsafe { crate::jit::compiled(self.first + slot) };
            let remaining = unsafe { f(&mut frame, left) };
            self.calls += 1;
            let Some(retired) = left.checked_sub(remaining) else { return Ok(None); };
            self.retired += u64::from(retired);
            if frame.proved != 0 && !self.proved.contains(&(frame.proved, frame.proved_end)) {
                self.proved.push((frame.proved, frame.proved_end));
            }
            Ok(Some((remaining, frame.edge)))
        }
    }
}
