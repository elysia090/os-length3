use super::*;
use crate::{cpu::{CF, effect::RegisterValue as Source}, cpu::decode::{Alu, Register}};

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
    use crate::{memory::index::SpanIndex, memory::{PAGE, READ}};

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
    use crate::{memory::index::SpanIndex, memory::{PAGE, READ}};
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
    use crate::{memory::index::SpanIndex, memory::{PAGE, READ}, execution::instruction_rules::RuleStore};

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
    assert_eq!(binding.run(&mut cpu, &mut memory, &index, 1, false, &mut Work::default(), &mut crate::execution::loop_observation::HotLoops::new(start, PAGE as u32)), Ok(None));
    assert_eq!(cpu.pc, next);
    for _ in 0..8 {
        binding.completed_syscall(start + 30, next);
        assert!(binding.continuation.is_none());
    }
}

#[test]
fn repeated_alu_matches_scalar_registers_and_flags_across_grant_cuts() {
    let mut seed = 0x6f13_d5cb_3a75_831bu64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for w in [Width::Byte, Width::Word, Width::Dword, Width::Qword] {
        for alu in [Alu::Adc, Alu::Sbb, Alu::Add, Alu::Sub, Alu::Xor, Alu::And,
                    Alu::Or, Alu::Compare, Alu::Test, Alu::Inc, Alu::Dec, Alu::Neg, Alu::Not] {
            for i in 0u64..96 {
                let mut cpu = Cpu::default();
                let r = Register { index: 0, high: w == Width::Byte && i % 2 == 1 };
                let s = Register { index: 1, high: false };
                cpu.flags |= (i >> 1) & CF;
                cpu.registers[0] = next();
                let x = match i % 8 { 0 | 1 => 0, 2 | 3 => w.mask(), _ => next() };
                let b = if i % 8 < 4 { x } else { next() };
                cpu.write(r, w, if alu == Alu::Sbb { !x } else { x });
                cpu.registers[1] = b;
                let src = match alu {
                    Alu::Inc | Alu::Dec => Source::Immediate(1),
                    Alu::Neg | Alu::Not => Source::Immediate(0),
                    _ => match i % 7 {
                        0 => Source::Register(r),
                        1 if w == Width::Byte =>
                            Source::Register(Register { high: !r.high, ..r }),
                        1 | 2 => Source::Register(s),
                        _ => Source::Immediate(b),
                    },
                };
                let op = RegisterEffect::Arithmetic(alu, w, r, src);
                let mut reference = cpu.clone();
                for count in [2, 3, 4, w.bits(), w.bits() + 1, w.bits() + 2, w.bits() + 3, 127, 255, 1023] {
                    for _ in 0..count { op.apply(&mut reference, 0); }
                    op.apply_run(&mut cpu, 2 * u64::from(count), count);
                    assert_eq!(cpu, reference, "{w:?} {alu:?} {i} {count}");
                }
            }
        }
    }
}

#[test]
fn adc_resumes_inside_one_verified_run_and_rechecks_bytes() {
    use crate::{memory::index::SpanIndex, memory::{PAGE, READ}};
    let mut page = [0u8; PAGE];
    for chunk in page[..3000].chunks_exact_mut(2) {
        chunk.copy_from_slice(&[0x14, 1]); // adc $1,%al
    }
    page[3000..3002].copy_from_slice(&[0x0f, 5]);
    let mut memory = Memory::default();
    let frame = memory.new_frame(&page);
    let mut index = SpanIndex::new(2);
    let entry = 0x1000;
    memory.map(entry, frame, READ | EXECUTE, &mut index).unwrap();
    memory.address_range(entry, PAGE as u64);
    let (prefix, _, _) = Prefix::discover(&memory, entry, false).unwrap();
    assert_eq!(prefix.runs.len(), 1);
    let mut cpu = Cpu { pc: entry, ..Cpu::default() };
    cpu.registers[0] = 67;
    let mut reference = cpu.clone();
    for grant in [1, 3, 251, 1245] {
        for _ in 0..grant {
            prefix.runs[0].op.unwrap().apply(&mut reference, 0);
            reference.pc += 2;
        }
        assert_eq!(prefix.run(&mut cpu, &memory, grant), Some(grant));
        assert_eq!(cpu, reference);
    }
    assert_eq!(cpu.registers[0], 37);
    page[100] ^= 1;
    let other = memory.new_frame(&page);
    memory.map(entry, other, READ | EXECUTE, &mut index).unwrap();
    cpu.pc = entry;
    assert_eq!(prefix.run(&mut cpu, &memory, 10), None);
}

#[test]
fn repeated_register_moves_preserve_each_architectural_slice() {
    let lo = Register { index: 0, high: false };
    let hi = Register { index: 0, high: true };
    let other = Register { index: 3, high: false };
    for w in [Width::Byte, Width::Word, Width::Dword, Width::Qword] {
        let cases = if w == Width::Byte {
            &[(lo, lo), (hi, hi), (lo, hi), (hi, lo), (lo, other), (other, hi)][..]
        } else {
            &[(lo, lo), (lo, other), (other, lo)][..]
        };
        for &(dst, src) in cases {
            let mut actual = Cpu::default();
            actual.registers[0] = 0x0123_4567_89ab_cdef;
            actual.registers[3] = 0xfedc_ba98_7654_3210;
            actual.flags |= crate::cpu::ARITHMETIC;
            let mut expected = actual.clone();
            let mov = RegisterEffect::Move(w, dst, Source::Register(src));
            for count in [2, 3, 17, 256] {
                for _ in 0..count {
                    mov.apply(&mut expected, 0);
                }
                mov.apply_run(&mut actual, 2 * u64::from(count), count);
                assert_eq!(actual, expected, "{w:?} {src:?} to {dst:?}, count {count}");
            }
        }
    }
}
