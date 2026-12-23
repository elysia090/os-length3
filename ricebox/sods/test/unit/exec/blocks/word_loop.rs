use super::*;
use crate::{arch::x86::CF, mem::{READ, WRITE, EXECUTE}};

const ENTRY: u64 = 0x8000;
const PAGE: u64 = 4096;

fn shape() -> WordLoop {
    WordLoop {
        source: 6, scratch: 0, counter: 1, width: Width::Dword, middle: 3,
        steps: [
            Step::Store { destination: 7 },
            Step::Advance { register: 6, writes_flags: true },
            Step::Advance { register: 7, writes_flags: true },
        ],
        offsets: [0, 3, 6, 10, 14, 16, 18],
    }
}

fn at(cpu: &mut Cpu, src: u64, dst: u64, count: u64, left: u32) -> Run<'_> {
    cpu.pc = ENTRY;
    cpu.registers[1] = count;
    cpu.registers[6] = src;
    cpu.registers[7] = dst;
    Run { cpu, shape: shape(), entry: ENTRY, left, phase: 0, last: 0 }
}

fn advance_before_store(writes_flags: bool) -> WordLoop {
    WordLoop {
        steps: [
            Step::Advance { register: 6, writes_flags },
            Step::Store { destination: 7 },
            Step::Advance { register: 7, writes_flags: false },
        ],
        offsets: [0, 3, 7, 10, 14, 16, 18],
        ..shape()
    }
}

#[test]
fn aliased_pages_follow_read_before_write_even_at_subword_distance() {
    for delta in [-11, 0, 1, 5, 8, 11, 160] {
        let mut m = Memory::default();
        let mut ix = SpanIndex::new(16);
        let mut bytes: Vec<u8> = (0..PAGE).map(|i| (i * 29 + i / 13) as u8).collect();
        let f = m.new_frame(&bytes);
        m.map(0x9000, f, READ, &mut ix).unwrap();
        m.map(0x1000, f, WRITE, &mut ix).unwrap();
        m.address_range(0x9000, PAGE);
        m.address_range(0x1000, PAGE);
        let offset = (64 + delta) as usize;
        let mut expected = 0;
        for i in 0..32 {
            let from = 64 + i * 8;
            let to = offset + i * 8;
            expected = u64::from_le_bytes(bytes[from..from + 8].try_into().unwrap());
            bytes.copy_within(from..from + 8, to);
        }
        let dst = 0x1000 + offset as u64;
        assert_eq!(m.copy_words(0x9040, dst, 32, &mut ix), Some((32, expected)));
        assert!(m.read(dst, 8).is_err());
        assert_eq!(m.bytes(0x9000, PAGE as usize).unwrap(), bytes);
    }
}

#[test]
fn sparse_zero_suffix_and_executable_alias_keep_physical_authority() {
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(16);
    let frames = m.new_load_run(20, true);
    let base = 0x100000;
    m.register_load_tail(base >> 12, &frames, READ | WRITE, base, base + 20 * PAGE);
    m.address_range(base, 20 * PAGE);
    let src = base + 18 * PAGE;
    let dst = base + 2 * PAGE;
    m.write(dst, 8, 0xfedcba98, &mut ix).unwrap();
    assert_eq!(m.copy_words(src, dst, 32, &mut ix), Some((32, 0)));
    assert_eq!(m.read(dst, 8), Ok(0));
    m.write(src, 8, 0xabcdef0123456789, &mut ix).unwrap();
    m.map(0x1000, frames[2], READ | EXECUTE, &mut ix).unwrap();
    let (_, byte) = m.fetch(0x1000).unwrap();
    let live = ix.insert(0x1000, 42, &[byte]).unwrap();
    assert_eq!(m.copy_words(src, dst, 32, &mut ix), None);
    assert_eq!(ix.get(live), Some(42));
    let mut cpu = Cpu::default();
    let mut run = at(&mut cpu, src, dst, 32, 192);
    run.run(&mut m, &mut ix).unwrap();
    assert_eq!(run.left, 190);
    assert_eq!((run.last,run.cpu.pc), (ENTRY + 3,ENTRY + 6));
    assert_eq!(run.cpu.registers[6], src);
    assert_eq!(run.cpu.registers[7], dst);
    assert_eq!(ix.get(live), None);
    assert_eq!(m.read(0x1000, 8), Ok(0xabcdef0123456789));

    // An earlier source advance changes the store's ordinal and fault PC.
    let (_, byte) = m.fetch(0x1000).unwrap();
    let live = ix.insert(0x1000, 43, &[byte]).unwrap();
    let mut run = at(&mut cpu, src, dst, 32, 192);
    run.shape = advance_before_store(true);
    run.run(&mut m, &mut ix).unwrap();
    assert_eq!(run.left, 189);
    assert_eq!((run.last, run.cpu.pc), (ENTRY + 7, ENTRY + 10));
    assert_eq!(run.cpu.registers[6], src + 8);
    assert_eq!(run.cpu.registers[7], dst);
    assert_eq!(ix.get(live), None);
}

#[test]
fn a_split_store_fault_keeps_the_load_and_leaves_both_pages_untouched() {
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(16);
    let source = m.new_frame(&[0x19; 32]);
    let dst = m.new_frame(&[0xf1; 4096]);
    let ro = m.new_frame(&[0x88; 8]);
    m.map(0x1000, source, READ, &mut ix).unwrap();
    m.map(0x2000, dst, READ | WRITE, &mut ix).unwrap();
    m.map(0x3000, ro, READ, &mut ix).unwrap();
    m.address_range(0x1000, 32);
    m.address_range(0x2000, PAGE);
    let mut cpu = Cpu::default();
    let mut run = at(&mut cpu, 0x1000, 0x2fec, 4, 24);
    assert_eq!(run.run(&mut m, &mut ix), Err(Fault { address: 0x3000, access: WRITE, present: true }));
    assert_eq!(run.left, 11);
    assert_eq!((run.last,run.cpu.pc), (ENTRY, ENTRY + 3));
    assert_eq!(run.cpu.registers[0], 0x1919191919191919);
    assert_eq!(run.cpu.registers[1], 2);
    assert_eq!(run.cpu.registers[6], 0x1010);
    assert_eq!(run.cpu.registers[7], 0x2ffc);
    assert_eq!(m.read(0x2ff4, 8), Ok(0x1919191919191919));
    assert_eq!(m.read(0x2ffc, 8), Ok(0x88888888f1f1f1f1));

    for writes_flags in [false, true] {
        cpu.flags |= CF;
        let mut run = at(&mut cpu, 0x1000, 0x2fec, 4, 24);
        run.shape = advance_before_store(writes_flags);
        assert_eq!(run.run(&mut m, &mut ix), Err(Fault { address: 0x3000, access: WRITE, present: true }));
        assert_eq!(run.left, 10);
        assert_eq!((run.last, run.cpu.pc), (ENTRY + 3, ENTRY + 7));
        assert_eq!(run.cpu.registers[0], 0x1919191919191919);
        assert_eq!(run.cpu.registers[1], 2);
        assert_eq!(run.cpu.registers[6], 0x1018);
        assert_eq!(run.cpu.registers[7], 0x2ffc);
        assert_eq!(run.cpu.flags & CF != 0, !writes_flags);
        assert_eq!(m.read(0x2ffc, 8), Ok(0x88888888f1f1f1f1));
    }
}

#[test]
fn denied_second_page_preserves_the_first_page_watch_at_every_store_cut() {
    for grant in 0..=4u32 {
        let mut m = Memory::default();
        let mut ix = SpanIndex::new(16);
        let source = m.new_frame(&[0x19; 8]);
        let writable = m.new_frame(&[0xf1; PAGE as usize]);
        let denied = m.new_frame(&[0x88; 8]);
        m.map(0x1000, source, READ, &mut ix).unwrap();
        m.map(0x2000, writable, READ | WRITE, &mut ix).unwrap();
        m.map(0x3000, denied, READ, &mut ix).unwrap();
        m.map(0x5000, writable, READ | EXECUTE, &mut ix).unwrap();
        let (_, byte) = m.fetch(0x5ffc).unwrap();
        let watch = ix.insert(0x5ffc, 42, &[byte]).unwrap();
        let invalidated = ix.work().invalidated;

        let mut cpu = Cpu::default();
        cpu.flags |= CF;
        let flags = cpu.flags;
        let mut run = at(&mut cpu, 0x1000, 0x2ffc, 1, grant);
        let fault = Fault { address: 0x3000, access: WRITE, present: true };
        let load = grant.min(1);
        let first = run.run(&mut m, &mut ix);
        assert_eq!(first, if grant > 1 { Err(fault) } else { Ok(()) });
        assert_eq!(run.left, grant - load);
        assert_eq!(run.phase, load as usize);
        assert_eq!(run.cpu.pc, run.pc(load as usize));
        assert_eq!(m.read(0x2ffc, 8), Ok(0x88888888f1f1f1f1));
        assert_eq!(ix.get(watch), Some(42));

        if first.is_ok() {
            run.left = 2;
            run.last = 0;
            assert_eq!(run.run(&mut m, &mut ix), Err(fault));
            assert_eq!(run.left, 1 + load);
        }
        assert_eq!((run.phase, run.cpu.pc), (1, ENTRY + 3));
        assert_eq!(run.cpu.registers[0], 0x1919191919191919);
        assert_eq!((run.cpu.registers[6], run.cpu.registers[7]), (0x1000, 0x2ffc));
        assert_eq!(run.cpu.flags, flags);
        assert_eq!(m.read(0x2ffc, 8), Ok(0x88888888f1f1f1f1));
        assert_eq!(ix.get(watch), Some(42));
        assert_eq!(ix.work().invalidated, invalidated);
    }
}

#[test]
fn only_a_revoked_dependency_returns_early_at_the_committed_store_successor() {
    for revoked in [false, true] {
        for first_grant in 0..=7u32 {
            let mut m = Memory::default();
            let mut ix = SpanIndex::new(16);
            let source = m.new_frame(&[0x19; 8]);
            let writable = m.new_frame(&[0xf1; 16]);
            m.map(0x1000, source, READ, &mut ix).unwrap();
            m.map(0x2000, writable, READ | WRITE, &mut ix).unwrap();
            m.map(0x5000, writable, READ | EXECUTE, &mut ix).unwrap();
            let watched_pc = if revoked { 0x5000 } else { 0x5008 };
            let (_, byte) = m.fetch(watched_pc).unwrap();
            let watch = ix.insert(watched_pc, 42, &[byte]).unwrap();

            let mut cpu = Cpu::default();
            let mut run = at(&mut cpu, 0x1000, 0x2000, 1, 0);
            for grant in [first_grant, 8, 8] {
                let limit = if revoked && run.phase < 2 { 2 } else { 6 };
                let spent = (grant as usize).min(limit - run.phase);
                let next = run.phase + spent;
                run.left = grant;
                run.last = 0;
                assert_eq!(run.run(&mut m, &mut ix), Ok(()));
                assert_eq!(run.left, grant - spent as u32);
                assert_eq!((run.phase, run.cpu.pc), (next, run.pc(next)));
                assert_eq!(run.last, if spent == 0 { 0 } else { run.pc(next - 1) });
                let stored = next >= 2;
                let expected = if stored { 0x1919191919191919 } else { 0xf1f1f1f1f1f1f1f1 };
                assert_eq!(m.read(0x2000, 8), Ok(expected));
                assert_eq!(ix.get(watch), if revoked && stored { None } else { Some(42) });
                if next == 6 {
                    break;
                }
            }
            assert_eq!((run.phase, run.cpu.pc), (6, ENTRY + 18));
            assert_eq!((run.cpu.registers[1], run.cpu.registers[6], run.cpu.registers[7]), (0, 0x1008, 0x2008));
            assert_eq!(run.cpu.flags & (CF | ZF), ZF);
        }
    }
}

#[test]
fn width_wrap_and_carry_belong_to_the_last_dec_and_second_add() {
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(16);
    let f = m.new_frame(&[0x67; 48]);
    m.map(0x1000, f, READ | WRITE, &mut ix).unwrap();
    m.address_range(0x1000, PAGE);
    for w in [Width::Dword, Width::Qword] {
        let mut cpu = Cpu::default();
        let count = if w == Width::Dword { 0xdead_beef_0000_0000 } else { 0 };
        let mut run = at(&mut cpu, 0x1000, 0x1100, count, 18);
        run.shape.width = w;
        assert_eq!(run.full_laps(&mut m, &mut ix), Ok(true));
        assert_eq!(run.cpu.registers[1], w.mask() - 2);
        assert_eq!(run.cpu.pc, ENTRY);
        for reverse in [false, true] {
            // Simulate a resumed cut after a store. No invalid guest
            // address is dereferenced to test pointer carry.
            let mut run = at(&mut cpu, 7, u64::MAX - 7, 1, 4);
            run.shape.width = w;
            run.phase = 2;
            run.cpu.pc = ENTRY + 6;
            if reverse {
                run.shape.steps[1..].reverse();
            }
            run.run(&mut m, &mut ix).unwrap();
            assert_eq!(run.cpu.flags & CF != 0, !reverse);
            assert_ne!(run.cpu.flags & ZF, 0);
            assert_eq!((run.cpu.registers[7],run.cpu.pc), (0,ENTRY + 18));
        }
    }
}
