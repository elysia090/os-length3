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
    let mut work = Work::default();
    let at = decode_for_entry(&memory, ENTRY, &mut work).unwrap().rule.instruction;
    let span = Span::discover_reached(&memory, ENTRY, at, &mut work).unwrap();
    assert_eq!(span.starts, 5);
    assert_eq!(span.bytes, PROGRAM);
    let spans = RegisterSpans::reached(span);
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

#[test]
fn page_runs_recover_every_guest_pc_beyond_a_sixteen_bit_offset() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(32);
    let pages = 17;
    let size = pages * PAGE;
    let head = 0x1000u64;
    let page = [0x01, 0xc0].repeat(PAGE / 2); // add %eax,%eax
    for i in 0..pages {
        let frame = memory.new_frame(&page);
        memory.map(head + (i * PAGE) as u64, frame, READ | EXECUTE, &mut index).unwrap();
    }
    memory.address_range(head, size as u64);
    let mut work = Work::default();
    let at = decode_for_entry(&memory, head, &mut work).unwrap().rule.instruction;
    let span = Span::discover_reached(&memory, head, at, &mut work).unwrap();
    assert_eq!(span.starts, (size / 2) as u32);
    assert!(work.decoded <= pages as u64 + 1); // At most one decode per executable page.
    assert_eq!(span.runs.len(), 1);
    assert_eq!(span.cuts.len(), 1);
    for i in 0..(size / 2) as u32 {
        assert_eq!(span.pc(i), head + 2 * u64::from(i));
        assert_eq!(span.ordinal(span.pc(i)), Some(i));
        assert_eq!(span.ordinal(span.pc(i) + 1), None);
    }
    let mut hot = HotLoops::new(head, size as u32);
    let mut cpu = Cpu { pc: head + size as u64 - 4, ..Cpu::default() };
    cpu.registers[0] = 3;
    assert_eq!(span.run(&mut cpu, &memory, u32::MAX, &mut hot), Some(2));
    assert_eq!(cpu.registers[0], 12);
    assert_eq!(cpu.pc, head + size as u64);
}

#[test]
fn a_side_target_is_not_erased_by_the_first_record_of_a_run() {
    let (memory, _, spans, mut hot, mut cpu) = fixture();
    let span = spans.at(ENTRY + 3).unwrap();
    assert_eq!(span.ordinal(ENTRY + 3), Some(1));
    assert_eq!(span.ordinal(ENTRY + 4), None);
    cpu.pc = ENTRY + 3;
    assert_eq!(span.run(&mut cpu, &memory, 1, &mut hot), Some(1));
    assert_eq!(cpu.registers[0], u64::from(u32::MAX));
    assert_eq!(cpu.pc, ENTRY + 6);
}
