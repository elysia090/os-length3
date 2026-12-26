use sods::{
    mem::index::{ByteSource, RelImage, SpanIndex},
    exec::profile::HotLoops,
    mem::{EXECUTE, Memory, READ, WRITE},
    exec::rules::{DecodeError, RuleStore, Work},
    exec::{Engine, Io, Stop},
};
fn page(
    m: &mut Memory,
    index: &mut SpanIndex,
    address: u64,
    data: &[u8],
) -> sods::mem::FrameHandle {
    let f = m.new_frame(data);
    m.map(address, f, READ | WRITE | EXECUTE, index).unwrap();
    f
}
#[test]
fn page_end_nop_never_observes_next_page() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(8);
    let mut bytes = [0; 4096];
    bytes[4095] = 0x90;
    page(&mut m, &mut index, 0, &bytes);
    let mut store = RuleStore::default();
    let mut w = Work::default();
    assert_eq!(store.resolve(&m, 4095, &mut w).unwrap().length, 1);
    assert_eq!(w.fetched, 1);
    assert_eq!(store.resolve(&m, 4095, &mut w).unwrap().length, 1);
    assert_eq!(w.fetched, 2);
    assert_eq!(w.decoded, 1);
    assert_eq!(w.rule_hits, 1);
}
#[test]
fn split_immediate_checks_second_page() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(8);
    let mut bytes = [0; 4096];
    bytes[4095] = 0xb8;
    page(&mut m, &mut index, 0, &bytes);
    let mut store = RuleStore::default();
    let mut w = Work::default();
    let Err(DecodeError::Fault(f)) = store.resolve(&m, 4095, &mut w) else {
        panic!()
    };
    assert_eq!(f.address, 4096);
    assert_eq!(w.fetched, 1);
    page(&mut m, &mut index, 4096, &[37, 0, 0, 0]);
    assert_eq!(store.resolve(&m, 4095, &mut w).unwrap().length, 5);
    assert_eq!(w.fetched, 6);
}
#[test]
fn trie_reuse_reads_exact_length_at_new_location() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(8);
    page(&mut m, &mut index, 0, &[0xb8, 37, 0, 0, 0]);
    page(&mut m, &mut index, 4096, &[0xb8, 37, 0, 0, 0, 0xff]);
    let mut store = RuleStore::default();
    let mut w = Work::default();
    let a = store.resolve(&m, 0, &mut w).unwrap();
    let b = store.resolve(&m, 4096, &mut w).unwrap();
    assert_eq!(a.id, b.id);
    assert_eq!((w.fetched, w.decoded, w.rule_hits), (10, 1, 1));
}
#[test]
fn physical_invalidation_unsubscribes_mapping_and_deduplicates() {
    let mut s = SpanIndex::new(4);
    let h = s
        .insert(
            0,
            7,
            &[
                ByteSource {
                    frame: 0,
                    offset: 0,
                    mapping: 0,
                },
                ByteSource {
                    frame: 0,
                    offset: 1,
                    mapping: 0,
                },
            ],
        )
        .unwrap();
    assert_eq!(s.subscriptions(), 3);
    s.write(0, 0, 2);
    assert_eq!(s.get(h), None);
    assert_eq!(s.work().invalidated, 1);
    assert_eq!(s.subscriptions(), 0);
    s.remap(0);
    assert_eq!(s.work().invalidated, 1);
}
#[test]
fn remapping_unsubscribes_physical_and_unrelated_writes_do_nothing() {
    let mut s = SpanIndex::new(4);
    let h = s
        .insert(
            0,
            7,
            &[ByteSource {
                frame: 0,
                offset: 0,
                mapping: 0,
            }],
        )
        .unwrap();
    s.write(0, 1, 1);
    assert_eq!(s.get(h), Some(7));
    s.remap(0);
    assert_eq!(s.subscriptions(), 0);
    s.write(0, 0, 1);
    assert_eq!(s.work().invalidated, 1);
}
#[test]
fn eviction_and_reused_slot_never_revive_handle() {
    let mut s = SpanIndex::new(1);
    let b = ByteSource {
        frame: 0,
        offset: 0,
        mapping: 0,
    };
    let old = s.insert(0, 1, &[b]).unwrap();
    let new = s.insert(0, 2, &[b]).unwrap();
    assert_ne!(old, new);
    assert_eq!(s.get(old), None);
    assert_eq!(s.get(new), Some(2));
    assert_eq!(s.work().evictions, 1);
    assert_eq!(s.work().invalidated, 0);
    assert_eq!(s.subscriptions(), 2);
}
#[test]
fn page_array_is_sparse_and_byte_exact() {
    let mut r = RelImage::new(100_000);
    assert_eq!(r.allocated_pages(), 0);
    assert!(r.set(4095, 7));
    assert!(r.set(4096, 9));
    assert_eq!(r.get(4094), None);
    assert_eq!(r.get(4095), Some(7));
    assert_eq!(r.get(4096), Some(9));
    assert_eq!(r.get(100000), None);
    assert_eq!(r.allocated_pages(), 2);
}
#[test]
fn repeated_short_invocations_never_promote() {
    let mut h = HotLoops::new(0, 4096);
    let mut retired = 0;
    for _ in 0..10000 {
        for _ in 0..2 {
            retired += 3;
            assert!(!h.branch(20, 10, true, retired));
        }
        retired += 3;
        assert!(!h.branch(20, 10, false, retired));
    }
    let mut did = false;
    for _ in 0..2000 {
        retired += 3;
        did |= h.branch(20, 10, true, retired);
    }
    assert!(did);
}
struct Output;
impl Io for Output {
    fn write(&mut self, _: u32, b: &[u8]) -> i64 {
        b.len() as i64
    }
}
#[test]
fn actual_resident_execution_reuses_placement_with_zero_reads() {
    let mut e = Engine::new(0, 4096);
    engine_page(&mut e, 0, &[0x90, 0xeb, 0xfd]);
    let mut io = Output;
    assert_eq!(e.run(2, &mut io), Stop::Budget);
    let before = e.work;
    assert_eq!(e.run(100, &mut io), Stop::Budget);
    assert_eq!(e.work.fetched, before.fetched);
    assert_eq!(e.work.decoded, before.decoded);
    assert_eq!(e.work.placement_hits, 100);
    assert_eq!(e.cpu.pc, 0);
}
#[test]
fn stop_and_read_fault_observe_precise_flags_and_registers() {
    let mut e = Engine::new(0, 4096);
    engine_page(&mut e, 0, &[0xf9, 0xff, 0xc0, 0xff, 0xc8, 0x48, 0x8b, 0x08]);
    let mut io = Output;
    assert_eq!(e.run(3, &mut io), Stop::Budget);
    assert_eq!(e.cpu.flags & 1, 1);
    e.cpu.registers[0] = 4096;
    let before = e.cpu.clone();
    let Stop::Fault(f) = e.run(1, &mut io) else {
        panic!()
    };
    assert_eq!(f.address, 4096);
    assert_eq!(e.cpu, before);
    assert_eq!(e.work.retired, 3);
}
#[test]
fn self_modification_invalidates_before_next_run() {
    let mut e = Engine::new(0, 4096);
    engine_page(&mut e, 0, &[0xb8, 37, 0, 0, 0]);
    let mut io = Output;
    assert_eq!(e.run(1, &mut io), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 37);
    e.write_memory(1, 1, 73).unwrap();
    e.cpu.pc = 0;
    assert_eq!(e.run(1, &mut io), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 73);
    assert_eq!(e.invalidation_work().invalidated, 1);
}

fn engine_page(e: &mut Engine, address: u64, data: &[u8]) -> sods::mem::FrameHandle {
    let frame = e.new_frame(data);
    e.map(address, frame, READ | WRITE | EXECUTE).unwrap();
    frame
}
#[test]
fn forward_breaks_reset_short_invocations() {
    let mut h = HotLoops::new(0, 4096);
    let mut retired = 0;
    for _ in 0..10000 {
        for _ in 0..2 {
            retired += 3;
            assert!(!h.branch(20, 10, true, retired));
        }
        retired += 2;
        assert!(!h.branch(15, 30, true, retired));
    }
}

#[test]
fn rep_stop_counts_completed_instructions_not_partial_iterations() {
    let mut e = Engine::new(0, 4096);
    engine_page(&mut e, 0, &[0xf3, 0x48, 0xab, 0x90]);
    engine_page(&mut e, 4096, &[]);
    e.cpu.registers[0] = 0x1122334455667788;
    e.cpu.registers[1] = 3;
    e.cpu.registers[7] = 4096;
    for i in 1..=3 {
        assert_eq!(e.run(1, &mut Output), Stop::Budget);
        assert_eq!(e.cpu.registers[1], 3 - i);
        assert_eq!(e.cpu.registers[7], 4096 + 8 * i);
        assert_eq!(
            e.read_memory(4096 + 8 * (i - 1), 8).unwrap(),
            0x1122334455667788
        );
        assert_eq!(e.work.retired, u64::from(i == 3));
        assert_eq!(e.cpu.pc, if i == 3 { 3 } else { 0 });
    }
}
#[test]
fn zero_repeat_count_does_not_observe_a_data_address() {
    let mut e = Engine::new(0, 4096);
    engine_page(&mut e, 0, &[0xf3, 0x48, 0xab]);
    e.cpu.registers[1] = 0;
    e.cpu.registers[7] = 0x100000;
    assert_eq!(e.run(1, &mut Output), Stop::Budget);
    assert_eq!(e.cpu.pc, 3);
    assert_eq!(e.cpu.registers[7], 0x100000);
    assert_eq!(e.work.retired, 1);
}

#[test]
fn last_alias_releases_and_reuses_physical_storage() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let first = memory.new_frame(&[37]);
    memory.map(0, first, READ | WRITE, &mut index).unwrap();
    memory.map(4096, first, READ, &mut index).unwrap();
    memory.unmap(0, &mut index);
    assert_eq!(memory.read(4096, 1).unwrap(), 37);
    memory.unmap(4096, &mut index);
    assert!(memory.map(0, first, READ, &mut index).is_err());
    for _ in 0..10000 {
        let f = memory.new_frame(&[73]);
        memory.map(0, f, READ, &mut index).unwrap();
        assert_eq!(memory.read(0, 1).unwrap(), 73);
        memory.unmap(0, &mut index);
    }
    assert_eq!(memory.resident_frames(), 1);
}

#[test]
fn external_syscall_retires_once_and_resume_consumes_its_owner() {
    let mut engine = Engine::new(0, 4096);
    // mov eax,39; syscall; add eax,2; syscall.
    engine_page(
        &mut engine,
        0,
        &[0xb8, 39, 0, 0, 0, 0x0f, 0x05, 0x83, 0xc0, 2, 0x0f, 0x05],
    );
    assert!(engine.external_calls());
    assert_eq!(engine.run(20, &mut Output), Stop::Syscall);
    let first = engine.call_ticket().unwrap();
    assert_eq!(
        (engine.work.retired, engine.work.units, engine.cpu.pc),
        (2, 2, 7)
    );
    assert_eq!(engine.cpu.registers[1], 7);
    assert_eq!(engine.run(20, &mut Output), Stop::Syscall);
    assert_eq!((engine.work.retired, engine.work.units), (2, 2));
    assert!(engine.resume_call(first, 35, Some(0x1234000)));
    assert_eq!(engine.run(1, &mut Output), Stop::Budget);
    assert_eq!(engine.cpu.registers[0], 37);
    assert_eq!(engine.cpu.fs_base, 0x1234000);
    assert_eq!(engine.run(1, &mut Output), Stop::Syscall);
    let second = engine.call_ticket().unwrap();
    assert_ne!(first, second);
    assert!(!engine.resume_call(first, 0, None));
    assert!(engine.exit_call(second, 37));
    assert_eq!(engine.run(20, &mut Output), Stop::Exit(37));
    assert_eq!(engine.work.retired, 4);
}

#[test]
fn cold_jump_executes_the_last_byte_before_faulting_on_the_next_page() {
    let mut engine = Engine::new(0, 8192);
    let mut bytes = [0u8; 4096];
    bytes[..12].copy_from_slice(&[0x48, 0xb8, 0xff, 0x0f, 0, 0, 0, 0, 0, 0, 0xff, 0xe0]);
    bytes[4095] = 0x90;
    let frame = engine.new_frame(&bytes);
    engine.map(0, frame, READ | EXECUTE).unwrap();
    assert!(engine.compile_entries());
    struct NoIo;
    impl Io for NoIo {
        fn write(&mut self, _: u32, _: &[u8]) -> i64 {
            panic!("unexpected output")
        }
    }
    assert_eq!(engine.run(2, &mut NoIo), Stop::Budget);
    assert_eq!((engine.cpu.pc, engine.work.retired), (4095, 2));
    // First arrival executes the NOP without requesting a translation or
    // fetching the byte beyond this grant.
    assert_eq!(engine.run(1, &mut NoIo), Stop::Budget);
    assert_eq!(
        (engine.cpu.pc, engine.work.retired, engine.work.fetched),
        (4096, 3, 13)
    );
    assert_eq!(engine.code_work().emitted, 0);
    assert!(engine.pending_bytes().is_empty());

    let Stop::Fault(f) = engine.run(1, &mut NoIo) else {
        panic!("expected a fetch fault")
    };
    assert_eq!((f.address, f.access, f.present), (4096, EXECUTE, false));
    assert_eq!(
        (engine.cpu.pc, engine.work.retired, engine.work.fetched),
        (4096, 3, 13)
    );
}

#[test]
fn a_store_revokes_a_later_instruction_even_across_a_register_step() {
    // mov [rdi], al / nop / mov bl, 1 / jmp start
    for grant in 1..=4 {
        let mut e = Engine::new(0, 8192);
        let f = engine_page(&mut e, 0, &[0x88, 7, 0x90, 0xb3, 1, 0xeb, 0xf9]);
        e.map(4096, f, READ | WRITE).unwrap();
        e.cpu.registers[0] = 37;
        e.cpu.registers[7] = 128;
        assert_eq!(e.run(16, &mut Output), Stop::Budget);
        assert_eq!((e.cpu.pc, e.cpu.registers[3]), (0, 1));
        e.cpu.registers[7] = 4096 + 4;
        assert_eq!(e.run(grant, &mut Output), Stop::Budget);
        assert_eq!(e.read_memory(4, 1), Ok(37));
        assert_eq!(e.cpu.registers[3], if grant < 3 { 1 } else { 37 });
        assert_eq!(e.cpu.pc, [0, 2, 3, 5, 0][grant as usize]);
        assert_eq!(e.work.retired, 16 + u64::from(grant));
    }
}
