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
    let (prefix, _, _) = Prefix::discover(&memory, entry).unwrap();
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
