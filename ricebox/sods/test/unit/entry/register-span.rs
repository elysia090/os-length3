use super::*;
use crate::{
    cache::SpanIndex,
    memory::{EXECUTE, PAGE, READ, WRITE},
    rule::decode_for_entry,
};

// add $1,%eax twice; dec %ecx; jz after; jmp *%rdx. The indirect
// instruction deliberately straddles the page boundary.
const PROGRAM: [u8; 12] = [0x83,0xc0,1, 0x83,0xc0,1, 0xff,0xc9, 0x74,2, 0xff,0xe2];
const ENTRY: u64 = 0x2000 - 11;

fn fixture() -> (Memory, SpanIndex, RegisterSpans, HotLoops, Cpu) {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let mut page = [0u8; PAGE];
    page[PAGE-11..].copy_from_slice(&PROGRAM[..11]);
    let first = memory.new_frame(&page);
    let last = memory.new_frame(&PROGRAM[11..]);
    memory.map(0x1000, first, READ | EXECUTE, &mut index).unwrap();
    memory.map(0x2000, last, READ | EXECUTE, &mut index).unwrap();
    memory.map(0x3000, last, READ | WRITE, &mut index).unwrap();
    memory.address_range(0x1000, 3 * PAGE as u64);
    let mut graph = BTreeMap::new();
    let mut ids = BTreeMap::new();
    let mut pc = ENTRY;
    let mut work = Work::default();
    while pc < ENTRY + PROGRAM.len() as u64 {
        let record = decode_for_entry(&memory, pc, &mut work).unwrap();
        graph.insert(pc, record);
        if lowers(record.rule.instruction) { ids.insert(pc, ids.len() as u32 + 1); }
        pc += u64::from(record.rule.length);
    }
    let spans = RegisterSpans::take(&graph, &mut ids).unwrap();
    assert!(ids.is_empty());
    let mut cpu = Cpu { pc: ENTRY, ..Cpu::default() };
    cpu.registers[0] = u64::MAX - 1;
    cpu.registers[1] = 0x7abc_0000_0000_0003;
    cpu.registers[2] = ENTRY;
    (memory, index, spans, HotLoops::new(0x1000, 3 * PAGE as u32), cpu)
}

#[test]
fn all_cuts_preserve_the_last_producer_and_the_exact_terminal_cost() {
    let (memory, _, spans, mut hot, cpu) = fixture();
    let span = spans.at(ENTRY).unwrap();
    for first in 0..=14 {
        let mut state = cpu.clone();
        assert_eq!(span.run(&mut state, &memory, first, &mut hot).unwrap_or(0), first);
        if first == 0 { assert_eq!(state, cpu); }
        if first == 3 {
            assert_eq!(state.registers[0], 0);
            assert_eq!(state.registers[1], 2);
            assert_eq!(state.flags & CF, CF);
        }
        if first == 14 {
            assert_eq!(state.pc, ENTRY + 12);
        } else {
            assert_eq!(state.pc, ENTRY + [0, 3, 6, 8, 10][(first % 5) as usize]);
            assert_eq!(span.run(&mut state, &memory, u32::MAX, &mut hot), Some(14 - first));
        }
        assert_eq!(state.registers[0], 4);
        assert_eq!(state.registers[1], 0);
        assert_eq!(state.flags, 0x246);
        assert_eq!(state.pc, ENTRY + 12);
    }
}

#[test]
fn stale_or_unexecutable_tail_never_publishes_a_partial_result() {
    let (mut memory, mut index, spans, mut hot, mut cpu) = fixture();
    let span = spans.at(ENTRY).unwrap();
    assert_eq!(span.run(&mut cpu, &memory, 5, &mut hot), Some(5));
    let saved = cpu.clone();
    memory.protect(0x2000, READ, &mut index).unwrap();
    assert_eq!(span.run(&mut cpu, &memory, 9, &mut hot), None);
    assert_eq!(cpu, saved);
    memory.protect(0x2000, READ | EXECUTE, &mut index).unwrap();
    memory.write(0x3000, 1, 0xe3, &mut index).unwrap();
    assert_eq!(span.run(&mut cpu, &memory, 9, &mut hot), None);
    assert_eq!(cpu, saved);
    memory.unmap(0x2000, &mut index);
    assert_eq!(span.run(&mut cpu, &memory, 9, &mut hot), None);
    let last = memory.new_frame(&PROGRAM[11..]);
    memory.map(0x2000, last, READ | EXECUTE, &mut index).unwrap();
    assert_eq!(span.run(&mut cpu, &memory, 9, &mut hot), Some(9));
    assert_eq!(cpu.pc, ENTRY + 12);
}

#[test]
fn counter_wrap_and_retargeting_respect_control_boundaries() {
    let (memory, _, spans, mut hot, mut cpu) = fixture();
    let span = spans.at(ENTRY).unwrap();
    cpu.registers[1] = 0;
    assert_eq!(span.run(&mut cpu, &memory, 10, &mut hot), Some(10));
    assert_eq!(cpu.registers[1], 0xffff_fffe);
    assert_eq!(cpu.pc, ENTRY);
    cpu.registers[2] += 3;
    assert_eq!(span.run(&mut cpu, &memory, 99, &mut hot), Some(4));
    assert_eq!(cpu.pc, ENTRY + 10);
    assert_eq!(span.run(&mut cpu, &memory, 99, &mut hot), None);
    cpu.pc = ENTRY + 1;
    assert_eq!(span.run(&mut cpu, &memory, 99, &mut hot), None);
    cpu.pc = ENTRY;
    cpu.flags |= 1 << 8;
    assert_eq!(span.run(&mut cpu, &memory, 99, &mut hot), None);
}
