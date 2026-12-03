//! Recognize the indexed loads that feed indirect branches, and find the
//! address and bound of the table before admitting any target.

use crate::elf::Elf;
use crate::layout::successors;
use crate::program::{Block, Exit, NO};
use crate::x86::{Instruction, InstructionInfoFactory, Mnemonic, OpAccess, OpKind, Register};
use std::collections::BTreeMap;
use std::ops::Range;

/// Cap a guess when no bound for the indexed read can be recovered.
const TABLE_ENTRIES: u64 = 4096;
// Bound the work where speculative leaders make several overlapping falls.
const FALLTHROUGH_PREFIXES: usize = 16;

pub(super) fn switch_targets(elf: &Elf, blocks: &[Block], within: Range<u64>, precise: bool,
                             references: &[u64], read: &mut Vec<Instruction>, out: &mut Vec<u64>) {
    let mut flow = None;
    let mut falls = None;
    let mut candidates = Vec::new();
    let mut info = InstructionInfoFactory::new();
    for (k, b) in blocks.iter().enumerate().filter(|(_, b)| b.exit == Exit::IndirectJump) {
        b.decode(elf, read);
        if let Some(indexed) = table_read(read) {
            candidates.push((k, indexed));
        } else if precise {
            // Discovery can split one contiguous dispatch sequence at a leader
            // reached elsewhere. Recover it only over a decoded fallthrough
            // edge, never by guessing instructions before an arbitrary jump.
            let falls = falls.get_or_insert_with(|| {
                let mut to = BTreeMap::<u64, Vec<usize>>::new();
                for (i, block) in blocks.iter().enumerate() {
                    if let Exit::Fall(next) = block.exit {
                        if next == block.end() { to.entry(next).or_default().push(i); }
                    }
                }
                to
            });
            let mut pending = vec![(k, b.clone())];
            for _ in 0..FALLTHROUGH_PREFIXES {
                let Some((i, span)) = pending.pop() else { break };
                if i != k {
                    span.decode(elf, read);
                    if let Some(indexed) = relative_split_table(read, &mut info) {
                        candidates.push((i, indexed));
                        continue;
                    }
                }
                for &predecessor in falls.get(&span.start).into_iter().flatten() {
                    let before = &blocks[predecessor];
                    let mut span = span.clone();
                    span.start = before.start;
                    span.len += before.len;
                    span.count += before.count;
                    pending.push((predecessor, span));
                }
            }
        }
        for (head, indexed) in candidates.drain(..) {
            let bound = match &indexed.index {
                IndexBound::Mask(entries) => Some(*entries),
                IndexBound::Incoming(input) => bound_of(elf, blocks, blocks[head].start, input, head != k, read),
                IndexBound::Unknown => None,
            };
            let mut table = indexed.address;
            if table.is_none() && precise {
                let (pred, info) = flow.get_or_insert_with(|| (predecessors(blocks), InstructionInfoFactory::new()));
                let bases = reaching_bases(elf, blocks, pred, head, indexed.base, read, info);
                if let [address] = bases.as_slice() { table = Some(*address); }
                if bases.len() > 1 && indexed.relative {
                    // Conflicting constants can arise from overlap or different uses of the same register.
                    // Require a full bounded read-only table for exactly one of the witnessed bases.
                    let exact = match &indexed.index {
                        IndexBound::Mask(entries) if entries.is_power_of_two() => Some(*entries),
                        IndexBound::Incoming(input) => bound_of(elf, blocks, blocks[head].start, input, true, read),
                        _ => None,
                    };
                    if let Some(entries) = exact {
                        if let Some(targets) = unique_bounded_targets(elf, &bases, entries as usize) { out.extend(targets); }
                        continue;
                    }
                    if head != k {
                        let mut targets = bases.into_iter().filter_map(|base| fenced_targets(elf, base, references, &within));
                        if let Some(first) = targets.next() { if targets.next().is_none() { out.extend(first); } }
                        continue;
                    }
                }
            }
            if head != k && bound.is_none() {
                if let Some(targets) = table.and_then(|base| fenced_targets(elf, base, references, &within)) {
                    out.extend(targets);
                }
                continue;
            }
            let table = table.or_else(|| only_lea(elf, blocks, indexed.base, read));
            let Some(table) = table else { continue };
            for k in 0..bound.unwrap_or(TABLE_ENTRIES) {
                let target = if indexed.relative { elf.read_i32(table + 4 * k).map(|e| table.wrapping_add(e as i64 as u64)) }
                    else { elf.read_u64(table + 8 * k) };
                let Some(t) = target.filter(|t| elf.is_code(*t) && (bound.is_some() || within.contains(t))) else { break };
                out.push(t);
            }
        }
    }
}

struct Table {
    address: Option<u64>,
    base: Register,
    index: IndexBound,
    relative: bool,
}

fn table_read(code: &[Instruction]) -> Option<Table> {
    let (jmp, before) = code.split_last()?;
    if jmp.mnemonic() != Mnemonic::Jmp { return None; }
    let entry = |i: &Instruction, scale: u32| (i.memory_index() != Register::None && i.memory_index_scale() == scale).then(|| i.memory_index());
    let absolute = |i: &Instruction, before: &[Instruction]| {
        let index = entry(i, 8)?;
        Some(Table {address: Some(i.memory_displacement64()), base: Register::None,
            index: index_bound(before, index), relative: false})
    };
    if jmp.op0_kind() == OpKind::Memory && jmp.memory_base() == Register::None { return absolute(jmp, before); }
    if jmp.op0_kind() != OpKind::Register { return None; }
    let target = jmp.op0_register();
    let last = |p: &dyn Fn(&Instruction) -> bool, within: &[Instruction]| within.iter().rposition(p);
    if let Some(k) = last(&|i| i.mnemonic() == Mnemonic::Mov && i.op0_register() == target && i.op1_kind() == OpKind::Memory, before) {
        let i = &before[k];
        if i.memory_base() == Register::None { return absolute(i, &before[..k]); }
    }
    let a = last(&|i| i.mnemonic() == Mnemonic::Add && i.op0_register() == target && i.op1_kind() == OpKind::Register, before)?;
    let base = before[a].op1_register();
    let m = last(&|i| i.mnemonic() == Mnemonic::Movsxd && i.op0_register() == target && i.op1_kind() == OpKind::Memory
        && i.memory_base() == base && i.memory_displacement64() == 0, &before[..a])?;
    let index = entry(&before[m], 4)?;
    let address = match before[..m].iter().rev().find(|i| explicit_write(i, base)) {
        Some(i) => Some(lea(i, base)?),
        None => None,
    };
    Some(Table {address, base, index: index_bound(&before[..m], index), relative: true})
}

// Follow the actual writes to the base and target across the fallthrough.
// Unrelated instructions can be scheduled between the load, add and jump.
fn relative_split_table(code: &[Instruction], info: &mut InstructionInfoFactory) -> Option<Table> {
    let (jmp, code) = code.split_last()?;
    let target = jmp.op0_register();
    if jmp.mnemonic() != Mnemonic::Jmp || jmp.op0_kind() != OpKind::Register || target.size() != 8 { return None; }
    let add_at = code.iter().rposition(|i| writes_register(info, i, target))?;
    let add = &code[add_at];
    let base = add.op1_register();
    if add.mnemonic() != Mnemonic::Add || add.op0_register() != target || add.op1_kind() != OpKind::Register ||
        base.size() != 8 || target == base { return None; }
    let load_at = code[..add_at].iter().rposition(|i| writes_register(info, i, target))?;
    let load = &code[load_at];
    let index = load.memory_index();
    if index.size() != 8 || index == base || load.mnemonic() != Mnemonic::Movsxd ||
        load.op0_register() != target || load.op1_kind() != OpKind::Memory ||
        load.memory_base() != base || load.memory_index_scale() != 4 || load.memory_displacement64() != 0 ||
        load.segment_prefix() != Register::None {
        return None;
    }
    let address = match code[..add_at].iter().rposition(|i| writes_register(info, i, base)) {
        Some(base_at) if base_at < load_at => Some(lea(&code[base_at], base)?),
        Some(_) => return None,
        None => None,
    };
    let index = match index_bound(&code[..load_at], index) {
        bound @ IndexBound::Mask(n) if n.is_power_of_two() => bound,
        bound @ IndexBound::Incoming(_) => bound,
        _ => IndexBound::Unknown,
    };
    Some(Table {address, base, index, relative: true})
}

fn writes_register(info: &mut InstructionInfoFactory, instruction: &Instruction, register: Register) -> bool {
    info.info(instruction).used_registers().iter().any(|used|
        used.register().full_register() == register.full_register() &&
        matches!(used.access(), OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite))
}

fn lea(i: &Instruction, register: Register) -> Option<u64> {
    (i.mnemonic() == Mnemonic::Lea && i.op0_register() == register && i.is_ip_rel_memory_operand()).then(|| i.ip_rel_memory_address())
}

fn explicit_write(i: &Instruction, register: Register) -> bool {
    i.op0_kind() == OpKind::Register && i.op0_register().full_register() == register.full_register()
        && !matches!(i.mnemonic(), Mnemonic::Push | Mnemonic::Cmp | Mnemonic::Test)
}

fn small_immediate(i: &Instruction) -> Option<u64> {
    matches!(i.op1_kind(), OpKind::Immediate8 | OpKind::Immediate16 | OpKind::Immediate32 |
        OpKind::Immediate8to16 | OpKind::Immediate8to32 | OpKind::Immediate8to64 | OpKind::Immediate32to64)
        .then(|| i.immediate(1)).filter(|&n| n < TABLE_ENTRIES)
}

enum IndexBound {
    Mask(u64),
    Incoming(IndexInput),
    Unknown,
}

enum IndexInput {
    Register {name: Register, width: Option<usize>},
    Memory {address: Address, width: usize},
}

#[derive(PartialEq, Eq)]
struct Address {
    segment: Register,
    base: Register,
    index: Register,
    scale: u32,
    displacement: u64,
}

impl Address {
    fn of(i: &Instruction) -> Self {
        Self {segment: i.memory_segment(), base: i.memory_base(), index: i.memory_index(), scale: i.memory_index_scale(),
            displacement: i.memory_displacement64()}
    }
}

/// Follow copies back to the input the predecessor compared. A 32-bit copy
/// clears the high bits; a memory load at entry still sees the guarded address.
fn index_bound(before: &[Instruction], mut index: Register) -> IndexBound {
    let mut width: Option<usize> = None;
    for (position, i) in before.iter().enumerate().rev() {
        if !explicit_write(i, index) { continue; }
        let written = i.op0_register().size();
        if written < 4 { return IndexBound::Unknown; }
        if matches!(i.mnemonic(), Mnemonic::Mov | Mnemonic::Movzx) && i.op1_kind() == OpKind::Register {
            index = i.op1_register();
            let copied = written.min(index.size());
            width = Some(width.map_or(copied, |previous| previous.min(copied)));
            continue;
        }
        if position == 0 && matches!(i.mnemonic(), Mnemonic::Mov | Mnemonic::Movzx) && i.op1_kind() == OpKind::Memory {
            return IndexBound::Incoming(IndexInput::Memory {address: Address::of(i), width: i.memory_size().size()});
        }
        return if i.mnemonic() == Mnemonic::And {
            small_immediate(i).map_or(IndexBound::Unknown, |mask| IndexBound::Mask(mask + 1))
        } else { IndexBound::Unknown };
    }
    IndexBound::Incoming(IndexInput::Register {name: index, width})
}

fn predecessors(blocks: &[Block]) -> Vec<Vec<usize>> {
    let mut incoming = vec![Vec::new(); blocks.len()];
    for (block, next) in successors(blocks).into_iter().enumerate() {
        for target in next.into_iter().filter(|&target| target != NO) {
            incoming[target as usize].push(block);
        }
    }
    incoming
}

/// Only definitions that can reach this switch over direct edges are relevant.
/// Follow each predecessor at most once and stop its walk at the last write.
fn reaching_bases(elf: &Elf, blocks: &[Block], pred: &[Vec<usize>], block: usize, register: Register,
                  read: &mut Vec<Instruction>, info: &mut InstructionInfoFactory) -> Vec<u64> {
    let register = register.full_register();
    let preserved = matches!(register, Register::RBX | Register::RBP | Register::RSP |
        Register::R12 | Register::R13 | Register::R14 | Register::R15);
    let mut seen = vec![false; blocks.len()];
    let mut todo = pred[block].clone();
    let mut addresses = Vec::new();
    while let Some(k) = todo.pop() {
        if std::mem::replace(&mut seen[k], true) { continue; }
        let b = &blocks[k];
        if !preserved && matches!(b.exit, Exit::Call { .. } | Exit::IndirectCall { .. }) { continue; }
        b.decode(elf, read);
        let definition = read.iter().rev().find(|i| writes_register(info, i, register));
        if let Some(i) = definition {
            if let Some(at) = lea(i, register) {
                if !addresses.contains(&at) { addresses.push(at); }
            }
        } else {
            todo.extend_from_slice(&pred[k]);
        }
    }
    addresses
}

fn unique_bounded_targets(elf: &Elf, bases: &[u64], entries: usize) -> Option<Vec<u64>> {
    let mut found = None;
    let mut targets = Vec::new();
    for &base in bases {
        let Some(table) = read_relative_table(elf, base, entries) else { continue };
        targets.clear();
        targets.reserve(entries);
        targets.extend(table.take_while(|&target| elf.is_code(target)));
        if targets.len() == entries {
            if found.is_some() { return None; }
            found = Some(std::mem::take(&mut targets));
        }
    }
    found
}

fn read_relative_table(elf: &Elf, base: u64, entries: usize) -> Option<impl Iterator<Item = u64> + '_> {
    let size = entries.checked_mul(4)?;
    let bytes = elf.segments.iter().filter(|s| !s.writable).find_map(|s| {
        let start = usize::try_from(base.checked_sub(s.vaddr)?).ok()?;
        s.data.get(start..start.checked_add(size)?)
    })?;
    Some(bytes.as_chunks::<4>().0.iter().map(move |b| base.wrapping_add_signed(i32::from_le_bytes(*b) as i64)))
}

// The next referenced object gives an upper bound. An unguarded switch
// stops at the first target outside this function, even before that bound.
fn fenced_targets(elf: &Elf, base: u64, references: &[u64], within: &Range<u64>) -> Option<Vec<u64>> {
    let next = references.partition_point(|&address| address <= base);
    let bytes = references.get(next)? - base;
    if bytes > TABLE_ENTRIES * 4 || !bytes.is_multiple_of(4) { return None; }
    let targets: Vec<_> = read_relative_table(elf, base, (bytes / 4) as usize)?
        .take_while(|t| within.contains(t) && elf.is_code(*t)).collect();
    (!targets.is_empty()).then_some(targets)
}

/// The constant `register` holds where the function puts it in one place only (`lea register, [rip + constant]`) and
/// writes it nowhere else (push and pop of the caller's value aside).
fn only_lea(elf: &Elf, blocks: &[Block], register: Register, read: &mut Vec<Instruction>) -> Option<u64> {
    let writes_it = |i: &Instruction| i.op0_kind() == OpKind::Register && i.op0_register().full_register() == register.full_register()
        && !matches!(i.mnemonic(), Mnemonic::Push | Mnemonic::Pop | Mnemonic::Cmp | Mnemonic::Test);
    let mut only = None;
    for b in blocks {
        b.decode(elf, read);
        for i in read.iter().filter(|i| writes_it(i)) {
            if only.is_some() { return None; }
            only = Some(*i);
        }
    }
    let i = only?;
    (i.mnemonic() == Mnemonic::Lea && i.is_ip_rel_memory_operand() && i.op0_register() == register).then(|| i.ip_rel_memory_address())
}

/// How many entries the table read at block `at` has, from `cmp I, N` then `ja` past it or `jbe` to it in a block
/// that goes on to `at`.
fn bound_of(elf: &Elf, blocks: &[Block], at: u64, input: &IndexInput, verify_width: bool, read: &mut Vec<Instruction>) -> Option<u64> {
    blocks.iter().find_map(|p| {
        let Exit::Branch { taken, fall } = p.exit else { return None };
        if taken != at && fall != at { return None; }
        p.decode(elf, read);
        let [before @ .., cmp, jcc] = read.as_slice() else { return None };
        let to_table = (jcc.mnemonic() == Mnemonic::Ja && fall == at) || (jcc.mnemonic() == Mnemonic::Jbe && taken == at);
        let same = match input {
            IndexInput::Register {name, width} => {
                let compared = cmp.op0_register().size();
                let zeroed = || {
                    if compared != 4 { return false; }
                    let mut info = InstructionInfoFactory::new();
                    before.iter().rev().find(|i| writes_register(&mut info, i, *name))
                        .is_some_and(|i| i.op0_register().size() == 4 && matches!(i.mnemonic(),
                            Mnemonic::Sub | Mnemonic::Add | Mnemonic::Xor | Mnemonic::And | Mnemonic::Mov | Mnemonic::Movzx | Mnemonic::Lea))
                };
                cmp.op0_kind() == OpKind::Register && cmp.op0_register().full_register() == name.full_register() &&
                    if verify_width { compared >= width.unwrap_or(name.size()) || (width.is_none() && zeroed()) }
                    else { width.is_none_or(|width| compared >= width) }
            },
            IndexInput::Memory {address, width} => cmp.op0_kind() == OpKind::Memory && cmp.memory_size().size() == *width &&
                Address::of(cmp) == *address,
        };
        (to_table && cmp.mnemonic() == Mnemonic::Cmp && same).then(|| small_immediate(cmp)).flatten().map(|n| n + 1)
    })
}

#[cfg(test)]
#[test]
fn a_dispatch_split_at_a_fallthrough_leader_keeps_its_guarded_table() {
    use crate::x86::decode_all;

    let base = 0x8000;
    let mut code = vec![
        0x83, 0xef, 0x49, // sub edi, 0x49 also zeroes the high half of RDI
        0x83, 0xff, 2, 0x77, 0x22, // cmp edi, 2; ja default
        0x48, 0x8d, 0x15, 0x1c, 0, 0, 0, // lea rdx, [rip + table]
        0x48, 0x63, 0x04, 0xba, // movsxd rax, [rdx + rdi*4]
        0x48, 0x01, 0xd0, 0xff, 0xe0, // add rax, rdx; jmp rax
    ];
    for n in 1..=3 { code.extend([0xb8, n, 0, 0, 0, 0xc3]); }
    code.push(0xc3);
    assert_eq!(code.len(), 0x2b);
    // A fourth slot is executable but outside the guard, and must not be admitted.
    for at in [0x18i32, 0x1e, 0x24, 0x2a] { code.extend((at - 0x2b).to_le_bytes()); }
    let block = |start: usize, end: usize, exit| Block::of(base + start as u64,
        &decode_all(&code[start..end], base + start as u64), exit);
    let guard = block(0, 8, Exit::Branch {taken: base + 0x2a, fall: base + 8});
    let narrow_guard = block(3, 8, Exit::Branch {taken: base + 0x2a, fall: base + 8});
    let prefix = block(8, 0x13, Exit::Fall(base + 0x13));
    let dispatch = block(0x13, 0x18, Exit::IndirectJump);
    let elf = Elf::of_code(base, code);
    let mut decode = Vec::new();
    let mut targets = Vec::new();
    switch_targets(&elf, &[guard, prefix.clone(), dispatch.clone()], base..base + 0x2b, true, &[], &mut decode, &mut targets);
    assert_eq!(targets, [base + 0x18, base + 0x1e, base + 0x24]);
    targets.clear();
    switch_targets(&elf, &[narrow_guard, prefix, dispatch], base..base + 0x2b, true, &[], &mut decode, &mut targets);
    assert!(targets.is_empty(), "a narrow compare alone cannot bound a 64-bit index");
}

#[cfg(test)]
#[test]
fn split_dispatch_stops_before_a_neighboring_tables_targets() {
    use crate::x86::decode_all;

    let base = 0x8000;
    let mut code = vec![
        0x48, 0x8d, 0x15, 0x1d, 0, 0, 0, // lea rdx, [rip + table]
        0x48, 0x63, 0x04, 0xba, // movsxd rax, [rdx + rdi*4]
        0x48, 0x01, 0xd0, // add rax, rdx
        0x48, 0x89, 0x1c, 0x24, // mov [rsp], rbx
        0xff, 0xe0, // jmp rax
        0xb8, 1, 0, 0, 0, 0xc3, // first case
        0xb8, 2, 0, 0, 0, 0xc3, // second case
        0xc3, 0xcc, 0xcc, 0xcc, // a different function and padding
    ];
    let table = code.len();
    assert_eq!(table, 0x24);
    for at in [0x14i32, 0x1a, 0x20, 0x14] { code.extend((at - table as i32).to_le_bytes()); }
    let block = |start: usize, end: usize, exit| Block::of(base + start as u64,
        &decode_all(&code[start..end], base + start as u64), exit);
    let blocks = [
        block(0, 7, Exit::Fall(base + 7)),
        block(7, 0xb, Exit::Fall(base + 0xb)),
        block(0xb, 0x12, Exit::Fall(base + 0x12)),
        block(0x12, 0x14, Exit::IndirectJump),
    ];
    let end = base + code.len() as u64;
    let elf = Elf::of_code(base, code);
    let mut decode = Vec::new();
    let mut targets = Vec::new();
    switch_targets(&elf, &blocks, base..base + 0x20, true, &[], &mut decode, &mut targets);
    assert!(targets.is_empty());
    switch_targets(&elf, &blocks, base..base + 0x20, true, &[end], &mut decode, &mut targets);
    assert_eq!(targets, [base + 0x14, base + 0x1a]);
}

#[cfg(test)]
#[test]
fn bounded_dispatch_selects_only_the_complete_reaching_table() {
    use crate::x86::decode_all;

    let base = 0x8000;
    let mut code = vec![
        0x75, 9, // jne to the other definition
        0x48, 0x8d, 0x1d, 0x1f, 0, 0, 0, 0xeb, 7, // lea rbx,[rip+good]; jmp guard
        0x48, 0x8d, 0x1d, 0x22, 0, 0, 0, // other: lea rbx,[rip+bad]
        0x48, 0x83, 0xf8, 2, 0x77, 0x0c, // cmp rax, 2; ja default
        0x48, 0x63, 0x04, 0x83, 0x48, 0x01, 0xd8, 0xff, 0xe0, // movsxd/add/jmp
        0xc3, 0xc3, 0xc3, 0xc3, 0xcc, 0xcc, 0xcc,
    ];
    assert_eq!(code.len(), 0x28);
    for at in [0x21i32, 0x22, 0x23] { code.extend((at - 0x28).to_le_bytes()); }
    // First slot is plausible; the full three-slot witness rules this base out.
    for at in [0x24i32, 0x1000, 0x23] { code.extend((at - 0x34).to_le_bytes()); }
    let b = |start: usize, end: usize, exit| Block::of(base + start as u64,
        &decode_all(&code[start..end], base + start as u64), exit);
    let entry = b(0, 2, Exit::Branch { taken: base + 0x0b, fall: base + 2 });
    let good = b(2, 0x0b, Exit::Jump(base + 0x12));
    let bad = b(0x0b, 0x12, Exit::Fall(base + 0x12));
    let guard = b(0x12, 0x18, Exit::Branch { taken: base + 0x24, fall: base + 0x18 });
    let dispatch = b(0x18, 0x21, Exit::IndirectJump);
    let mut both = code.clone();
    both[0x38..0x3c].copy_from_slice(&(0x22i32 - 0x34).to_le_bytes());
    assert_eq!(unique_bounded_targets(&Elf::of_code(base, both), &[base + 0x28, base + 0x34], 3), None);
    let mut elf = Elf::of_code(base, code);
    let mut decode = Vec::new();
    let mut targets = Vec::new();
    switch_targets(&elf, &[entry, good, bad, guard, dispatch], base..base + 0x28, true, &[], &mut decode, &mut targets);
    assert_eq!(targets, [base + 0x21, base + 0x22, base + 0x23]);
    elf.segments[0].writable = true;
    assert_eq!(unique_bounded_targets(&elf, &[base + 0x28, base + 0x34], 3), None);
}
