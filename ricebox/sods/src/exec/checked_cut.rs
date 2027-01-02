//! Apply an authorized prefix to a shadow CPU. Publish only after the
//! complete grant or the first real departure, including a mid-run entry.
use crate::{arch::x86::Cpu, exec::CutRefusal, solver::cut::Authorized};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    pub paid: u32,
    pub exit: bool,
    pub returned: bool,
}

pub(crate) fn publish(cut: Authorized<'_>, cpu: &mut Cpu, budget: u32) -> Result<Applied, CutRefusal> {
    execute(cut.plan(), (cut.step, cut.position), cpu, budget)
}

/// Quote a single interval from the real PC. A partial lap can depend
/// on incoming flags. Use the same interpreter on a private copy, then
/// include the suffix in the offer only if it really reached the head.
pub(crate) fn next_grant(cut: Authorized<'_>, cpu: &Cpu) -> u32 {
    let plan = cut.plan();
    if cut.position == 0 {
        return plan.next_grant(cpu, u32::MAX);
    }
    let mut head = cpu.clone();
    let remaining = plan.length - cut.position;
    let Ok(prefix) = run(plan, (cut.step, cut.position), &mut head, remaining, true) else { return 0 };
    if prefix.exit { return prefix.paid; }
    if head.pc != plan.steps[0].pc { return 0; }
    let units = plan.next_grant(&head, u32::MAX - prefix.paid);
    if units == 0 { 0 } else { prefix.paid + units }
}

/// All register tapes use this same budget, branch and publication rule.
/// A dynamic edge may close the lap only while the live target agrees.
pub(crate) fn execute(
    plan: &crate::solver::polynomial::Polynomial, position: (usize, u32), cpu: &mut Cpu, budget: u32,
) -> Result<Applied, CutRefusal> {
    run(plan, position, cpu, budget, false)
}

fn run(
    plan: &crate::solver::polynomial::Polynomial, position: (usize, u32), cpu: &mut Cpu, budget: u32,
    stop_at_head: bool,
) -> Result<Applied, CutRefusal> {
    let head = plan.steps[0].pc;
    let target = plan.steps.last().unwrap().indirect();
    // On a parameter change the new polynomial closure may exceed the
    // representation bound. All steps remain exact, including live flags.
    let mut shadow = cpu.clone();
    let mut result = Applied { paid: 0, exit: false, returned: false };
    let (mut i, mut at) = position;
    while result.paid < budget {
        if at == 0 && target.is_none_or(|r| shadow.registers[r.index as usize] == head) {
            for lap in &plan.laps {
                if plan.laps.len() > 1 && (budget - result.paid) / lap.length < 2 { continue; }
                let binding = lap.model(&plan.steps, &shadow.registers);
                let Some(model) = binding.as_ref() else { continue };
                let (paid, returned, _) = model.skip(&plan.steps, &mut shadow, budget - result.paid)?;
                if paid == 0 { continue; }
                result.paid += paid;
                result.returned |= returned;
                if shadow.pc != head {
                    if let Some(pos) = plan.locate(shadow.pc) {
                        (i, at) = pos;
                    } else {
                        result.exit = true;
                    }
                }
                break;
            }
        }
        if result.exit || result.paid == budget { break; }
        let step = &plan.steps[i];
        if step.indirect().is_some_and(|r| shadow.registers[r.index as usize] != head) {
            break;
        }
        let count = (step.ordinal + step.count - at).min(budget-result.paid);
        step.apply(&mut shadow, count, budget - result.paid);
        result.paid += count;
        if shadow.pc == head {
            result.returned = true;
            at = 0;
            i = 0;
            if stop_at_head { break; }
        } else if shadow.pc == step.end() && at + count < plan.length {
            at += count;
            i += 1;
        } else if plan.laps.len() > 1 && let Some(pos) = plan.locate(shadow.pc) {
            (i, at) = pos;
        } else if let Some(lap) = plan.laps.first()
            && let Some(join) = lap.model(&plan.steps, &shadow.registers).as_ref().and_then(|m| m.join(at, shadow.pc)) {
            at = join;
            i = plan.steps.partition_point(|s| s.ordinal < at);
        } else {
            result.exit = at + count == step.ordinal + step.count;
            if !result.exit { at += count; }
            break;
        }
    }
    if !result.exit {
        plan.remember(shadow.pc, i, at);
    }
    cpu.registers = shadow.registers;
    cpu.flags = shadow.flags;
    cpu.pc = shadow.pc;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mem::index::SpanIndex,
        solver::observation::{Grant, Event},
        solver::cut::Trace,
        jit::witness::{Countdown, Translation, WitnessedRun},
        mem::{EXECUTE, Memory, PAGE, READ, WRITE},
        exec::rules::{EntryDecode, Work, decode_for_entry},
        solver::cut::{CheckedCut, CutInterval as Candidate},
        arch::x86::decode::{Alu, Register, Width, Instruction, Operand},
    };
    const HEAD: u64 = 0x1ff8;

    fn fixture(body_width: Width, clock_width: Width)
        -> (Memory, SpanIndex, Candidate, crate::mem::FrameHandle)
    {
        let body = if body_width == Width::Dword { &[0x83, 0xc0, 3][..] } else { &[0x48, 0x83, 0xe8, 3] };
        let mut bytes = body.repeat(2);
        let clock = if clock_width == Width::Dword { &[0xff, 0xc9][..] } else { &[0x48, 0xff, 0xc9] };
        bytes.extend_from_slice(clock);
        let branch = HEAD + bytes.len() as u64;
        bytes.extend_from_slice(&[0x75, -((bytes.len() + 2) as i8) as u8]);
        let candidate = Candidate {
            head: HEAD,
            body: Translation::from_decoded(Instruction::Alu(
                if body_width == Width::Dword { Alu::Add } else { Alu::Sub },
                body_width, Operand::Register(Register { index: 0, high: false }), Operand::Immediate(3),
            )).unwrap(),
            body_len: body.len() as u8, body_count: 2,
            clock: Countdown { register: Register { index: 1, high: false }, width: clock_width },
            branch, exit: HEAD + bytes.len() as u64, bytes,
        };
        let (memory, index, second) = install(&candidate.bytes);
        (memory, index, candidate, second)
    }

    fn install(bytes: &[u8]) -> (Memory, SpanIndex, crate::mem::FrameHandle) {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(16);
        let mut image = vec![0; PAGE - 8];
        image.extend_from_slice(bytes);
        let first = memory.new_frame(&image[..PAGE]);
        let second = memory.new_frame(&image[PAGE..]);
        memory.map(0x1000, first, READ | EXECUTE, &mut index).unwrap();
        memory.map(0x2000, second, READ | EXECUTE, &mut index).unwrap();
        memory.map(0x3000, second, READ | WRITE, &mut index).unwrap();
        (memory, index, second)
    }

    fn admit(candidate: Candidate, memory: &Memory, index: &mut SpanIndex) -> Result<CheckedCut, CutRefusal> {
        let mut work = Work::default();
        let dec = candidate.head + u64::from(candidate.body_len) * u64::from(candidate.body_count);
        let source = [candidate.head, dec, candidate.branch]
            .map(|pc| EntryDecode::read(memory, pc, &mut work).map_err(|_| CutRefusal::Bytes));
        let [body, latch, jump] = source;
        CheckedCut::admit(candidate, [body?, latch?, jump?], memory, index)
    }

    // This eager specification is a unit-test oracle only. It cannot be
    // selected by the real root when a checked cut refuses its authority.
    fn reference(memory: &Memory, cpu: &mut Cpu, end: u64, budget: u32) -> u32 {
        let mut work = Work::default();
        let mut paid = 0;
        while paid < budget && cpu.pc != end {
            let r = decode_for_entry(memory, cpu.pc, &mut work).unwrap().rule;
            let next = cpu.pc + u64::from(r.length);
            cpu.pc = match r.instruction {
                Instruction::Alu(op, width, Operand::Register(reg), Operand::Immediate(value)) => {
                    let word = cpu.arithmetic(op, width, cpu.read(reg, width), value);
                    if op != Alu::Compare { cpu.write(reg, width, word); }
                    next
                }
                Instruction::Shift(op, width, Operand::Register(reg), Operand::Immediate(n)) => {
                    let (word, flags) = Cpu::shift_result(cpu.flags, op, width, cpu.read(reg, width), n);
                    cpu.write(reg, width, word);
                    cpu.flags = flags;
                    next
                }
                Instruction::Mov(width, Operand::Register(dst), Operand::Register(src)) => {
                    cpu.write(dst, width, cpu.read(src, width));
                    next
                }
                Instruction::Multiply(Width::Qword, dst, Operand::Register(a), Operand::Register(b)) => {
                    let (v, flags) = Cpu::signed_product(cpu.flags, Width::Qword,
                        cpu.read(a, Width::Qword), cpu.read(b, Width::Qword));
                    cpu.write(dst, Width::Qword, v);
                    cpu.flags = flags;
                    next
                }
                Instruction::Alu(op, w, Operand::Register(dst), Operand::Register(src)) => {
                    let (v, flags) = Cpu::arithmetic_result(cpu.flags, op, w,
                        cpu.read(dst, w), cpu.read(src, w));
                    if op != Alu::Compare { cpu.write(dst, w, v); }
                    cpu.flags = flags;
                    next
                }
                Instruction::Jump(d) => next.wrapping_add_signed(d),
                Instruction::Branch(cc, d) if cpu.condition(cc) => next.wrapping_add_signed(d),
                Instruction::Branch(..) => next,
                _ => unreachable!(),
            };
            paid += 1;
        }
        paid
    }

    #[test]
    fn observer_windows_and_order_match_each_real_funded_position() {
        for length in 1..=7 {
            for start in 0..length {
                for budget in 0..=25 {
                    let grant = Grant { length, start, budget: budget.into() };
                    let active = |lap, position| (2 * lap + u64::from(position)) % 5 == 1;
                    let expected = (0..budget).find_map(|offset| {
                        let at = start + offset;
                        let event = Event { lap: u64::from(at / length), position: at % length };
                        active(event.lap, event.position).then_some((event, offset + 1))
                    });
                    let chosen = (0..length).rev().filter_map(|position| grant.candidate(position,
                        |lo, hi| (lo..=hi).find(|&lap| active(lap, position)))).min();
                    assert_eq!(chosen.map(|hit| (hit, grant.paid(hit))), expected);
                }
            }
        }
    }

    #[test]
    fn every_start_and_split_including_counter_wrap_and_live_jnz_flags() {
        for body_width in [Width::Dword, Width::Qword] {
            for clock_width in [Width::Dword, Width::Qword] {
                let (memory, mut index, candidate, _) = fixture(body_width, clock_width);
                let end = candidate.exit;
                let starts = [HEAD, HEAD + u64::from(candidate.body_len),
                    HEAD + 2 * u64::from(candidate.body_len), candidate.branch];
                let cut = admit(candidate, &memory, &mut index).unwrap();
                assert!(cut.contains_start(starts[1]));
                assert!(!cut.contains_start(starts[1] + 1));
                for pc in starts {
                    for counter in [0, 1, 2, 3, 4, 0x80000000, u64::MAX] {
                        for flags in [0x202, 0x203, 0x246, 0x8d7] {
                            let mut initial = Cpu { pc, flags, ..Cpu::default() };
                            initial.registers[0] = 0x9abc_dede_ffff_fffd;
                            initial.registers[1] = counter;
                            for first in 0..=25 {
                                let mut actual = initial.clone();
                                let mut expected = initial.clone();
                                for q in [first, 25 - first] {
                                    if actual.pc == end { break; }
                                    let permit = cut.authorize(&memory, &index, &actual).unwrap();
                                    let paid = publish(permit, &mut actual, q).unwrap();
                                    assert_eq!(paid.paid, reference(&memory, &mut expected, end, q));
                                    assert_eq!(paid.exit, expected.pc == end);
                                    assert_eq!(actual, expected, "pc={pc:x} counter={counter} flags={flags:x} first={first}");
                                }
                            }
                        }
                    }
                }
                cut.release(&mut index);
            }
        }
    }

    #[test]
    fn a_quote_from_each_start_includes_the_suffix_and_never_spends_the_grant() {
        let (memory, mut index, candidate, _) = fixture(Width::Dword, Width::Qword);
        let end = candidate.exit;
        let cut = admit(candidate, &memory, &mut index).unwrap();
        let mut initial = Cpu { pc: HEAD, ..Cpu::default() };
        initial.registers[1] = 37;
        for offset in 0..4 {
            let mut cpu = initial.clone();
            reference(&memory, &mut cpu, end, offset);
            let mut expected = cpu.clone();
            let units = next_grant(cut.authorize(&memory, &index, &cpu).unwrap(), &cpu);
            assert_eq!(units, 4 * 37 - offset);
            assert_eq!(cpu, expected);
            let applied = publish(cut.authorize(&memory, &index, &cpu).unwrap(), &mut cpu, units).unwrap();
            assert_eq!(applied.paid, reference(&memory, &mut expected, end, units));
            assert!(applied.exit);
            assert_eq!(cpu, expected);
        }
    }

    #[test]
    fn an_unchanged_restart_outlives_ordinary_cache_churn_but_not_explicit_remap() {
        let (mut memory, _, candidate, _) = fixture(Width::Dword, Width::Qword);
        let mut index = SpanIndex::new(4);
        let cut = admit(candidate, &memory, &mut index).unwrap();
        let mut cpu = Cpu { pc: HEAD, ..Cpu::default() };
        cpu.registers[1] = 4;
        let start = cut.authorize(&memory, &index, &cpu).unwrap();
        assert_eq!(publish(start, &mut cpu, 2).unwrap().paid, 2);
        let byte = memory.fetch(HEAD).unwrap().1;
        for i in 0..64 {
            assert!(index.insert(HEAD + i, i as u32, &[byte]).is_some());
        }
        assert_eq!(index.work().evictions, 62);
        assert!(cut.authorize(&memory, &index, &cpu).is_ok());
        let before = cpu.clone();
        // Keep bytes and permissions the same, but deliberately revoke
        // the current mapping. That is not a capacity eviction.
        memory.protect(HEAD & !4095, READ | EXECUTE, &mut index).unwrap();
        assert_eq!(cut.authorize(&memory, &index, &cpu).err(), Some(CutRefusal::Generation));
        assert_eq!(memory.fetch(HEAD).unwrap().1, byte);
        assert_eq!(cpu, before);
    }

    #[test]
    fn same_bytes_on_another_owner_or_after_revocation_are_not_authority() {
        let (mut memory, mut index, candidate, second) = fixture(Width::Dword, Width::Qword);
        let cut = admit(candidate, &memory, &mut index).unwrap();
        let (peer, mut peer_index, peer_candidate, _) = fixture(Width::Dword, Width::Qword);
        let peer_cut = admit(peer_candidate, &peer, &mut peer_index).unwrap();
        let cpu = Cpu { pc: HEAD, ..Cpu::default() };
        assert!(peer_cut.authorize(&peer, &peer_index, &cpu).is_ok());
        assert_eq!(cut.authorize(&peer, &peer_index, &cpu).err(), Some(CutRefusal::Owner));
        assert_eq!(cut.authorize(&memory, &peer_index, &cpu).err(), Some(CutRefusal::Owner));
        let mut trapped = cpu.clone();
        trapped.flags |= 1 << 8;
        assert_eq!(cut.authorize(&memory, &index, &trapped).err(), Some(CutRefusal::Trap));
        let (first, _) = memory.fetch(0x2000).unwrap();
        memory.write(0x3000, 1, u64::from(first ^ 1), &mut index).unwrap();
        memory.write(0x3000, 1, u64::from(first), &mut index).unwrap();
        assert_eq!(cut.authorize(&memory, &index, &cpu).err(), Some(CutRefusal::Generation));
        let (_, _, same, _) = fixture(Width::Dword, Width::Qword);
        let again = admit(same, &memory, &mut index).unwrap();
        memory.unmap(0x2000, &mut index);
        memory.map(0x2000, second, READ | EXECUTE, &mut index).unwrap();
        assert_eq!(again.authorize(&memory, &index, &cpu).err(), Some(CutRefusal::Generation));
        assert_eq!(cpu.pc, HEAD);
        assert_eq!(cpu.registers, [0; 16]);
    }

    #[test]
    fn declared_affinity_cannot_hide_real_effects_or_change_the_isa() {
        type Mutator = fn(&mut Candidate);
        let cases: &[(&str, Mutator)] = &[
            ("carry input", |c| c.bytes[1] = 0xd0), // ADC %eax, imm
            ("memory operand", |c| c.bytes[1] = 0x00), // ADD (%rax), imm
            ("effect at a later payload start", |c| c.bytes[4] = 0xf8), // CMP %eax, imm
            ("wrong width", |c| c.body.width = Width::Qword),
            ("exception instruction", |c| c.bytes[..3].copy_from_slice(&[0x0f, 0x0b, 0x90])),
            ("wrong predicate", |c| { let i = c.bytes.len() - 2; c.bytes[i] = 0x74; }),
            ("wrong controlled target", |c| *c.bytes.last_mut().unwrap() += 1),
            ("wrong retirement count", |c| c.body_count = 1),
            ("counter aliases payload", |c| c.clock.register = c.body.register),
        ];
        for &(name, change) in cases {
            let (_, _, mut candidate, _) = fixture(Width::Dword, Width::Qword);
            change(&mut candidate);
            let (memory, mut index, _) = install(&candidate.bytes);
            let result = admit(candidate, &memory, &mut index);
            assert!(matches!(result.err(), Some(CutRefusal::Meaning | CutRefusal::Bytes)), "{name}");
            assert_eq!(index.work().invalidated, 0, "{name}");
            assert_eq!(index.work().evictions, 0, "{name}");
        }
    }

    #[test]
    fn effective_prefixes_cannot_be_silently_erased() {
        for (prefix, field) in [(0xf0, 0), (0xf0, 1), (0xf0, 2), (0xf3, 0), (0xf2, 2), (0x66, 1)] {
            let (_, _, mut candidate, _) = fixture(Width::Dword, Width::Qword);
            match field {
                0 => {
                    candidate.bytes.insert(candidate.body_len as usize, prefix);
                    candidate.bytes.insert(0, prefix);
                    candidate.body_len += 1;
                    candidate.branch += 2;
                }
                1 => {
                    candidate.bytes.insert((candidate.branch - candidate.head - 3) as usize, prefix);
                    candidate.branch += 1;
                }
                _ => candidate.bytes.insert((candidate.branch - candidate.head) as usize, prefix),
            }
            candidate.exit = candidate.head + candidate.bytes.len() as u64;
            let length = candidate.bytes.len() as i8;
            *candidate.bytes.last_mut().unwrap() = (-length) as u8;
            let (memory, mut index, _) = install(&candidate.bytes);
            let got = admit(candidate, &memory, &mut index).err();
            assert!(matches!(got, Some(CutRefusal::Meaning | CutRefusal::Prefix | CutRefusal::Bytes)),
                "prefix 0x{prefix:x}, position {field}: {got:?}");
        }
    }

    #[test]
    fn page_generation_is_conservative_and_failed_subscription_rolls_back() {
        let (mut memory, mut index, candidate, second) = fixture(Width::Dword, Width::Qword);
        let cut = admit(candidate, &memory, &mut index).unwrap();
        assert_eq!(index.live(), 2);
        assert_eq!(index.subscriptions(), 4);
        let (_, untouched) = memory.fetch(0x1005).unwrap();
        assert!(index.watches_frame(untouched.frame));
        // The last byte of the second mapped frame is outside this cut.
        // Its writable alias still changes the whole frame generation,
        // conservatively revoking the checked cut without changing CPU.
        let address = 0x3000 + PAGE as u64 - 1;
        memory.write(address, 1, 0xa5, &mut index).unwrap();
        let cpu = Cpu { pc: HEAD, ..Cpu::default() };
        assert_eq!(cut.authorize(&memory, &index, &cpu).err(), Some(CutRefusal::Generation));
        assert_ne!(untouched.frame, memory.fetch(0x2000).unwrap().1.frame);
        cut.release(&mut index);
        assert_eq!(index.live(), 0);
        assert_eq!(index.subscriptions(), 0);
        assert!(!index.watches_frame(untouched.frame));
        assert!(!index.watches_frame(memory.fetch(0x2000).unwrap().1.frame));

        let (_, _, candidate, _) = fixture(Width::Dword, Width::Qword);
        let mut small = SpanIndex::new(2);
        let existing = small.insert(HEAD, 17, &[memory.fetch(HEAD).unwrap().1]).unwrap();
        let r = admit(candidate, &memory, &mut small);
        assert_eq!(r.err(), Some(CutRefusal::Capacity));
        assert_eq!(small.get(existing), Some(17));
        assert_eq!(small.work().evictions, 0);
        assert_eq!(small.live(), 1);
        assert_eq!(small.subscriptions(), 2);
        // The old rule remains on the other frame when this one remaps.
        memory.unmap(0x2000, &mut small);
        memory.map(0x2000, second, READ | EXECUTE, &mut small).unwrap();
        assert_eq!(small.get(existing), Some(17));
    }

    #[test]
    fn decoded_witness_alone_does_not_authorize_changed_bytes_or_lost_execute() {
        for change_permission in [false, true] {
            let (mut memory, mut index, candidate, _) = fixture(Width::Dword, Width::Qword);
            let dec = candidate.head + u64::from(candidate.body_len) * u64::from(candidate.body_count);
            let proof = [candidate.head, dec, candidate.branch]
                .map(|pc| EntryDecode::read(&memory, pc, &mut Work::default()).unwrap());
            if change_permission {
                memory.protect(0x2000, READ, &mut index).unwrap();
            } else {
                let (byte, _) = memory.fetch(0x2000).unwrap();
                memory.write(0x3000, 1, u64::from(byte ^ 1), &mut index).unwrap();
            }
            assert_eq!(CheckedCut::admit(candidate, proof, &memory, &mut index).err(), Some(CutRefusal::Bytes));
            assert_eq!(index.live(), 0);
            assert_eq!(index.subscriptions(), 0);
        }
    }

    #[test]
    fn wrong_semantics_and_insufficient_subscriptions_do_not_produce_a_cut() {
        let (memory, mut index, mut candidate, _) = fixture(Width::Dword, Width::Qword);
        candidate.body.operand += 1;
        assert_eq!(admit(candidate, &memory, &mut index).err(), Some(CutRefusal::Meaning));
        let (memory, _, candidate, _) = fixture(Width::Dword, Width::Qword);
        let mut tiny = SpanIndex::new(1);
        assert_eq!(admit(candidate, &memory, &mut tiny).err(), Some(CutRefusal::Capacity));
    }

    #[test]
    fn polynomial_cut_matches_each_real_interior_grant_and_first_of_two_exits() {
        // r10 += r8*r9; both inputs advance by one. JE checks y against
        // r12 before DEC/JNZ. Both exits reach the same actual PC.
        let instructions: &[&[u8]] = &[
            &[0x4d, 0x89, 0xc3], &[0x4d, 0x0f, 0xaf, 0xd9], &[0x4d, 0x01, 0xda],
            &[0x49, 0x83, 0xc0, 1], &[0x49, 0x83, 0xc1, 1], &[0x4d, 0x39, 0xe2],
            &[0x74, 5], &[0x48, 0xff, 0xc9], &[0x75, 229],
        ];
        let mut bytes = instructions.concat();
        assert_eq!(bytes.len(), 28);
        let back = -(bytes.len() as i8);
        *bytes.last_mut().unwrap() = back as u8;
        let (memory,mut index,_) = install(&bytes);
        let mut work = Work::default();
        let mut at = HEAD;
        let witness = instructions.iter().map(|b| {
            let record = EntryDecode::read(&memory, at, &mut work).unwrap();
            at += b.len() as u64;
            record
        }).collect::<Vec<_>>();
        let starts: Vec<_> = witness.iter().map(EntryDecode::pc).collect();
        let mut trace = Trace { body: witness.into_iter().map(|first| WitnessedRun { first, count: 1 }).collect(),
            bytes: bytes.clone() };
        let meaning = trace.take_verified(&[0;16]).unwrap().unwrap();
        let end = HEAD + bytes.len() as u64;
        assert_eq!((meaning.head(), meaning.exit()), (HEAD, end));
        let cut = meaning.bind(&memory, &mut index).unwrap();
        for pc in starts {
            for (x,z,y) in [(2,4,0),(u64::MAX,6,1),(i64::MAX as u64, 3, u64::MAX)] {
                for (counter,target) in [(1,23),(2,23),(5,23),(4,1),(0,82)] {
                    for flags in [0x203,0x247,0xa96] {
                        let mut initial = Cpu { pc, flags, ..Cpu::default() };
                        initial.registers[1] = counter;
                        initial.registers[8] = x;
                        initial.registers[9] = z;
                        initial.registers[10] = y;
                        initial.registers[11] = 0x1234_5678_9abc_def0;
                        initial.registers[12] = target;
                        for split in 0..=25 {
                            let mut actual = initial.clone();
                            let mut expected = initial.clone();
                            for budget in [split, 41-split] {
                                if actual.pc == end { break; }
                                let authorized = cut.authorize(&memory, &index, &actual).unwrap();
                                let result = publish(authorized, &mut actual, budget).unwrap();
                                assert_eq!(result.paid, reference(&memory, &mut expected, end, budget));
                                assert_eq!(actual, expected, "pc={pc:x} budget={budget} split={split} target={target}");
                            }
                        }
                    }
                }
            }
        }
    }


    #[test]
    fn recurrence_and_guard_failures_grant_no_polynomial_authority() {
        let proven: &[u8] = &[
            0x4d,0x89,0xc3, 0x4d,0x0f,0xaf,0xd9, 0x4d,0x01,0xda,
            0x49,0x83,0xc0,1, 0x49,0x83,0xc1,1, 0x4d,0x39,0xe2,
            0x74,5, 0x48,0xff,0xc9, 0x75,228,
        ];
        for (offset, replacement) in [
            (6, 0xda), // y now multiplies itself by another input.
            (21, 0x7a), // Parity is not implied by a zero test.
            (22, 1), // The early edge now targets another in-cut position.
        ] {
            let mut bytes = proven.to_vec();
            bytes[offset] = replacement;
            let (memory,index,_) = install(&bytes);
            let mut work = Work::default();
            let mut at = HEAD;
            let mut source = Vec::new();
            while at < HEAD + bytes.len() as u64 {
                let witness = EntryDecode::read(&memory, at, &mut work).unwrap();
                at += u64::from(witness.record().rule.length);
                source.push(witness);
            }
            let mut trace = Trace { bytes, body: source.into_iter().map(|first| WitnessedRun { first, count: 1 }).collect() };
            assert!(trace.take_verified(&[0;16]).unwrap().is_none(), "offset {offset}");
            assert_eq!(index.live(), 0);
        }
    }

    #[test]
    fn both_direct_returns_rebind_constants_at_every_start_and_split() {
        // cmp rcx,rax / je end / jb second / sub rcx,rax / jmp head
        // second: sub rax,rcx / jmp head
        let bytes =
            vec![0x48, 0x39, 0xc8, 0x74, 12, 0x72, 5, 0x48, 0x29, 0xc8, 0xeb, 244, 0x48, 0x29, 0xc1, 0xeb, 239];
        let end = HEAD + bytes.len() as u64;
        let (memory, mut index, _) = install(&bytes);
        let mut work = Work::default();
        let starts = [0, 3, 5, 7, 10, 12, 15].map(|d| HEAD + d);
        let body = starts
            .iter()
            .map(|&pc| WitnessedRun { first: EntryDecode::read(&memory, pc, &mut work).unwrap(), count: 1 })
            .collect();
        let mut trace = Trace { body, bytes };
        let cut = trace.take_verified(&[0; 16]).unwrap().unwrap().bind(&memory, &mut index).unwrap();
        for (a, b) in [(65, 1), (1, 65), (157, 34), (34, 157), (7, 7)] {
            for pc in starts {
                let mut input = Cpu { pc, flags: 0x203, ..Cpu::default() };
                input.registers[0] = a;
                input.registers[1] = b;
                if pc == HEAD && a.max(b) == 65 {
                    let grant = next_grant(cut.authorize(&memory, &index, &input).unwrap(), &input);
                    assert_eq!(grant, 64 * 5 + 2);
                }
                for split in 0..=38 {
                    let (mut actual, mut expected) = (input.clone(), input.clone());
                    for budget in [split, 92 - split] {
                        if actual.pc == end {
                            break;
                        }
                        let proof = cut.authorize(&memory, &index, &actual).unwrap();
                        assert_eq!(proof.plan().laps.len(), 2);
                        let result = publish(proof, &mut actual, budget).unwrap();
                        assert_eq!(result.paid, reference(&memory, &mut expected, end, budget));
                        assert_eq!(actual, expected, "pc={pc:x} a={a} b={b} split={split}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_word_that_is_only_added_or_compared_may_take_any_value() {
        for cc in [2, 3, 5, 7, 12, 15] {
            // mov edx,ecx / shl edx,3 / add rax,rdx / add rax,rbx / inc rcx / cmp rcx,r9 / jcc head
            let bytes = vec![0x89, 0xca, 0xc1, 0xe2, 3, 0x48, 1, 0xd0, 0x48, 1, 0xd8, 0x48, 0xff, 0xc1,
                0x4c, 0x39, 0xc9, 0x70 + cc, 237];
            let end = HEAD + bytes.len() as u64;
            let (memory, mut index, _) = install(&bytes);
            let mut work = Work::default();
            let body = [0, 2, 5, 8, 11, 14, 17].map(|d| HEAD + d).iter()
                .map(|&pc| WitnessedRun { first: EntryDecode::read(&memory, pc, &mut work).unwrap(), count: 1 })
                .collect();
            let mut trace = Trace { body, bytes };
            let mut cpu = Cpu { pc: HEAD, flags: 0x203, ..Cpu::default() };
            let cut = trace.take_verified(&cpu.registers).unwrap().unwrap().bind(&memory, &mut index).unwrap();
            for (addend, first, bound) in [(7, 0, 9), (u64::MAX, 0x1fff_fffc, 0x2000_0005), (1 << 63, 5, 2), (3, u64::MAX - 4, 3)] {
                for budget in [1, 6, 7, 20, 41, 64, 300] {
                    (cpu.registers[3], cpu.registers[1], cpu.registers[9]) = (addend, first, bound);
                    let (mut actual, mut expected) = (cpu.clone(), cpu.clone());
                    let paid = publish(cut.authorize(&memory, &index, &actual).unwrap(), &mut actual, budget).unwrap().paid;
                    assert_eq!(paid, reference(&memory, &mut expected, end, budget));
                    assert_eq!(actual, expected, "cc={cc} addend={addend:x} first={first:x} bound={bound:x} budget={budget}");
                }
            }
        }
    }

    #[test]
    fn a_masked_coordinate_preserves_order_live_flags_and_changing_parameters() {
        for reverse in [false, true] {
            for cc in [2, 3, 4, 5, 6, 7, 12, 13, 14, 15] {
                // add esi,eax / and edx,eax / cmp eax,ecx (either order) / jcc head
                let bytes = vec![1, 0xf0, 0x21, 0xd0, 0x39, if reverse { 0xc1 } else { 0xc8 }, 0x70 + cc, 0xf8];
                let (memory, mut index, _) = install(&bytes);
                let mut work = Work::default();
                let body = (0..4)
                    .map(|i| WitnessedRun {
                        first: EntryDecode::read(&memory, HEAD + 2 * i, &mut work).unwrap(),
                        count: 1,
                    })
                    .collect();
                let mut trace = Trace { body, bytes };
                let mut initial = Cpu { pc: HEAD, flags: 0x847, ..Cpu::default() };
                initial.registers[2] = 511;
                initial.registers[6] = 323;
                initial.registers[1] = 512;
                initial.registers[0] = u64::MAX - 1;
                let cut =
                    trace.take_verified(&initial.registers).unwrap().unwrap().bind(&memory, &mut index).unwrap();
                if !reverse && cc == 2 {
                    let proof = cut.authorize(&memory, &index, &initial).unwrap();
                    assert!(next_grant(proof, &initial) > 4_000_000_000);
                }
                for mask in [511, 1, 31, 0x7fff_ffff, 0x155, 0, 7] {
                    for bound in [0, 1, mask, mask + 1, u32::MAX as u64] {
                        initial.registers[2] = mask;
                        initial.registers[1] = bound;
                        for budget in [1, 2, 3, 5, 9, 18, 43, 128, 131] {
                            let (mut expected, mut actual) = (initial.clone(), initial.clone());
                            let proof = cut.authorize(&memory, &index, &actual).unwrap();
                            let done = publish(proof, &mut actual, budget).unwrap();
                            assert_eq!(done.paid, reference(&memory, &mut expected, HEAD + 8, budget));
                            assert_eq!(
                                actual, expected,
                                "reverse={reverse} cc={cc} mask={mask} bound={bound} budget={budget}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn projections_refuse_a_changing_mask_a_high_bit_consumer_and_an_unmasked_latch() {
        for bytes in [
            // add esi,eax / and edx,eax / dec edx / jnz
            vec![1, 0xf0, 0x21, 0xd0, 0xff, 0xca, 0x75, 0xf8],
            // add esi,eax / mov eax,edi / and edx,eax / jnz
            vec![1, 0xf0, 0x89, 0xc7, 0x21, 0xd0, 0x75, 0xf8],
            // and edx,eax / add esi,eax / cmp ecx,eax / jnz
            vec![0x21, 0xd0, 1, 0xf0, 0x39, 0xc8, 0x75, 0xf8],
        ] {
            let (memory, _, _) = install(&bytes);
            let mut work = Work::default();
            let body = (0..4)
                .map(|i| WitnessedRun {
                    first: EntryDecode::read(&memory, HEAD + 2 * i, &mut work).unwrap(),
                    count: 1,
                })
                .collect();
            let mut trace = Trace { body, bytes };
            assert!(trace.take_verified(&[511; 16]).unwrap().is_none());
        }
    }
}
