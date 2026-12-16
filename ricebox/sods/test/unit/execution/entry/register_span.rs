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

fn closed_payload(body: &[&[u8]], counter_width: Width, direct: bool) -> (Memory, Span, u64) {
    closed_payload_at(body, counter_width, direct, 0)
}

fn closed_payload_at(body: &[&[u8]], counter_width: Width, direct: bool, offset: usize) -> (Memory, Span, u64) {
    const BASE: u64 = 0x4000;
    let head = BASE + offset as u64;
    let mut bytes: Vec<u8> = body.iter().flat_map(|op| op.iter().copied()).collect();
    if counter_width == Width::Qword { bytes.push(0x48); }
    bytes.extend_from_slice(&[0xff, 0xc9]); // dec %ecx/rcx
    if direct {
        let displacement = -i8::try_from(bytes.len() + 2).unwrap();
        bytes.extend_from_slice(&[0x75, displacement as u8]);
    } else {
        bytes.extend_from_slice(&[0x74, 2, 0xff, 0xe2]); // jz end; jmp *%rdx
    }
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let mut text = vec![0; offset];
    text.extend_from_slice(&bytes);
    for (i, page) in text.chunks(PAGE).enumerate() {
        let frame = memory.new_frame(page);
        memory.map(BASE + (i * PAGE) as u64, frame, READ | EXECUTE, &mut index).unwrap();
    }
    memory.address_range(BASE, (text.len().div_ceil(PAGE) * PAGE) as u64);
    let mut work = Work::default();
    let first = decode_for_entry(&memory, head, &mut work).unwrap().rule.instruction;
    let span = Span::discover_reached(&memory, head, first, &mut work).unwrap();
    assert_eq!(span.starts, body.len() as u32 + if direct { 2 } else { 3 });
    assert_eq!(span.bytes, bytes);
    (memory, span, head + bytes.len() as u64)
}

fn scalar_budget(memory: &Memory, cpu: &mut Cpu, end: u64, budget: u32) -> u32 {
    let mut work = Work::default();
    let mut retired = 0;
    while retired < budget && cpu.pc != end {
        let rule = decode_for_entry(memory, cpu.pc, &mut work).unwrap().rule;
        let next = cpu.pc + u64::from(rule.length);
        cpu.pc = match rule.instruction {
            Instruction::Alu(op, width, Operand::Register(dst), src) => {
                let a = cpu.read(dst, width);
                let b = match src {
                    Operand::Immediate(value) => value,
                    Operand::Register(reg) => cpu.read(reg, width),
                    _ => unreachable!(),
                };
                let result = cpu.arithmetic(op, width, a, b);
                if !matches!(op, Alu::Compare | Alu::Test) { cpu.write(dst, width, result); }
                next
            }
            Instruction::Branch(cc, displacement) => {
                if cpu.condition(cc) { next.wrapping_add_signed(displacement) } else { next }
            }
            Instruction::Indirect(false, Operand::Register(reg)) => cpu.read(reg, Width::Qword),
            _ => unreachable!(),
        };
        retired += 1;
    }
    retired
}

#[test]
fn closed_payloads_match_scalar_flags_registers_and_each_resume_cut() {
    let cases: &[(&str, Width, bool, &[&[u8]])] = &[
        ("dword translation", Width::Dword, true, &[
            &[0x83, 0xc0, 3], &[0x83, 0xc0, 3], &[0x83, 0xe8, 9], &[0x83, 0xf8, 2],
        ]),
        ("qword doubling and translation", Width::Qword, true, &[
            &[0x48, 0x01, 0xc0], &[0x48, 0x01, 0xc0],
            &[0x48, 0x83, 0xe8, 13], &[0x48, 0x83, 0xc0, 7],
        ]),
        ("dword reset", Width::Dword, true, &[
            &[0x29, 0xc0], &[0x29, 0xc0], &[0x83, 0xc0, 0x31], &[0x83, 0xe8, 0x41],
        ]),
        ("qword bitmask and toggles", Width::Qword, true, &[
            &[0x48, 0x83, 0xf0, 0x23], &[0x48, 0x83, 0xf0, 0x23],
            &[0x48, 0x83, 0xe0, 0xfd], &[0x48, 0x83, 0xc8, 0x10], &[0x48, 0x83, 0xf0, 0x14],
        ]),
        ("dword identity still writes", Width::Dword, true, &[
            &[0x21, 0xc0], &[0x21, 0xc0], &[0x09, 0xc0],
        ]),
        ("dword observations preserve upper half", Width::Dword, true, &[
            &[0x83, 0xf8, 7], &[0x83, 0xf8, 7], &[0x85, 0xc0],
        ]),
        ("mixed uses the exact payload", Width::Qword, false, &[
            &[0x83, 0xc0, 3], &[0x83, 0xc0, 3], &[0x83, 0xf0, 0x21],
        ]),
    ];

    for &(name, width, composed, body) in cases {
        for direct in [false, true] {
            let (memory, span, end) = closed_payload(body, width, direct);
            assert_eq!(span.latch.as_ref().unwrap().payload.is_some(), composed, "{name}");
            let mut hot = HotLoops::new(span.head, PAGE as u32);
            for seed in [0, 1, 2, u64::MAX, 0x8000_0000_ffff_fff0, 0x7fff_ffff_8000_0000] {
                for counter in [0, 1, 2, 3, 11, 40] {
                    let mut start = Cpu { pc: span.head, ..Cpu::default() };
                    start.registers[0] = seed;
                    start.registers[1] = if width == Width::Dword { counter | (1 << 60) } else { counter };
                    start.registers[2] = span.head;
                    for first in 0..span.starts * 8 {
                        let mut expected = start.clone();
                        let mut observed = start.clone();
                        for grant in [first, span.starts * 32 + 3] {
                            let retired = scalar_budget(&memory, &mut expected, end, grant);
                            assert_eq!(span.run(&mut observed, &memory, grant, &mut hot).unwrap_or(0),
                                retired, "{name}: seed={seed:x} counter={counter} cut={first} grant={grant}");
                            assert_eq!(observed, expected,
                                "{name}: seed={seed:x} counter={counter} cut={first} grant={grant}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn one_grant_completes_hundreds_of_millions_of_affine_laps() {
    let body: &[&[u8]] = &[&[0x83, 0xc0, 3], &[0x83, 0xc0, 3], &[0x83, 0xe8, 9], &[0x83, 0xf8, 2]];
    for direct in [false, true] {
        let (memory, span, exit) = closed_payload(body, Width::Dword, direct);
        assert!(matches!(span.latch.as_ref().unwrap().payload, Some(LapEffect::Add(_))));
        let mut hot = HotLoops::new(span.head, PAGE as u32);
        let mut cpu = Cpu { pc: span.head, ..Cpu::default() };
        let count = 500_000_000u32;
        cpu.registers[0] = 1;
        cpu.registers[1] = u64::from(count);
        cpu.registers[2] = span.head;
        let retired = count * span.starts - u32::from(!direct);
        assert_eq!(span.run(&mut cpu, &memory, u32::MAX, &mut hot), Some(retired));
        assert_eq!(cpu.registers[0], u64::from(1u32.wrapping_sub(3 * count)));
        assert_eq!(cpu.registers[1], 0);
        assert_eq!(cpu.flags, 0x246);
        assert_eq!(cpu.pc, exit);
    }
}


#[test]
fn direct_jnz_entered_on_its_own_uses_guest_zf_and_counts_one_instruction() {
    let body: &[&[u8]] = &[&[0x83, 0xc0, 3], &[0x83, 0xc0, 3]];
    let (memory, span, exit) = closed_payload(body, Width::Dword, true);
    let mut hot = HotLoops::new(span.head, PAGE as u32);
    for (counter, zero, next_pc) in [(0, false, span.head), (7, true, exit)] {
        let mut cpu = Cpu { pc: span.pc(span.starts - 1), ..Cpu::default() };
        cpu.registers[0] = 0xfedc_ba98_7654_3210;
        cpu.registers[1] = counter;
        if zero { cpu.flags |= 1 << 6; } else { cpu.flags &= !(1 << 6); }
        let mut expected = cpu.clone();
        expected.pc = next_pc;
        assert_eq!(span.run(&mut cpu, &memory, 1, &mut hot), Some(1));
        assert_eq!(cpu, expected);
    }
}

#[test]
fn direct_branch_to_another_start_is_not_a_closed_lap() {
    let head = 0x4000;
    let bytes = [
        0x83, 0xc0, 3, 0x83, 0xc0, 3, // add $3,%eax twice
        0xff, 0xc9, 0x75, 0xf9,       // dec %ecx; jnz head+3
    ];
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let frame = memory.new_frame(&bytes);
    memory.map(head, frame, READ | EXECUTE, &mut index).unwrap();
    memory.address_range(head, PAGE as u64);
    let mut work = Work::default();
    let first = decode_for_entry(&memory, head, &mut work).unwrap().rule.instruction;
    let span = Span::discover_reached(&memory, head, first, &mut work).unwrap();
    assert!(span.latch.is_none());
    let mut hot = HotLoops::new(head, PAGE as u32);
    let mut cpu = Cpu { pc: head, ..Cpu::default() };
    cpu.registers[1] = 9;
    assert_eq!(span.run(&mut cpu, &memory, 30, &mut hot), Some(2));
    assert_eq!(cpu.pc, head + 6);
    assert_eq!(cpu.registers[0], 6);
    assert_eq!(cpu.registers[1], 9);
}

#[test]
fn carry_spans_cross_pages_with_exact_flags_and_lap_cuts() {
    const ADC_IMM: &[u8] = &[0x83, 0xd0, 0x56]; // adc $86,%eax
    const SBB_IMM: &[u8] = &[0x48, 0x83, 0xd8, 0xff]; // sbb $-1,%rax
    const ADC_SELF: &[u8] = &[0x48, 0x11, 0xc0]; // adc %rax,%rax
    const SBB_SELF: &[u8] = &[0x19, 0xc0]; // sbb %eax,%eax
    const ADC_FIXED: &[u8] = &[0x48, 0x11, 0xd8]; // adc %rbx,%rax
    const ADC_COUNTER: &[u8] = &[0x48, 0x11, 0xc8]; // adc %rcx,%rax
    const TEST: &[u8] = &[0x48, 0x85, 0xc0]; // test %rax,%rax
    const CMP: &[u8] = &[0x48, 0x83, 0xf8, 2]; // cmp $2,%rax

    let cases: &[(&str, Width, bool, &[&[u8]])] = &[
        ("dword immediate ADC", Width::Dword, true, &[ADC_IMM; 6]),
        ("qword immediate SBB", Width::Qword, true, &[SBB_IMM; 6]),
        ("qword self ADC", Width::Dword, true, &[ADC_SELF; 6]),
        ("dword self SBB", Width::Qword, true, &[SBB_SELF; 6]),
        ("qword invariant register ADC", Width::Dword, true, &[ADC_FIXED; 6]),
        ("DEC32 changes Qword ADC input", Width::Dword, false, &[ADC_COUNTER; 6]),
        ("TEST and CMP replace the carry between runs", Width::Dword, false,
            &[SBB_IMM, SBB_IMM, TEST, ADC_SELF, CMP, ADC_FIXED]),
    ];
    for &(name, width, composed, body) in cases {
        for direct in [false, true] {
            let offset = PAGE - 2 * body[0].len();
            let (memory, span, end) = closed_payload_at(body, width, direct, offset);
            assert_ne!(span.head / PAGE as u64, (end - 1) / PAGE as u64);
            assert_eq!(span.latch.as_ref().unwrap().fold_carry, composed, "{name}");
            let mut hot = HotLoops::new(0x4000, (2 * PAGE) as u32);
            for value in [0, 1, 0xfedc_ba98_7654_3210, u64::MAX] {
                for (count, carry) in [(0, 0), (1, 1), (2, 0), (17, 1), (41, 0)] {
                    let mut start = Cpu { pc: span.head, ..Cpu::default() };
                    start.registers[0] = value;
                    start.registers[1] = if width == Width::Dword { count | (1 << 60) } else { count };
                    start.registers[2] = span.head;
                    start.registers[3] = 0x8000_1234_5678_9abc;
                    start.flags |= carry;
                    // Cover each PC, including entry into DEC/Jcc/JMP
                    // and a prefix crossing into a later batch of laps.
                    for cut in 0..span.starts * 3 {
                        let mut expected = start.clone();
                        let mut actual = start.clone();
                        for grant in [cut, span.starts * 3 + 1, span.starts * 48 + 2] {
                            let retired = scalar_budget(&memory, &mut expected, end, grant);
                            assert_eq!(span.run(&mut actual, &memory, grant, &mut hot).unwrap_or(0),
                                retired, "{name}, direct={direct}, value={value:x}, cut={cut}, grant={grant}");
                            assert_eq!(actual, expected,
                                "{name}, direct={direct}, value={value:x}, cut={cut}, grant={grant}");
                        }
                    }
                }
            }
        }
    }
}

// A branch can be entered with valid guest flags that were not produced by
// the span. Its taken edge must not truncate the still-unwritten counter.
#[test]
fn a_taken_edge_before_the_first_dec_preserves_a_wide_carry_input() {
    let adc_rcx_rax: &[u8] = &[0x48, 0x11, 0xc8];
    for direct in [false, true] {
        let (memory, span, end) = closed_payload_at(&[adc_rcx_rax; 6], Width::Dword, direct, PAGE - 6);
        let mut hot = HotLoops::new(0x4000, (2 * PAGE) as u32);
        for ordinal in 7..span.starts {
            for depth in [0, 3] {
                let mut cpu = Cpu { pc: span.pc(ordinal), ..Cpu::default() };
                cpu.flags = (cpu.flags & !(1 << 6)) | 1;
                cpu.registers[1] = 0x1234_5678_0000_0000 | depth;
                cpu.registers[2] = span.head;
                let mut reference = cpu.clone();
                let grant = 3 * span.starts + 1;
                let n = scalar_budget(&memory, &mut reference, end, grant);
                assert_eq!(span.run(&mut cpu, &memory, grant, &mut hot), Some(n));
                assert_eq!(cpu, reference, "direct={direct}, ordinal={ordinal}, depth={depth}");
            }
        }
    }
}
