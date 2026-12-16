use super::*;

#[test]
fn periodic_byte_scan_stops_at_first_bad_or_partial_instruction() {
    for width in 1..=15 {
        let pattern: Vec<u8> = (0..width).map(|i| (37 * i) as u8).collect();
        for count in (2..=97).chain([127, 128, 129, 255, 256, 257, 1023, 1024, 1025]) {
            for mismatch in 0..width {
                let mut bytes = pattern.repeat(count + 3);
                bytes[count * width + mismatch] ^= 7;
                assert_eq!(repeat_count(&bytes, width), count);
            }
            let mut bytes = pattern.repeat(count);
            bytes.extend_from_slice(&pattern[..width - 1]);
            assert_eq!(repeat_count(&bytes, width), count);
        }
    }
}

#[test]
fn repeated_instruction_only_resumes_at_real_starts_on_a_valid_page() {
    use crate::{cache::SpanIndex, memory::{PAGE, READ}};

    // Two mov $37, %eax instructions and a syscall ending at the page edge.
    let mut page = [0u8; PAGE];
    page[PAGE - 12..].copy_from_slice(&[0xb8, 37, 0, 0, 0, 0xb8, 37, 0, 0, 0, 0x0f, 5]);
    let mut memory = Memory::default();
    let frame = memory.new_frame(&page);
    let mut index = SpanIndex::new(2);
    memory.map(0x1000, frame, READ | EXECUTE, &mut index).unwrap();
    memory.address_range(0x1000, PAGE as u64);
    let entry = 0x2000 - 12;
    let (prefix, _, _) = Prefix::discover(&memory, entry, false).unwrap();
    assert_eq!(prefix.starts(), 3);
    assert_eq!(prefix.runs.len(), 1);
    for offset in 0..12 {
        let pc = entry + offset;
        let mut cpu = Cpu { pc, ..Cpu::default() };
        if matches!(offset, 0 | 5) {
            assert_eq!(prefix.run(&mut cpu, &memory, 1), Some(1));
            assert_eq!(cpu.pc, pc + 5);
            assert_eq!(cpu.registers[0], 37);
        } else {
            assert_eq!(prefix.run(&mut cpu, &memory, 1), None);
            assert_eq!(cpu.pc, pc);
            assert_eq!(cpu.registers[0], 0);
        }
    }
}


#[test]
fn open_entry_keeps_exact_register_prefix_without_claiming_a_stack_or_host_boundary() {
    use crate::{cache::SpanIndex, memory::{PAGE, READ}};
    let mut page = [0u8; PAGE];
    // mov $37,%eax; add $1,%eax; push %rax (requires precise stack dispatch)
    page[..16].copy_from_slice(&[0xb8,37,0,0,0,0x83,0xc0,1,0x50,0xb8,59,0,0,0,0xff,0xe0]);
    let mut memory = Memory::default();
    let frame = memory.new_frame(&page);
    let mut index = SpanIndex::new(2);
    let entry = 0x1000;
    memory.map(entry, frame, READ | EXECUTE, &mut index).unwrap();
    memory.address_range(entry, PAGE as u64);
    assert!(Prefix::discover(&memory, entry, false).is_none());
    let (prefix, syscall, _) = Prefix::discover(&memory, entry, true).unwrap();
    assert!(syscall.is_none());
    assert_eq!(prefix.starts(), 4);
    assert!(!prefix.ends_at(entry + 8));
    for grant in 0..=4 {
        let mut cpu = Cpu { pc: entry, ..Cpu::default() };
        match grant {
            0 => { assert_eq!(prefix.run(&mut cpu, &memory, grant), None); }
            1 => {
                assert_eq!(prefix.run(&mut cpu, &memory, grant), Some(1));
                assert_eq!((cpu.pc, cpu.registers[0]), (entry + 5, 37));
                assert_eq!(prefix.run(&mut cpu, &memory, grant), Some(1));
                assert_eq!((cpu.pc, cpu.registers[0]), (entry + 8, 38));
            }
            _ => {
                assert_eq!(prefix.run(&mut cpu, &memory, grant), Some(2));
                assert_eq!((cpu.pc, cpu.registers[0]), (entry + 8, 38));
                assert_eq!(prefix.run(&mut cpu, &memory, grant), None);
            }
        }
    }
}

#[test]
fn an_open_entry_hands_off_only_its_first_committed_host_stop() {
    use super::super::{Binding, Continuation};
    use crate::{cache::SpanIndex, memory::{PAGE, READ}, rule::RuleStore};

    let mut bytes = [0u8; PAGE];
    bytes[..7].copy_from_slice(&[0xb8, 37, 0, 0, 0, 0xff, 0xe0]); // mov; jmp rax
    bytes[32..35].copy_from_slice(&[0x90, 0x75, 0xfd]); // nop; jnz back
    let mut memory = Memory::default();
    let frame = memory.new_frame(&bytes);
    let mut index = SpanIndex::new(2);
    let start = 0x1000;
    memory.map(start, frame, READ | EXECUTE, &mut index).unwrap();
    memory.address_range(start, PAGE as u64);

    let mut binding = Binding::resident(&memory, start).unwrap();
    assert!(binding.activate(&mut RuleStore::default()));
    assert!(matches!(binding.continuation, Some(Continuation::FirstHost)));
    let next = start + 32;
    binding.completed_syscall(start + 30, next);
    assert!(matches!(binding.continuation, Some(Continuation::Pending(pc)) if pc == next));
    let mut cpu = Cpu { pc: next, ..Cpu::default() };
    assert_eq!(binding.run(&mut cpu, &mut memory, 1, false, &mut Work::default(), &mut crate::hot::HotLoops::new(start, PAGE as u32)), None);
    assert_eq!(cpu.pc, next);
    for _ in 0..8 {
        binding.completed_syscall(start + 30, next);
        assert!(binding.continuation.is_none());
    }
}
