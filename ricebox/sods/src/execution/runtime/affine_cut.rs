//! Reconstruct a paid prefix of an owner-authorized translation/countdown
//! cut. No guest instructions are replayed and no host effect occurs here.
use crate::{
    cpu::{Cpu, ZF, effect::RegisterEffect},
    runtime::CutRefusal,
    verifieder::{cut::Authorized, observation::{Event, Grant}, polynomial::Polynomial},
    x86::{Alu, Register, Width},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    pub paid: u32,
    pub exit: bool,
    pub returned: bool,
}

enum Writes {
    Linear([Option<(Register, Width, u64)>; 2]),
    Registers([u64; 16]),
}

struct Transition {
    paid: Applied,
    writes: Writes,
    flags: u64,
    pc: u64,
}

impl Transition {
    fn publish(self, cpu: &mut Cpu) -> Applied {
        match self.writes {
            Writes::Linear(writes) => {
                for (r, w, value) in writes.into_iter().flatten() { cpu.write(r, w, value); }
            }
            Writes::Registers(words) => cpu.registers = words,
        }
        cpu.flags = self.flags;
        cpu.pc = self.pc;
        self.paid
    }
}

/// DEC first reaches zero at the initial count, or after the full modulus
/// when initially zero. No u32-sized grant can pay that many DEC writes.
fn first_countdown(grant: Grant, count: u64, flags: u64) -> Option<Event> {
    let branch = grant.length - 1;
    grant.candidate(branch, |_, _| {
        let pending = grant.start == branch;
        if pending && flags & ZF != 0 { return Some(0); }
        (count != 0).then(|| count - u64::from(!pending))
    })
}

fn linear(cut: Authorized<'_>, cpu: &Cpu, budget: u32) -> Transition {
    let clock = cut.countdown().unwrap();
    let count = cut.length() - 2;
    let b = u64::from(count);
    let lap = b + 2;
    let start = u64::from(cut.position);
    let distance = lap - start;
    let input_clock = cpu.read(clock.register, clock.width);
    // At first JNZ use the incoming live ZF. After that, (lap,JNZ)
    // is the earliest event lexicographically, clipped before arithmetic.
    let grant = Grant { length: lap as u32, start: cut.position, budget };
    let event = first_countdown(grant, input_clock, cpu.flags);
    let paid = event.map_or(budget, |hit| grant.paid(hit));
    if paid == 0 {
        return Transition {
            paid: Applied { paid, exit: false, returned: false },
            writes: Writes::Linear([None, None]), flags: cpu.flags, pc: cpu.pc,
        };
    }
    let used = u64::from(paid);
    let exit = event.is_some();
    let suffix = used.min(distance);
    let complete = (used - suffix) / lap;
    let remainder = (used - suffix) % lap;
    let first_body = start.min(b) as u32;
    let end_body = (start + suffix).min(b) as u32;
    let final_prefix = remainder.min(b) as u32;
    let last_body = if final_prefix != 0 { Some(final_prefix - 1) }
        else if complete != 0 { Some(count - 1) }
        else if first_body < end_body { Some(end_body - 1) }
        else { None };
    let dec_count = u64::from(start <= b && b < start + suffix) + complete + u64::from(b < remainder);
    let last = (start + used - 1) % lap;
    let mut flags = cpu.flags;
    let write_body = last_body.map(|ordinal| {
        let body = cut.producer(ordinal);
        // The paid payload is suffix + whole laps + prefix. Invert only
        // the final real producer to recover its inputs for precise flags.
        let change = cut.prefix_delta(end_body).wrapping_sub(cut.prefix_delta(first_body))
            .wrapping_add(cut.prefix_delta(count).wrapping_mul(complete))
            .wrapping_add(cut.prefix_delta(final_prefix));
        let before = cpu.read(body.register, body.width).wrapping_add(change).wrapping_sub(body.delta(1));
        let (value, next_flags) = Cpu::arithmetic_result(flags, body.producer, body.width, before, body.operand);
        flags = next_flags;
        (body.register, body.width, value)
    });
    let write_clock = (dec_count != 0).then(|| {
        let value = input_clock.wrapping_sub(dec_count) & clock.width.mask();
        if last >= b {
            // DEC preserves the final payload CF or the incoming CF if
            // there was no payload. JNZ itself never modifies flags.
            flags = Cpu::arithmetic_result(flags, Alu::Dec, clock.width, value.wrapping_add(1), 1).1;
        }
        (clock.register, clock.width, value)
    });
    Transition {
        paid: Applied { paid, exit, returned: used >= distance && (!exit || used > distance) },
        writes: Writes::Linear([write_body, write_clock]),
        flags,
        pc: if exit { cut.exit() } else { cut.pc(((start + used) % lap) as u32) },
    }
}

struct Patch {
    cpu: Cpu,
    paid: Applied,
}

impl Patch {
    fn fragment(&mut self, plan: &Polynomial, at: u32, count: u32) {
        let steps = &plan.steps[at as usize..(at + count) as usize];
        for (i, s) in steps.iter().enumerate() {
            let target = s.effect.apply(&mut self.cpu, s.next);
            self.cpu.pc = target.unwrap_or(s.next);
            self.paid.paid += 1;
            if matches!(s.effect, RegisterEffect::Branch { .. }) {
                let taken = target.is_some();
                let closing = at as usize + i + 1 == plan.steps.len();
                self.paid.exit = (taken && !closing) || (!taken && closing);
                self.paid.returned |= taken && closing;
                if taken || closing { return; }
            }
        }
    }

    fn into_transition(self) -> Transition {
        Transition { paid: self.paid, writes: Writes::Registers(self.cpu.registers), flags: self.cpu.flags, pc: self.cpu.pc }
    }
}

fn polynomial(cut: &Authorized<'_>, plan: &Polynomial, cpu: &Cpu, budget: u32) -> Result<Transition, CutRefusal> {
    // Work on a shadow CPU. Only the verified final transition is published.
    let mut patch = Patch { cpu: cpu.clone(), paid: Applied { paid: 0, exit: false, returned: false } };
    let length = cut.length();
    if cut.position != 0 {
        // An arbitrary interior entry has its own values and live flags.
        // It establishes a complete-lap origin only by an actual return.
        patch.fragment(plan, cut.position, budget.min(length - cut.position));
    }
    if patch.paid.exit || patch.paid.paid == budget { return Ok(patch.into_transition()); }
    let grant = Grant { length, start: 0, budget: budget - patch.paid.paid };
    let event = plan.first_event(&patch.cpu.registers, grant)?;
    let count = event.map_or(grant.budget, |hit| grant.paid(hit));
    // Keep one preceding full lap, when present, to materialize the flags
    // entering the final partial lap. Each admitted full lap kills incoming
    // arithmetic flags, and no branch consumes them before its own producer.
    let skip = ((count - 1) / length).saturating_sub(1);
    if skip != 0 {
        patch.cpu.registers = plan.advance(&patch.cpu.registers, u64::from(skip));
        patch.paid.paid += skip * length;
        patch.paid.returned = true;
    }
    let remaining = count - skip * length;
    let prior = patch.paid.paid;
    patch.fragment(plan, 0, remaining.min(length));
    if remaining > length && !patch.paid.exit {
        patch.fragment(plan, 0, remaining - length);
    }
    if patch.paid.paid - prior != remaining || patch.paid.exit != event.is_some() {
        return Err(CutRefusal::Meaning);
    }
    Ok(patch.into_transition())
}

pub(crate) fn publish(cut: Authorized<'_>, cpu: &mut Cpu, budget: u32) -> Result<Applied, CutRefusal> {
    let transition = match cut.polynomial() {
        Some(plan) => polynomial(&cut, plan, cpu, budget)?,
        None => linear(cut, cpu, budget),
    };
    Ok(transition.publish(cpu))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cache::SpanIndex,
        compiler::affine_cut::{Countdown, Translation},
        memory::{EXECUTE, Memory, PAGE, READ, WRITE},
        rule::{EntryDecode, Work, decode_for_entry},
        verifieder::cut::{CheckedCut, CutInterval as Candidate},
        x86::{Instruction, Operand},
    };
    const HEAD: u64 = 0x1ff8;

    fn fixture(body_width: Width, clock_width: Width)
        -> (Memory, SpanIndex, Candidate, crate::memory::FrameHandle)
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

    fn install(bytes: &[u8]) -> (Memory, SpanIndex, crate::memory::FrameHandle) {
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
                Instruction::Mov(Width::Qword, Operand::Register(dst), Operand::Register(src)) => {
                    cpu.write(dst, Width::Qword, cpu.read(src, Width::Qword));
                    next
                }
                Instruction::Multiply(Width::Qword, dst, Operand::Register(a), Operand::Register(b)) => {
                    let (v, flags) = Cpu::signed_product(cpu.flags, Width::Qword,
                        cpu.read(a, Width::Qword), cpu.read(b, Width::Qword));
                    cpu.write(dst, Width::Qword, v);
                    cpu.flags = flags;
                    next
                }
                Instruction::Alu(op, Width::Qword, Operand::Register(dst), Operand::Register(src)) => {
                    let (v, flags) = Cpu::arithmetic_result(cpu.flags, op, Width::Qword,
                        cpu.read(dst, Width::Qword), cpu.read(src, Width::Qword));
                    if op != Alu::Compare { cpu.write(dst, Width::Qword, v); }
                    cpu.flags = flags;
                    next
                }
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
                    let grant = Grant { length, start, budget };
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
        use crate::verifieder::cut::PolynomialMeaning;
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
        let meaning = PolynomialMeaning::from_decoded(&witness).unwrap();
        let end = HEAD + bytes.len() as u64;
        assert_eq!((meaning.head(), meaning.exit()), (HEAD, end));
        let cut = meaning.bind(&memory, &mut index).unwrap();
        for pc in witness.iter().map(EntryDecode::pc) {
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
        use crate::verifieder::cut::PolynomialMeaning;
        let proven: &[u8] = &[
            0x4d,0x89,0xc3, 0x4d,0x0f,0xaf,0xd9, 0x4d,0x01,0xda,
            0x49,0x83,0xc0,1, 0x49,0x83,0xc1,1, 0x4d,0x39,0xe2,
            0x74,5, 0x48,0xff,0xc9, 0x75,228,
        ];
        for (offset, replacement) in [
            (6, 0xda), // y now multiplies itself by another input.
            (21, 0x72), // JC reads carry, not the certified zero relation.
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
            assert!(PolynomialMeaning::from_decoded(&source).is_none(), "offset {offset}");
            assert_eq!(index.live(), 0);
        }
    }

}
