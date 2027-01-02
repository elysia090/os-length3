use super::*;
use crate::{
    mem::index::SpanIndex,
    mem::{EXECUTE, PAGE, READ, WRITE},
    exec::rules::decode_for_entry,
};

// add $1,%eax twice; dec %ecx; jz after; jmp *%rdx. The indirect
// instruction deliberately straddles the page boundary.
const PROGRAM: [u8; 12] = [0x83,0xc0,1, 0x83,0xc0,1, 0xff,0xc9, 0x74,2, 0xff,0xe2];
const ENTRY: u64 = 0x2000 - 11;

fn fixture() -> (Memory, SpanIndex, Span, HotLoops, Cpu) {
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
    assert_eq!(span.plan.length, 5);
    assert_eq!(span.bytes, PROGRAM);
    let mut cpu = Cpu { pc: ENTRY, ..Cpu::default() };
    cpu.registers[0] = u64::MAX - 1;
    cpu.registers[1] = 0x7abc_0000_0000_0003;
    cpu.registers[2] = ENTRY;
    (memory, index, span, HotLoops::new(0x1000, 3 * PAGE as u32), cpu)
}

#[test]
fn all_cuts_preserve_the_last_producer_and_the_exact_terminal_cost() {
    let (memory, _, span, mut hot, cpu) = fixture();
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
    let (mut memory, mut index, span, mut hot, mut cpu) = fixture();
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
    let (memory, _, span, mut hot, mut cpu) = fixture();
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
    assert_eq!(span.plan.length, (size / 2) as u32);
    assert!(work.decoded <= pages as u64 + 1); // At most one decode per executable page.
    assert_eq!(span.plan.steps.len(), 1);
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
    let (memory, _, span, mut hot, mut cpu) = fixture();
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
    assert_eq!(span.plan.length, body.len() as u32 + if direct { 2 } else { 3 });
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
            assert_eq!(span.plan.laps[0].model(&span.plan.steps, &[0;16]).is_some(), composed, "{name}");
            let mut hot = HotLoops::new(span.head, PAGE as u32);
            for seed in [0, 1, 2, u64::MAX, 0x8000_0000_ffff_fff0, 0x7fff_ffff_8000_0000] {
                for counter in [0, 1, 2, 3, 11, 40] {
                    let mut start = Cpu { pc: span.head, ..Cpu::default() };
                    start.registers[0] = seed;
                    start.registers[1] = if width == Width::Dword { counter | (1 << 60) } else { counter };
                    start.registers[2] = span.head;
                    for first in 0..span.plan.length * 8 {
                        let mut expected = start.clone();
                        let mut observed = start.clone();
                        for grant in [first, span.plan.length * 32 + 3] {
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
        assert!(span.plan.laps[0].model(&span.plan.steps, &[0;16]).is_some());
        let mut hot = HotLoops::new(span.head, PAGE as u32);
        let mut cpu = Cpu { pc: span.head, ..Cpu::default() };
        let count = 500_000_000u32;
        cpu.registers[0] = 1;
        cpu.registers[1] = u64::from(count);
        cpu.registers[2] = span.head;
        let retired = count * span.plan.length - u32::from(!direct);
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
        let mut cpu = Cpu { pc: span.pc(span.plan.length - 1), ..Cpu::default() };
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
    assert!(!span.plan.cyclic);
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
            assert_eq!(span.plan.laps[0].model(&span.plan.steps, &[0;16]).is_some(), composed, "{name}");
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
                    for cut in 0..span.plan.length * 3 {
                        let mut expected = start.clone();
                        let mut actual = start.clone();
                        for grant in [cut, span.plan.length * 3 + 1, span.plan.length * 48 + 2] {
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
        for ordinal in 7..span.plan.length {
            for depth in [0, 3] {
                let mut cpu = Cpu { pc: span.pc(ordinal), ..Cpu::default() };
                cpu.flags = (cpu.flags & !(1 << 6)) | 1;
                cpu.registers[1] = 0x1234_5678_0000_0000 | depth;
                cpu.registers[2] = span.head;
                let mut reference = cpu.clone();
                let grant = 3 * span.plan.length + 1;
                let n = scalar_budget(&memory, &mut reference, end, grant);
                assert_eq!(span.run(&mut cpu, &memory, grant, &mut hot), Some(n));
                assert_eq!(cpu, reference, "direct={direct}, ordinal={ordinal}, depth={depth}");
            }
        }
    }
}

#[test]
fn an_overlapping_ordinary_span_cannot_supersede_a_checked_cut() {
    let (memory, first, _) = closed_payload(&[&[0x83, 0xc0, 3][..]; 4], Width::Dword, true);
    let head = first.head;
    let later = head + 3;
    let mut work = Work::default();
    let instruction = decode_for_entry(&memory, later, &mut work).unwrap().rule.instruction;
    let inner = Draft::discover(&memory, later, instruction, &mut work, None, true).unwrap();
    // Its back edge targets the outer head, not its own start.
    let mut index = SpanIndex::new(8);
    let mut reached = RegisterSpans::default();
    reached.admit(inner, &memory, &mut index).unwrap();
    assert!(matches!(reached.at(later), Some(Reached::Other(_))));
    let instruction = decode_for_entry(&memory, head, &mut work).unwrap().rule.instruction;
    let first = Draft::discover(&memory, head, instruction, &mut work, None, true).unwrap();
    reached.admit(first, &memory, &mut index).unwrap();
    assert!(matches!(reached.at(later), Some(Reached::Checked(_))));
    assert!(reached.at(later + 1).is_some_and(|span| matches!(span, Reached::Other(_))));
}

#[test]
fn a_different_encoding_at_a_run_seam_requires_its_own_witness() {
    let bytes: [&[u8]; 4] = [
        &[0x48, 0x83, 0xe8, 3], &[0x48, 0x83, 0xe8, 3],
        // REX.X here changes no register form, but the exact bytes differ.
        &[0x4a, 0x83, 0xe8, 3], &[0x48, 0x83, 0xe8, 3],
    ];
    let (memory, ordinary, end) = closed_payload(&bytes, Width::Qword, true);
    let head = ordinary.head;
    let mut work = Work::default();
    let first = decode_for_entry(&memory, head, &mut work).unwrap();
    let other = decode_for_entry(&memory, head + 8, &mut work).unwrap();
    assert_eq!(first.rule, other.rule);
    assert_ne!(first.bytes, other.bytes);
    let draft = Draft::discover(&memory, head, first.rule.instruction, &mut work, None, true).unwrap();
    let Draft::Loop(tape) = &draft else { panic!("missing trace") };
    assert_eq!(tape.body.iter().map(|run| run.count).collect::<Vec<_>>(), [2, 1, 1, 1, 1]);
    let mut index = SpanIndex::new(8);
    let mut registry = RegisterSpans::default();
    registry.admit(draft, &memory, &mut index).unwrap();
    let Some(Reached::Checked(cut)) = registry.at(head) else {
        panic!("equal meanings at separate encodings must each use their own witness");
    };
    let mut cpu = Cpu { pc: head, ..Cpu::default() };
    cpu.registers[1] = 2;
    let mut expected = cpu.clone();
    let applied = crate::exec::checked_cut::publish(cut.authorize(&memory, &index, &cpu).unwrap(), &mut cpu, 64).unwrap();
    assert_eq!(applied.paid, scalar_budget(&memory, &mut expected, end, 64));
    assert_eq!(cpu, expected);
}

#[test]
fn the_local_seed_eliminates_one_decode_but_cannot_authorize_changed_bytes() {
    let code = &[0x83, 0xc0, 3][..];
    let (mut memory, span, _) = closed_payload(&[code, code], Width::Dword, true);
    let head = span.head;
    let mut rules = RuleStore::default();
    let mut warm = Work::default();
    let resolved = rules.resolve(&memory, head, &mut warm).unwrap();
    let meaning = rules.rule(resolved.id).instruction;
    let known = Some((&rules, resolved.id));
    let mut direct = Work::default();
    let old = Draft::discover(&memory, head, meaning, &mut direct, None, true).unwrap();
    let mut reused = Work::default();
    let new = Draft::discover(&memory, head, meaning, &mut reused, known, true).unwrap();
    let (Draft::Loop(new), Draft::Loop(old)) = (new, old) else { panic!("missing trace") };
    assert_eq!(new.body[0].first.record(), old.body[0].first.record());
    assert_eq!(new.bytes, old.bytes);
    assert_eq!(new.body.iter().map(|r| r.count).sum::<u32>(), old.body.iter().map(|r| r.count).sum());
    assert_eq!(direct.decoded, reused.decoded + 1);
    assert_eq!(direct.fetched, reused.fetched + code.len() as u64);

    let mut index = SpanIndex::new(8);
    memory.protect(head, READ | WRITE | EXECUTE, &mut index).unwrap();
    memory.write(head + 2, 1, 4, &mut index).unwrap();
    memory.write(head + 5, 1, 4, &mut index).unwrap();
    let mut later = Work::default();
    let changed = Draft::discover(&memory, head, meaning, &mut later, known, true).unwrap();
    let Draft::Loop(tape) = &changed else { panic!("missing trace") };
    assert_eq!(tape.body[0].first.record().bytes.as_slice(), [0x83, 0xc0, 4]);
    assert_eq!(later.decoded, direct.decoded);
    let mut registry = RegisterSpans::default();
    registry.admit(changed, &memory, &mut index).unwrap();
    let Some(Reached::Checked(cut)) = registry.at(head) else {
        panic!("the new bytes must re-enter through the same proof");
    };
    let mut cpu = Cpu { pc: head, ..Cpu::default() };
    let authorization = cut.authorize(&memory, &index, &cpu).unwrap();
    assert_eq!(crate::exec::checked_cut::publish(authorization, &mut cpu, 1).unwrap().paid, 1);
    assert_eq!(cpu.registers[0], 4);
}

#[test]
fn a_loop_that_never_gains_its_price_is_left_to_translation() {
    use crate::exec::{profile::COLD_WORK, stream::{LOOK, PROOF}};
    let code = &[0x83, 0xc0, 3][..];
    let (memory, span, _) = closed_payload(&[code, code], Width::Dword, true);
    let head = span.head;
    let mut index = SpanIndex::new(8);
    let mut registry = RegisterSpans::default();
    let mut work = Work::default();
    let first = decode_for_entry(&memory, head, &mut work).unwrap().rule.instruction;
    registry.admit(Draft::discover(&memory, head, first, &mut work, None, true).unwrap(), &memory, &mut index).unwrap();
    let revision = registry.revision;
    // Visits that gain their price cost nothing, and repay earlier losses.
    for _ in 0..COLD_WORK * 2 { assert!(!registry.settle(head, PROOF)); }
    for _ in 0..COLD_WORK * 2 { assert!(!registry.settle(head + 3, 0) && !registry.settle(head, 2 * PROOF)); }
    assert!(registry.protects(head) && registry.open(head));
    let visits = (COLD_WORK as u32 * LOOK).div_ceil(PROOF);
    for _ in 1..visits { assert!(!registry.settle(head, 0)); }
    assert!(registry.settle(head, 0));
    assert!(!registry.has_protected() && registry.first_protected_on(head, head + 64, 1).is_none());
    assert!(!registry.open(head) && !registry.open(head + 3) && registry.revision != revision);
    assert!(!registry.settle(head, 0));
}

#[test]
fn overlapping_checked_streams_refuse_without_shadowing_or_subscribing() {
    // Two independently valid instruction streams with intersecting byte
    // intervals and different actual starts. Their state is register-only.
    const BASE: u64 = 0x4000;
    const SOURCE: &[u8] = &[
        0x83, 0xc0, 5, 0x83, 0xc0, 5, 0xff, 0xc9, 0x75, 0xf6,
        0x05, 0xff, 0xc9, 0x75, 0xf6, 0xff, 0xca, 0x75, 0xf2,
    ];
    fn owner() -> (Memory, SpanIndex) {
        let mut m = Memory::default();
        let mut ix = SpanIndex::new(16);
        let backing = m.new_frame(SOURCE);
        m.map(BASE, backing, READ | EXECUTE, &mut ix).unwrap();
        m.address_range(BASE, PAGE as u64);
        (m, ix)
    }
    fn draft(m: &Memory, pc: u64) -> Draft {
        let mut work = Work::default();
        let op = decode_for_entry(m, pc, &mut work).unwrap().rule.instruction;
        Draft::discover(m, pc, op, &mut work, None, true).unwrap()
    }
    // Either stream by itself verifies in the same source. The second
    // discovered one must never turn the first into an ordinary span.
    let a = (BASE, BASE + 8, BASE + 10);
    let b = (BASE + 5, BASE + 17, BASE + 19);
    for (first, second) in [(a, b), (b, a)] {
        let (memory, mut index) = owner();
        let mut spans = RegisterSpans::default();
        let (foreign, mut other_index) = owner();
        let mut own_table = RegisterSpans::default();
        own_table.admit(draft(&foreign, second.0), &foreign, &mut other_index).unwrap();
        assert!(matches!(own_table.at(second.1), Some(Reached::Checked(_))));
        spans.admit(draft(&memory, first.0), &memory, &mut index).unwrap();
        let before = (index.live(), index.subscriptions(), index.work());
        let foreign_before = (other_index.live(), other_index.subscriptions(), other_index.work());
        assert_eq!(spans.admit(draft(&foreign, second.0), &foreign, &mut other_index), Err(CutRefusal::Owner));
        assert_eq!(spans.admit(draft(&memory, second.0), &memory, &mut other_index), Err(CutRefusal::Owner));
        assert!(spans.at(second.0).is_none());
        assert_eq!((other_index.live(), other_index.subscriptions(), other_index.work()), foreign_before);
        for _ in 0..2 {
            assert_eq!(spans.admit(draft(&memory, second.0), &memory, &mut index), Err(CutRefusal::Overlap));
            assert!(matches!(spans.at(second.0), Some(Reached::Refused(CutRefusal::Overlap))));
            assert_eq!((index.live(), index.subscriptions(), index.work()), before);
            let Some(Reached::Checked(cut)) = spans.at(first.1) else { panic!("checked branch was shadowed"); };
            assert_eq!(cut.head(), first.0);
            let mut cpu = Cpu { pc: first.1, flags: 1 << 6, ..Cpu::default() };
            let mut expected = cpu.clone();
            let funded = scalar_budget(&memory, &mut expected, first.2, 1);
            let permit = cut.authorize(&memory, &index, &cpu).unwrap();
            assert_eq!(crate::exec::checked_cut::publish(permit, &mut cpu, 1).unwrap().paid, funded);
            assert_eq!(cpu, expected);
        }
    }
}

#[test]
fn a_linked_only_owner_does_not_subscribe_or_select_a_checked_cut() {
    let (memory, span, _) = closed_payload(&[&[0x83, 0xc0, 3][..]; 2], Width::Dword, true);
    let mut index = SpanIndex::new(16);
    let mut table = RegisterSpans::default();
    let mut work = Work::default();
    let op = decode_for_entry(&memory, span.head, &mut work).unwrap().rule.instruction;
    let draft = Draft::discover(&memory, span.head, op, &mut work, None, false).unwrap();
    table.admit(draft, &memory, &mut index).unwrap();
    assert!(matches!(table.at(span.head), Some(Reached::Other(_))));
    assert_eq!(index.live(), 0);
    assert_eq!(index.subscriptions(), 0);
}

#[test]
fn an_ordinary_grant_pays_the_prefix_but_never_the_protected_start() {
    const BASE: u64 = 0x4000;
    const CUT: u64 = BASE + 6;
    const END: u64 = BASE + 16;
    const TEXT: &[u8] = &[
        0x83, 0xe8, 2, 0x83, 0xe8, 2,
        0x83, 0xc0, 3, 0x83, 0xc0, 3, 0xff, 0xc9, 0x75, 0xf6,
    ];
    for order in [[BASE, CUT], [CUT, BASE]] {
        for revoked in [false, true] {
            for split in [false, true] {
                let mut memory = Memory::default();
                let mut index = SpanIndex::new(16);
                let text = memory.new_frame(TEXT);
                memory.map(BASE, text, READ | EXECUTE, &mut index).unwrap();
                memory.address_range(BASE, PAGE as u64);
                let mut spans = RegisterSpans::default();
                let mut work = Work::default();
                for pc in order {
                    let op = decode_for_entry(&memory, pc, &mut work).unwrap().rule.instruction;
                    let draft = Draft::discover(&memory, pc, op, &mut work, None, true).unwrap();
                    spans.admit(draft, &memory, &mut index).unwrap();
                }
                let mut cpu = Cpu { pc: BASE, ..Cpu::default() };
                cpu.registers[0] = 0xffff_ffff_0000_0003;
                cpu.registers[1] = 2;
                let mut reference = cpu.clone();
                assert_eq!(scalar_budget(&memory, &mut reference, CUT, 64), 2);
                if revoked {
                    // Same bytes and same permissions, but an explicit
                    // generation revocation at the protected region.
                    memory.protect(BASE, READ | EXECUTE, &mut index).unwrap();
                }
                let Some(Reached::Other(ordinary)) = spans.at(BASE) else { panic!("missing ordinary prefix"); };
                let mut hot = HotLoops::new(BASE, PAGE as u32);
                if split {
                    assert_eq!(spans.run_other(ordinary, &mut cpu, &memory, 1, &mut hot).unwrap(), Some(1));
                    assert_eq!(spans.run_other(ordinary, &mut cpu, &memory, 64, &mut hot).unwrap(), Some(1));
                } else {
                    assert_eq!(spans.run_other(ordinary, &mut cpu, &memory, 64, &mut hot).unwrap(), Some(2));
                }
                assert_eq!(cpu, reference);
                assert_eq!(cpu.pc, CUT);
                let Some(Reached::Checked(cut)) = spans.at(cpu.pc) else { panic!("selection bypassed the protected start"); };
                if revoked {
                    assert_eq!(cut.authorize(&memory, &index, &cpu).err(), Some(CutRefusal::Generation));
                    assert_eq!(cpu, reference);
                } else {
                    let paid = scalar_budget(&memory, &mut reference, END, 62);
                    let authority = cut.authorize(&memory, &index, &cpu).unwrap();
                    assert_eq!(crate::exec::checked_cut::publish(authority, &mut cpu, 62).unwrap().paid, paid);
                    assert_eq!(cpu, reference);
                }
            }
        }
    }
}

#[test]
fn a_forward_suffix_redispatches_before_wrapping_into_an_earlier_refusal() {
    let (memory, ordinary, _) = closed_payload(&[&[0x83, 0xc0, 3][..]; 2], Width::Dword, true);
    let head = ordinary.head;
    let refusal = ordinary.pc(1);
    let mut registry = RegisterSpans::default();
    // Isolate the boundary invariant from the reason an owner recorded it.
    registry.refuse(refusal, CutRefusal::Generation, &memory, &mut SpanIndex::new(1));
    let mut hot = HotLoops::new(head, PAGE as u32);
    let mut cpu = Cpu { pc: ordinary.pc(2), ..Cpu::default() };
    cpu.registers[1] = 3;
    assert_eq!(registry.run_other(&ordinary, &mut cpu, &memory, 100, &mut hot).unwrap(), Some(2));
    assert_eq!(cpu.pc, head);
    assert_eq!(cpu.registers[1], 2);
    assert_eq!(registry.run_other(&ordinary, &mut cpu, &memory, 100, &mut hot).unwrap(), Some(1));
    assert_eq!(cpu.pc, refusal);
    let stopped = cpu.clone();
    assert_eq!(registry.run_other(&ordinary, &mut cpu, &memory, 99, &mut hot), Err(CutRefusal::Entry));
    assert_eq!(cpu, stopped);
}

#[test]
fn resident_funding_checks_real_prefix_starts_not_nearby_bytes() {
    const BASE: u64 = 0x5000;
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(16);
    let image = memory.new_frame(&[0x83, 0xc0, 1, 0x83, 0xc0, 1, 0x83, 0xc0, 1, 0x0f, 5]);
    memory.map(BASE, image, READ | EXECUTE, &mut index).unwrap();
    memory.address_range(BASE, PAGE as u64);
    let (prefix, _, _) = resident::Prefix::discover(&memory, BASE, false).unwrap();
    let mut spans = RegisterSpans::default();
    spans.refuse(BASE + 4, CutRefusal::Bytes, &memory, &mut index); // not a start of this prefix
    spans.refuse(BASE + 6, CutRefusal::Bytes, &memory, &mut index); // exact next authority
    let mut cpu = Cpu { pc: BASE, ..Cpu::default() };
    assert_eq!(prefix.run_until(&mut cpu, &memory, 9, |first, last, step| {
        spans.first_protected_on(first, last, step)
    }), Some(2));
    assert_eq!(cpu.pc, BASE + 6);
    assert!(spans.protects(cpu.pc));
    assert_eq!(cpu.registers[0], 2);
}


#[test]
fn variable_byte_lengths_keep_paid_prefixes_and_every_true_start() {
    let cases: &[&[&[u8]]] = &[
        &[&[0x83, 0xc0, 0xff], &[0x83, 0xc0, 0xff], &[0x2d, 1, 0, 0, 0],
            &[0x83, 0xe8, 1], &[0x05, 9, 1, 0, 0]],
        &[&[0x48, 0x83, 0xc0, 0xff], &[0x48, 0x83, 0xc0, 0xff], &[0x48, 0x2d, 1, 0, 0, 0],
            &[0x48, 0x83, 0xe8, 1], &[0x48, 0x05, 9, 1, 0, 0]],
    ];
    for &instructions in cases {
        for width in [Width::Dword, Width::Qword] {
            let (memory, old_span, end) = closed_payload(instructions, width, true);
            let head = old_span.head;
            let mut index = SpanIndex::new(8);
            let mut work = Work::default();
            let first = decode_for_entry(&memory, head, &mut work).unwrap().rule.instruction;
            let mut reached = RegisterSpans::default();
            let draft = Draft::discover(&memory, head, first, &mut work, None, true).unwrap();
            reached.admit(draft, &memory, &mut index).unwrap();
            let Some(Reached::Checked(cut)) = reached.at(head) else { panic!("lost ordered cut"); };
            let starts = (0..old_span.plan.length).map(|i| old_span.pc(i)).collect::<Vec<_>>();

            for low in head - 1..=end {
                for high in low..=end + 1 {
                    for stride in 1..=15 {
                        assert_eq!(reached.first_protected_on(low, high, stride), starts.iter().copied()
                            .find(|&pc| low <= pc && pc <= high && (pc - low) % stride == 0));
                    }
                }
            }
            for &pc in &starts {
                assert!(matches!(reached.at(pc), Some(Reached::Checked(_))));
                for seed in [0, 1, 0x7654_3210_ffff_fffe, 0x7fff_ffff_7fff_ffff, u64::MAX] {
                    for counter in [0, 1, 2, 5] {
                        for flags in [0x202, 0x203, 0x247] {
                            let mut initial = Cpu { pc, flags, ..Cpu::default() };
                            initial.registers[0] = seed;
                            initial.registers[1] = counter;
                            for split in 0..=21 {
                                let mut actual = initial.clone();
                                let mut expected = initial.clone();
                                for q in [split, 31 - split] {
                                    if actual.pc == end { break; }
                                    let grant = cut.authorize(&memory, &index, &actual).unwrap();
                                    let result = crate::exec::checked_cut::publish(grant, &mut actual, q).unwrap();
                                    assert_eq!(result.paid, scalar_budget(&memory, &mut expected, end, q));
                                    assert_eq!(actual, expected, "pc={pc:x} seed={seed:x} count={counter} split={split}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_missing_or_forged_run_never_subscribes_to_the_owner() {
    let first = &[0x83, 0xc0, 3][..];
    let last = &[0x2d, 1, 0, 0, 0][..];
    let (memory, old_span, _) = closed_payload(&[first, first, last, last], Width::Dword, true);
    let head = old_span.head;
    let mut work = Work::default();
    let instruction = decode_for_entry(&memory, head, &mut work).unwrap().rule.instruction;
    for omit_ordinal in [true, false] {
        let mut draft = Draft::discover(&memory, head, instruction, &mut work, None, true).unwrap();
        let mut table = RegisterSpans::default();
        let mut index = SpanIndex::new(8);
        let Draft::Loop(tape) = &mut draft else { panic!("missing trace") };
        if omit_ordinal {
            tape.body[0].count -= 1;
        } else {
            // Keep the claimed first record correct; the later copy must
            // independently be seen to have those same executable bytes.
            let last = &mut tape.bytes[2 * (first.len() + last.len()) - 1];
            *last ^= 1;
        }
        assert_eq!(table.admit(draft, &memory, &mut index), Err(CutRefusal::Meaning));
        assert_eq!(index.live(), 0);
        assert!(matches!(table.at(head), Some(Reached::Refused(CutRefusal::Meaning))));
    }
}

#[test]
fn protected_gaps_survive_alternating_resumes_but_never_a_new_directory_or_refusal() {
    let (memory, mut index, span, _, _) = fixture();
    let mut table = RegisterSpans::default();
    let overlap = Overlap::default();
    let mut inspected = 0;
    let mut query = |t: &RegisterSpans| overlap.check(t.revision, || {
        (0..4096).any(|i| {
            inspected += 1;
            t.protects(0x8000 + i)
        })
    });
    table.refuse(ENTRY + 8, CutRefusal::Overlap, &memory, &mut index);
    // The end at ordinal three covers every intervening ordinal.
    assert_eq!(span.first_protected_from(&table, 2), Some(3));
    assert_eq!(span.first_protected_from(&table, 0), Some(3));
    for i in 0..10000 {
        let at = i % 5;
        assert_eq!(span.first_protected_from(&table, at), (at <= 3).then_some(3));
        assert!(!query(&table));
    }
    assert_eq!(span.gaps.borrow().from.len(), 2);
    table.refuse(ENTRY + 3, CutRefusal::Overlap, &memory, &mut index);
    assert_eq!(span.first_protected_from(&table, 0), Some(1));
    assert_eq!(span.first_protected_from(&table, 2), Some(3));
    table.refuse(0x8002, CutRefusal::Overlap, &memory, &mut index);
    for _ in 0..10000 { assert!(query(&table)); }
    let mut other = RegisterSpans::default();
    other.refuse(ENTRY + 10, CutRefusal::Overlap, &memory, &mut index);
    assert_eq!(span.first_protected_from(&other, 0), Some(4));
    assert!(!query(&other));
    assert_eq!(inspected, 4096 + 3 + 4096);
}

#[test]
fn mixed_width_residues_and_isolated_writers_restore_every_flag_cut() {
    let cases: &[&[&[u8]]] = &[
        // The last truncation can follow a projection or precede another one.
        &[&[0x83,0xc0,3], &[0x83,0xc0,3], &[0x48,0x83,0xe0,0x1f],
          &[0x48,0x83,0xe8,0x71], &[0x83,0xc0,1], &[0x48,0x83,0xc0,0xfb],
          &[0x83,0xe8,2], &[0x48,0x83,0xc0,0x7e], &[0x83,0xe0,0x1f]],
        // Three kinds of bit assignment, with an intervening flag consumer at a cut.
        &[&[0x83,0xf0,0xff], &[0x83,0xf0,0xff], &[0x83,0xc8,0xf0],
          &[0x48,0xff,0xc3], &[0x83,0xe0,0x33], &[0x83,0xf0,0x7e], &[0x83,0xf0,0x7e]],
        &[&[0x48,0x11,0xc0], &[0x48,0x11,0xc0], &[0x48,0xff,0xc3], &[0x48,0xff,0xcb]],
        &[&[0x83,0xd8,0xff], &[0x83,0xd8,0xff], &[0xff,0xc3], &[0xff,0xc3]],
        &[&[0x48,0xff,0xc3], &[0x48,0xff,0xc3], &[0x48,0x11,0xf0], &[0x48,0xff,0xcb]],
    ];
    for &body in cases {
        let (memory, span, end) = closed_payload(body, Width::Qword, true);
        for seed in [0, 1, 0x8000_0000, 0xffff_fffe, 1 << 63, u64::MAX] {
            for flags in [0x202, 0x203, 0x8d7] {
                let mut start = Cpu { pc: span.head, flags, ..Cpu::default() };
                start.registers[0] = seed;
                start.registers[1] = 7;
                start.registers[3] = !seed;
                start.registers[6] = seed.rotate_left(13);
                let mut expected = start.clone();
                for n in 1..=span.plan.length * 7 {
                    let last = expected.pc;
                    assert_eq!(scalar_budget(&memory, &mut expected, end, 1), 1);
                    let mut cpu = start.clone();
                    assert_eq!(span.plan.prefix(&mut cpu, n, |_| None), Some((n, last)), "body={body:x?} seed={seed:x} flags={flags:x} n={n}");
                    assert_eq!(cpu, expected, "body={body:x?} seed={seed:x} flags={flags:x} n={n}");
                }
            }
        }
    }
}

#[test]
fn residue_index_skips_off_phase_starts_without_expanding_long_runs() {
    let mut index = Starts::default();
    for i in 0..4096 { index.insert(2 * i + 1, 1, 1); }
    assert_eq!(index.first_on(0, 8192, 2), None);
    let base = u64::MAX - u64::from(u32::MAX - 1) * 13;
    index.insert(base, 13, u32::MAX);
    assert!(index.runs.len() <= 120);
    for stride in 1..=15 {
        for first in u64::MAX - 250..=u64::MAX {
            let expected = (first..=u64::MAX).step_by(stride as usize).find(|pc| (pc - base) % 13 == 0);
            assert_eq!(index.first_on(first, u64::MAX, stride), expected);
        }
    }
    // A refused PC in the middle of an instruction must win before the
    // next checked start, without shadowing an earlier start of the run.
    index.insert(base + 1, 1, 1);
    assert_eq!(index.first_on(base, base + 42, 1), Some(base));
    assert_eq!(index.first_on(base + 1, base + 42, 1), Some(base + 1));
    assert_eq!(index.first_on(base + 2, base + 42, 1), Some(base + 13));
}
