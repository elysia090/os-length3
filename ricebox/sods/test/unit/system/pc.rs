use super::*;
use crate::{
    arch::x86::decode::Width,
    mem::{EXECUTE, ExternalMemory, PAGE, WRITE},
    exec::{Io, Stop},
};

struct NoProcessIo;
impl Io for NoProcessIo {
    fn write(&mut self, _: u32, _: &[u8]) -> i64 {
        panic!("guest CPU cannot use process I/O")
    }
}

const START: usize = 0x10000;
const STACK: u64 = 0x40000;

fn protected(code: &[u8]) -> (Engine, Ram) {
    let ram = Ram::new(4 * MIB);
    ram.0.borrow_mut().put(START, code);
    (Engine::boot_entry(ram.clone(), START as u64, false), ram)
}

fn paged(code: &[u8]) -> (Engine, Ram) {
    let (mut cpu, ram) = protected(code);
    {
        let mut s = ram.0.borrow_mut();
        s.cr[0] = 0x80010011;
        s.cr[3] = 0x1000;
        s.cr[4] = 0x20;
        s.efer = 0xd01;
        for (a, v) in [
            (0x1000, 0x2003u64),
            (0x2000, 0x3003),
            (0x3000, 0x83),
            (GDT + 16, 0x00af9b000000ffff),
            (GDT + 24, 0x00cf93000000ffff),
        ] {
            s.put(a, &v.to_le_bytes());
        }
    }
    cpu.board_mut().unwrap().long = true;
    (cpu, ram)
}

fn install_gate(cpu: &mut Engine, ram: &Ram, vector: usize) -> u64 {
    let handler = 0x12000u64;
    cpu.board_mut().unwrap().idtr = (0x5000, 4095);
    let gate = (handler & 65535) | 16 << 16 | 0x8e << 40 | (handler & 0xffff0000) << 32;
    ram.0.borrow_mut().put(0x5000 + vector * 16, &gate.to_le_bytes());
    handler
}

#[test]
fn ud2_vectors_to_the_guest_without_retiring_or_skipping_the_fault() {
    let (mut cpu, ram) = paged(&[0x0f, 0x0b]);
    let handler = install_gate(&mut cpu, &ram, 6);
    assert_eq!(cpu.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(cpu.cpu.pc, handler);
    assert_eq!(cpu.read_memory(cpu.cpu.registers[4], 8), Ok(START as u64));
    assert_eq!((cpu.work.units, cpu.work.retired), (1, 0));
}

#[test]
fn protected_stack_budget_halt_and_syscall_ownership() {
    // INC EAX, PUSH EAX, POP EBX, HLT, INC EAX.
    let (mut e, _) = protected(&[0x40, 0x50, 0x5b, 0xf4, 0x40]);
    assert!(!e.external_calls());
    assert!(!e.enter(Cpu::default()));
    assert_eq!(e.start(&[b"test".to_vec()], &[], [0; 16]), Err(Stop::Unsupported));
    assert_eq!(e.run(0, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.work.units, 0);
    assert_eq!(e.run(2, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[4], STACK - 4);
    assert_eq!(e.read_memory(STACK - 4, 4), Ok(1));
    assert_eq!(e.run(3, &mut NoProcessIo), Stop::Halt);
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Halt);
    assert_eq!((e.cpu.registers[3], e.cpu.registers[4], e.work.units, e.work.retired), (1, STACK, 4, 4));
    let (mut e, _) = protected(&[0x0f, 5]);
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Unsupported);
    assert_eq!(e.call_ticket(), None);
    assert_eq!((e.cpu.pc, e.work.units, e.work.retired), (START as u64, 1, 0));
}

#[test]
fn one_opcode_has_one_meaning_for_the_current_mode() {
    let (mut e, _) = protected(&[0x40, 0x90]);
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 1);
    e.cpu.pc = START as u64;
    e.board_mut().unwrap().long = true;
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.registers[0], e.cpu.pc), (1, START as u64 + 2));
}

#[test]
fn same_physical_frame_tracks_aliases_permissions_and_mapping_changes() {
    let (_, ram) = paged(&[0x90]);
    let pc = START as u64;
    let (_, first) = ram.fetch(pc).unwrap();
    assert!(ram.authorized(pc, first));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0xa3));
    ram.write(0x3008, &0x83u64.to_le_bytes()).unwrap();
    ram.write(0x200000 + pc, &[0xfc]).unwrap();
    assert_eq!(ram.0.borrow().byte(0x3008), Some(0xe3));
    assert!(!ram.authorized(pc, first));
    let (byte, second) = ram.fetch(pc).unwrap();
    assert_eq!(byte, 0xfc);
    ram.write(0x3000, &0x8000000000000081u64.to_le_bytes()).unwrap();
    assert!(!ram.authorized(pc, second));
    assert!(ram.check(pc, 1, WRITE).unwrap_err().present);
    assert!(ram.check(pc, 1, EXECUTE).unwrap_err().present);
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x81));
}

#[test]
fn four_k_pages_and_cross_page_store_are_precise() {
    let (_, ram) = paged(&[]);
    {
        let mut s = ram.0.borrow_mut();
        s.put(0x3000, &0x4003u64.to_le_bytes());
        s.put(0x4000, &0x5003u64.to_le_bytes());
    }
    let f = ram.write(0xfff, &[1, 2]).unwrap_err();
    assert_eq!((f.address, f.access, f.present), (0x1000, WRITE, false));
    assert_eq!(ram.0.borrow().byte(0x5fff), Some(0));
    ram.0.borrow_mut().put(0x4008, &0x6003u64.to_le_bytes());
    ram.write(0xfff, &[1, 2]).unwrap();
    assert_eq!(ram.0.borrow().byte(0x5fff), Some(1));
    assert_eq!(ram.0.borrow().byte(0x6000), Some(2));
}

#[test]
fn guest_syscall_enters_the_msr_target_without_a_ticket() {
    let (mut e, _) = paged(&[0x0f, 0x05]);
    let b = e.board_mut().unwrap();
    b.star = 16 << 32;
    b.lstar = 0x12000;
    b.mask = 512;
    e.cpu.flags = 514;
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(
        (e.cpu.pc, e.cpu.flags, e.cpu.registers[1], e.cpu.registers[11]),
        (0x12000, 2, START as u64 + 2, 514)
    );
    assert_eq!(e.call_ticket(), None);
}

#[test]
fn page_fault_runs_guest_handler_and_retries_the_same_instruction() {
    let (mut e, ram) = paged(&[0x8b, 3]); // MOV EAX,[RBX]
    let handler = install_gate(&mut e, &ram, 14);
    let fault = 0x200040;
    e.cpu.registers[3] = fault;
    {
        let mut s = ram.0.borrow_mut();
        // MOV RAX,CR2, MOV dword [0x3008],0x200083, ADD RSP,8, IRETQ.
        s.put(
            handler as usize,
            &[0x0f, 0x20, 0xd0, 0xc7, 4, 0x25, 8, 0x30, 0, 0, 0x83, 0, 0x20, 0, 0x48, 0x83, 0xc4, 8, 0x48, 0xcf],
        );
        s.put(fault as usize, &77u32.to_le_bytes());
    }
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.pc, e.cpu.registers[4], e.work.retired), (handler, STACK - 48, 0));
    assert_eq!(e.read_memory(STACK - 48, 8), Ok(0));
    assert_eq!(e.read_memory(STACK - 40, 8), Ok(START as u64));
    assert_eq!(e.run(4, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.pc, e.cpu.registers[0], e.cpu.registers[4]), (START as u64, fault, STACK));
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.work.units, e.work.retired, e.cpu.registers[0]), (6, 5, 77));
    assert_eq!(e.cpu.flags & (1 << 16), 0);
}

#[test]
fn timer_deadline_bounds_compiled_work_and_wakes_halt_once() {
    use crate::arch::x86::decode::Width::Byte;
    let (mut e, ram) = paged(&[0xfb, 0xf4, 0x90]); // STI, HLT, NOP
    let handler = install_gate(&mut e, &ram, 32);
    let b = e.board_mut().unwrap();
    ram.0.borrow_mut().put(handler as usize, &[0xb0, 0x20, 0xe6, 0x20, 0x48, 0xcf]);
    for (port, value) in
        [(0x20, 0x11), (0x21, 32), (0x21, 4), (0x21, 1), (0x21, 254), (0x43, 0x30), (0x40, 2), (0x40, 0)]
    {
        b.ports.access(port, Byte, Some(value), 0).unwrap();
    }
    assert_eq!(b.grant(514, 2, 1024), 510);
    assert_eq!(e.run(512, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.work.units, e.work.retired, e.cpu.pc), (512, 2, START as u64 + 2));
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.work.units, e.work.retired, e.cpu.pc), (513, 2, handler));
    assert_eq!(e.run(4, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.work.units, e.work.retired, e.cpu.pc), (517, 6, START as u64 + 3));
    assert_eq!(e.cpu.flags, 514);
}

#[test]
fn fx_state_round_trip_rejects_invalid_mxcsr_before_commit() {
    let (mut e, _) = paged(&[0x0f, 0xae, 0x07, 0x0f, 0xae, 0x0f]);
    let addr = 0x12000;
    e.cpu.registers[7] = addr;
    e.cpu.vectors[15] = [0x6b; 16];
    e.write_memory(addr + 464, 8, 17).unwrap();
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.read_memory(addr + 464, 8), Ok(17));
    assert_eq!(e.read_memory(addr + 24, 4), Ok(0x1f80));
    e.cpu.vectors[15] = [0; 16];
    e.write_memory(addr + 24, 4, 65536).unwrap();
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::GeneralProtection);
    assert_eq!(e.cpu.vectors[15], [0; 16]);
    e.write_memory(addr + 24, 4, 0x3f80).unwrap();
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.vectors[15], [0x6b; 16]);
    assert_eq!(e.cpu.mxcsr, 0x3f80);
}

#[test]
fn segment_override_is_shared_with_string_reads_and_ignored_by_lea() {
    // MOV EAX,GS:[RBX], BSWAP EAX, MOV GS:[RSI] to [RDI], LEA RCX,GS:[RBX].
    let (mut e, _) = paged(&[0x65, 0x8b, 3, 0x0f, 0xc8, 0x65, 0xa5, 0x65, 0x48, 0x8d, 0x0b]);
    e.cpu.gs_base = 0x12000;
    e.cpu.registers[3] = 4;
    e.cpu.registers[6] = 4;
    e.cpu.registers[7] = 0x13000;
    e.write_memory(0x12004, 4, 0x11223344).unwrap();
    assert_eq!(e.run(4, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 0x44332211);
    assert_eq!(e.cpu.registers[1], 4);
    assert_eq!(e.read_memory(0x13000, 4), Ok(0x11223344));
}

#[test]
fn graph_capacity_is_not_an_execution_limit() {
    let (mut e, _) = protected(&vec![0x90; 65537]);
    assert_eq!(e.run(65537, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.pc, START as u64 + 65537);
    assert_eq!((e.work.units, e.work.retired, e.region_work().admitted), (65537, 65537, 65537));
}

#[test]
fn execution_revalidates_the_original_mapping_after_an_alias_write() {
    let (mut e, ram) = paged(&[0xb8, 41, 0, 0, 0]);
    e.write_memory(0x3008, 8, 0x83).unwrap();
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 41);
    e.cpu.pc = START as u64;
    ram.write(0x200001 + START as u64, &[42]).unwrap();
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 42);
    let hits = e.work.placement_hits;
    e.cpu.pc = START as u64;
    e.write_memory(0x3008, 8, 0).unwrap();
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.work.placement_hits, hits + 1);
}

#[test]
fn ring_three_syscall_returns_and_a_user_fault_uses_rsp0() {
    let (mut e, ram) = paged(&[0x48, 0xcf]); // IRETQ
    let user_pc = 0x200000u64;
    let user_sp = 0x207000u64;
    let handler = install_gate(&mut e, &ram, 14);
    let task = 0xb000u64;
    {
        let b = e.board_mut().unwrap();
        b.star = (0x23 << 48) | (16 << 32);
        b.lstar = 0x13000;
        b.mask = 512;
        b.gdtr.1 = 0x37;
        b.task = Some((0x38, task, 0x67));
        let mut s = ram.0.borrow_mut();
        for (addr, word) in [
            (0x1000, 0x2007u64),
            (0x2000, 0x3007),
            (0x3008, 0x200087),
            (GDT + 0x30, 0x00affb000000ffff),
            (GDT + 0x28, 0x00cff3000000ffff),
            (task as usize + 4, 0x60000),
        ] {
            s.put(addr, &word.to_le_bytes());
        }
        s.put(0x13000, &[0x48, 0x0f, 0x07]); // SYSRETQ
        s.put(user_pc as usize, &[0x0f, 0x05, 0x8b, 0x03]); // SYSCALL, MOV EAX,[RBX]
        for (i, word) in [user_pc, 0x33, 514, user_sp, 0x2b].iter().enumerate() {
            s.put(STACK as usize + i * 8, &word.to_le_bytes());
        }
    }
    e.cpu.registers[3] = START as u64;
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.pc, user_pc);
    assert!(ram.0.borrow().user);
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.pc, 0x13000);
    assert!(!ram.0.borrow().user);
    assert_eq!(e.call_ticket(), None);
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.pc, e.cpu.registers[4], e.cpu.flags), (user_pc + 2, user_sp, 514));
    assert!(ram.0.borrow().user);
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert!(!ram.0.borrow().user);
    assert_eq!((e.cpu.pc, e.cpu.registers[4], e.work.retired), (handler, 0x60000 - 48, 3));
    assert_eq!(e.read_memory(0x60000 - 48, 8), Ok(5)); // present supervisor page, user read
    assert_eq!(e.read_memory(0x60000 - 16, 8), Ok(user_sp));
}

#[test]
fn pit_strobe_latches_only_one_rising_edge_and_disarms_on_reprogramming() {
    let mut timer = timer::Timer::default();
    for (port, byte) in [(0x43, 0x38), (0x40, 2), (0x40, 0)] {
        timer.access(port, Some(byte), 0).unwrap();
    }
    assert!(!timer.edge(512));
    assert!(timer.edge(768));
    assert_eq!(timer.next, None);
    timer.access(0x43, Some(0x38), 1024).unwrap();
    assert!(!timer.edge(1024 * 1024));
}

#[test]
fn count_prefix_follows_the_declared_isa_and_is_never_guessed_for_processes() {
    // The board advertises no BMI1 or ABM. F3 BSR on 8 yields index 3.
    let (mut e, ram) = paged(&[0xf3, 0x0f, 0xbd, 0xc0]);
    e.cpu.registers[0] = 8;
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 3);
    let mut task = Engine::mapped(START as u64, STACK, Box::new(ram));
    task.cpu.registers[0] = 8;
    assert_eq!(task.run(1, &mut NoProcessIo), Stop::Unsupported);
    assert_eq!((task.cpu.registers[0], task.work.retired), (8, 0));
}

#[test]
fn serial_interrupt_resumes_halt_and_rearms_only_after_a_new_byte() {
    use crate::arch::x86::decode::Width::Byte;
    let (mut e, ram) = paged(&[0xfb, 0xf4, 0xf4, 0xf4]); // STI, HLT, HLT, HLT
    e.cpu.registers[2] = 0x3f8;
    let handler = install_gate(&mut e, &ram, 36);
    let b = e.board_mut().unwrap();
    // Echo one byte from COM1, acknowledge IRQ4, return to the next HLT.
    ram.0.borrow_mut().put(handler as usize, &[0xec, 0xee, 0xb0, 0x20, 0xe6, 0x20, 0x48, 0xcf]);
    for (port, value) in [(0x20, 0x11), (0x21, 32), (0x21, 4), (0x21, 1), (0x21, 0xef), (0x3fc, 8), (0x3f9, 1)] {
        b.ports.access(port, Byte, Some(value), 0).unwrap();
    }
    assert_eq!(e.run(3, &mut NoProcessIo), Stop::Halt);
    for byte in [0, 0xff] {
        let (units, retired) = (e.work.units, e.work.retired);
        assert!(e.receive(0, byte));
        assert!(!e.receive(0, 42));
        assert_eq!(e.run(0, &mut NoProcessIo), Stop::Budget);
        assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
        assert_eq!((e.cpu.pc, e.work.retired), (handler, retired));
        assert_eq!(e.run(8, &mut NoProcessIo), Stop::Halt);
        assert_eq!((e.work.units, e.work.retired), (units + 7, retired + 6));
        assert_eq!(e.transmit(0), Some(byte));
        assert_eq!(e.transmit(0), None);
        assert_eq!(e.call_ticket(), None);
    }
}

#[test]
fn transfers_stop_at_executable_walks_and_expire_only_touched_entries() {
    use crate::mem::Transfer;
    let (_, ram) = paged(&[0x90]);
    // The large page maps the table itself. Its adjacent entries grant
    // instruction fetch and data access through a different directory slot.
    ram.write(0x3008, &0x4003u64.to_le_bytes()).unwrap();
    ram.write(0x4018, &0x16003u64.to_le_bytes()).unwrap();
    ram.write(0x4020, &0x18003u64.to_le_bytes()).unwrap();
    let (_, code) = ram.fetch(0x203000).unwrap();
    ram.read_word(0x204000, 1).unwrap();
    let epoch = ram.epoch();
    let clear = |at, backward| ram.transfer(Transfer::new(None, Some(at), 8, backward, 8).fill(0));

    assert_eq!(clear(0x4001, false).unwrap().count, 2);
    assert_eq!(clear(0x4000, false).unwrap().count, 3);
    assert_eq!(clear(0x4018, false), None);
    // The one writable element immediately before the watch must
    // invalidate its data translation without touching the code mapping.
    let target = ram.read_word(0x4018, 8).unwrap();
    assert!(ram.read_word(0x204000, 1).is_ok());
    assert_eq!(clear(0x4020, true).unwrap().count, 1);
    assert_eq!(ram.read_word(0x4018, 8).unwrap(), target);
    assert_eq!(clear(0x4018, true), None);
    assert!(ram.read_word(0x204000, 1).is_err());
    assert!(ram.authorized(0x203000, code));
    assert_eq!(clear(0x403b, true).unwrap().count, 4);
    assert_eq!(clear(0x4038, true).unwrap().count, 4);
    assert!(ram.read_word(0x204000, 1).is_err());
    assert_eq!(ram.epoch(), epoch);
    assert!(ram.authorized(0x203000, code));

    // A single ordinary store consumes the execute watch. Nothing else
    // prevents the next transfer from using the whole former table.
    ram.write(0x4018, &[0; 8]).unwrap();
    assert_ne!(ram.epoch(), epoch);
    assert_eq!(clear(0x4000, false).unwrap().count, 8);
    assert!(ram.fetch(0x203000).is_err());
}

#[test]
fn a_cached_transfer_into_a_table_is_refused_only_on_its_own_walk() {
    use crate::mem::{Progress, Transfer};
    let (_, ram) = paged(&[0x90]);
    // A leaf table for 0x200000..0x400000, mapped as data at 0x4000 by
    // the identity large page. Entry 3 translates 0x203000.
    ram.write(0x3008, &0x4003u64.to_le_bytes()).unwrap();
    ram.write(0x4018, &0x16003u64.to_le_bytes()).unwrap();
    ram.write(0x11000, &[7; 16]).unwrap();
    ram.read_word(0x203000, 1).unwrap();
    ram.write(0x4100, &[0; 8]).unwrap();
    let epoch = ram.epoch();
    let copy = |a, b| Transfer::new(Some(a), Some(b), 1, false, 8);
    // The source is translated through entry 3 of the destination page.
    assert_eq!(ram.transfer(copy(0x203000, 0x4018)), None);
    assert_eq!(ram.read_word(0x4018, 8).unwrap() & !0x60, 0x16003);
    // The same table off both walks (the large page translates both
    // endpoints): the copy proceeds and leaves the watched entry, its
    // translation and the epoch alone.
    assert_eq!(ram.transfer(copy(0x11000, 0x4100)), Some(Progress { count: 8, last: 7, ..Progress::default() }));
    assert_eq!(ram.read_word(0x4100, 8).unwrap(), 0x0707_0707_0707_0707);
    assert_eq!(ram.epoch(), epoch);
    assert_eq!(ram.read_word(0x203000, 1).unwrap(), 0);
}

#[test]
fn ordinary_pages_grant_only_ordered_prefixes_and_never_commit_a_refusal() {
    use crate::mem::{Progress, Transfer};
    let (_, ram) = paged(&[0x90]);
    let fill = |a| Transfer::new(None, Some(a), 1, false, 32).fill(0x79);
    let copy = |a, b| Transfer::new(Some(a), Some(b), 2, false, 32);
    let entry = |addr| ram.0.borrow().byte(addr).unwrap();
    let epoch = ram.epoch();
    // Even a previously unseen leaf table is not a destination.
    assert_eq!(ram.transfer(fill(0x3000)), None);
    assert_eq!(ram.transfer(copy(0x11000, 0x200000)), None);
    assert_eq!(ram.transfer(copy(0x2000, 0x11000)), None);
    assert_eq!((entry(0x1000), entry(0x2000), entry(0x3000)), (3, 3, 0x83));
    assert_eq!(ram.epoch(), epoch);
    assert_eq!(ram.transfer(fill(0x11ffc)), Some(Progress { count: 4, last: 0x79, ..Progress::default() }));
    assert_eq!((entry(0x1000), entry(0x2000), entry(0x3000)), (0x23, 0x23, 0xe3));
    assert_eq!((entry(0x11fff), entry(0x12000)), (0x79, 0));
    let (_, source) = ram.fetch(START as u64).unwrap();
    ram.write(0x3008, &0x83u64.to_le_bytes()).unwrap();
    assert_eq!(ram.transfer(fill(0x200000 + START as u64)), None);
    assert_eq!(entry(0x3008), 0x83);
    assert!(ram.authorized(START as u64, source));
    // A different virtual page aliases the same frame, one byte ahead.
    ram.write(0x11000, &[1, 2, 3, 4]).unwrap();
    assert_eq!(ram.transfer(copy(0x11000, 0x211001)), Some(Progress { count: 32, last: 0, ..Progress::default() }));
    assert_eq!((entry(0x11001), entry(0x11002), entry(0x11003), entry(0x11040)), (1, 2, 2, 0));
}

#[test]
fn repeat_elements_stop_on_a_device_boundary_before_retiring() {
    use crate::arch::x86::decode::Width::Byte;
    let (mut e, ram) = paged(&[0xf3, 0xaa]);
    let handler = install_gate(&mut e, &ram, 32);
    let b = e.board_mut().unwrap();
    for (port, value) in
        [(0x20, 0x11), (0x21, 32), (0x21, 4), (0x21, 1), (0x21, 254), (0x43, 0x30), (0x40, 2), (0x40, 0)]
    {
        b.ports.access(port, Byte, Some(value), 0).unwrap();
    }
    e.cpu.flags = 514;
    e.cpu.registers[0] = 0xa5;
    e.cpu.registers[1] = 2000;
    e.cpu.registers[7] = 0x14000;
    assert_eq!(e.run(513, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.pc, e.work.units, e.work.retired), (handler, 513, 0));
    assert_eq!((e.cpu.registers[1], e.cpu.registers[7]), (1488, 0x14200));
    assert_eq!((e.physical(0x141ff), e.physical(0x14200)), (Some(0xa5), Some(0)));
}

#[test]
fn a_scan_restores_entry_flags_on_the_first_inaccessible_page() {
    let (mut e, ram) = paged(&[0xf2, 0xae]);
    e.cpu.registers[0] = 0x5a;
    e.cpu.registers[1] = 63;
    e.cpu.registers[7] = 0x1fffe0;
    e.cpu.flags = 0x847;
    assert_eq!(e.run(32, &mut NoProcessIo), Stop::Budget);
    assert_ne!(e.cpu.flags, 0x847);
    assert_eq!(e.cpu.registers[7], 0x200000);
    // Install the previously missing page only after the first fault.
    e.board_mut().unwrap().idtr = (0, 0);
    assert!(matches!(e.run(1, &mut NoProcessIo), Stop::Fault(_)));
    assert_eq!(e.cpu.flags, 0x847);
    assert_eq!((e.cpu.registers[1], e.work.units, e.work.retired), (31, 33, 0));
    ram.write(0x3008, &0x200083u64.to_le_bytes()).unwrap();
    ram.write(0x200003, &[0x5a]).unwrap();
    assert_eq!(e.run(4, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.registers[1], e.cpu.registers[7], e.work.retired), (27, 0x200004, 1));
    assert_ne!(e.cpu.flags & crate::arch::x86::ZF, 0);
}

// A grant of one cannot group even a pair of elements. Compare with that
// execution at every instruction and element cut, on both kinds of owner.
#[test]
fn streams_match_single_steps_at_every_split() {
    use crate::mem::READ;
    const FILL: &[u8] =
        &[0x44, 0x88, 1, 0x48, 0x83, 0xc1, 2, 0x44, 0x88, 0x41, 0xff, 0x48, 0x39, 0xf9, 0x75, 0xf0];
    const COPY: &[u8] = &[
        0x41, 0x0f, 0xb7, 0x3c, 0x4e, 0x66, 0x41, 0x89, 0x3c, 0x4b, 0x48, 0x83, 0xc1, 1, 0x4c, 0x39, 0xc1, 0x75,
        0xed,
    ];
    const FIND: &[u8] = &[0x48, 0x83, 0xc0, 1, 0x80, 0x38, 0, 0x75, 0xf7];
    const READ_WORD: &[u8] = &[0x48, 0x0f, 0xbf, 0x10, 0x48, 0x83, 0xc0, 2, 0x48, 0x39, 0xf0, 0x75, 0xf3];
    // Alternate byte reads and writes with distinct induction registers.
    const THREE: &[u8] = &[
        0x0f, 0xb6, 0x39, 0x48, 0x83, 0xc1, 0x03, 0x49, 0x83, 0xc3, 0x03, 0x83, 0xea, 0x03,
        0x41, 0x88, 0x7b, 0xfd, 0x0f, 0xb6, 0x79, 0xfe, 0x41, 0x88, 0x7b, 0xfe, 0x0f, 0xb6,
        0x79, 0xff, 0x41, 0x88, 0x7b, 0xff, 0x83, 0xfa, 0x02, 0x77, 0xd9,
    ];
    // Read four words before any of the four backward stores.
    const REVERSE: &[u8] = &[
        0x48, 0x83, 0xea, 0x20, 0x4c, 0x8b, 0x46, 0xf8, 0x4c, 0x8b, 0x4e, 0xf0, 0x4c, 0x8b,
        0x56, 0xe8, 0x4c, 0x8b, 0x5e, 0xe0, 0x48, 0x8d, 0x76, 0xe0, 0x4c, 0x89, 0x47, 0xf8,
        0x4c, 0x89, 0x4f, 0xf0, 0x4c, 0x89, 0x57, 0xe8, 0x4c, 0x89, 0x5f, 0xe0, 0x48, 0x8d,
        0x7f, 0xe0, 0x73, 0xd2,
    ];
    // DEC is the only flag producer. LEA advances by eight words.
    const PATTERN: &[u8] = &[
        0xff, 0xc9, 0x48, 0x89, 0x07, 0x48, 0x89, 0x47, 0x08, 0x48, 0x89, 0x47, 0x10, 0x48,
        0x89, 0x47, 0x18, 0x48, 0x89, 0x47, 0x20, 0x48, 0x89, 0x47, 0x28, 0x48, 0x89, 0x47,
        0x30, 0x48, 0x89, 0x47, 0x38, 0x48, 0x8d, 0x7f, 0x40, 0x75, 0xd9,
    ];
    let cases: &[(&[u8], u32, &[(usize, u64)])] = &[
        (THREE, 110, &[(1, 0x12000), (11, 0x12001), (2, 31)]),
        (REVERSE, 60, &[(2, 160), (6, 0x120b0), (7, 0x120ad)]),
        (PATTERN, 55, &[(0, 0x1234567887654321), (1, 5), (7, 0x12000)]),
        (&[0xf3, 0xa6], 9, &[(1, 16), (6, 0x12000), (7, 0x12001)]),
        (&[0xf2, 0xa6], 10, &[(1, 16), (6, 0x12000), (7, 0x12100)]),
        (FILL, 50, &[(1, 0x12000), (7, 0x12014), (8, 0xe9)]),
        (COPY, 50, &[(14, 0x12000), (11, 0x12001), (8, 10), (7, u64::MAX)]),
        (FIND, 30, &[(0, 0x11fff)]),
        (READ_WORD, 40, &[(0, 0x12000), (6, 0x12014)]),
        (&[0xf3, 0x66, 0xa5], 10, &[(1, 10), (6, 0x12000), (7, 0x12003)]),
        (&[0xf3, 0x48, 0xab], 10, &[(0, 0x12345678), (1, 10), (7, 0x12040)]),
        (&[0xf3, 0xac], 10, &[(0, u64::MAX), (1, 10), (6, 0x12000)]),
        (&[0xf2, 0xae], 10, &[(1, 20), (7, 0x12000)]),
        (&[0xf3, 0xae], 10, &[(1, 20), (7, 0x12000), (0, 0x88)]),
    ];
    for guest in [false, true] {
        for &(code, total, init) in cases {
            let setup = || {
                let mut e = if guest {
                    paged(code).0
                } else {
                    let mut e = Engine::new(0, 0x20000);
                    let c = e.new_frame(code);
                    let d = e.new_frame(&[]);
                    e.map(START as u64, c, READ | EXECUTE).unwrap();
                    e.map(0x12000, d, READ | WRITE).unwrap();
                    e.cpu.pc = START as u64;
                    e
                };
                e.cpu.registers = [0; 16];
                e.cpu.flags = 0x843;
                for &(r, v) in init {
                    e.cpu.registers[r] = v;
                }
                for i in 0..200 {
                    e.write_memory(
                        0x12000 + i,
                        1,
                        if i == 9 {
                            0
                        } else if i < 9 {
                            0x88
                        } else {
                            (0x80 + i) & 255
                        },
                    )
                    .unwrap();
                }
                e
            };
            let snapshot = |e: &Engine| {
                (
                    e.cpu.clone(),
                    e.work.units,
                    e.work.retired,
                    (0..40).map(|i| e.read_memory(0x12000 + i * 8, 8).unwrap()).collect::<Vec<_>>(),
                )
            };
            let mut reference = setup();
            let mut states = vec![snapshot(&reference)];
            for _ in 0..total {
                assert_eq!(reference.run(1, &mut NoProcessIo), Stop::Budget);
                states.push(snapshot(&reference));
            }
            if guest && !matches!(code[0], 0xf2 | 0xf3) {
                use crate::jit::region::{Operation, Plan, Target::Inside};
                use crate::exec::stream::Repeat;
                use crate::exec::rules::{Work, decode_for_entry};
                // Build the actual edge and pay its first lap. Confirm
                // every subsequent cut uses the aggregate, including a
                // prefix with no new whole lap and the terminating edge.
                let mut pc = START as u64;
                let mut operations = Vec::new();
                while pc < START as u64 + code.len() as u64 {
                    let rule = decode_for_entry(&reference.memory, pc, &mut Work::default()).unwrap().rule;
                    let next = pc + u64::from(rule.length);
                    let j = if next == START as u64 + code.len() as u64 { 0 } else { operations.len() as u32 + 1 };
                    operations.push(Operation { pc, rule, taken: Inside(j), fallthrough: Inside(j) });
                    pc = next;
                }
                let plan = Plan { entry: START as u64, operations, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
                let cost = plan.operations.len() as u32;
                for limit in 1..=total - cost {
                    let mut actual = setup();
                    for _ in 0..cost { assert_eq!(actual.run(1, &mut NoProcessIo), Stop::Budget); }
                    assert_eq!(actual.cpu.pc, plan.entry);
                    let run = Repeat::at(&plan, cost as usize - 1).unwrap();
                    let closed = run.run(&mut actual.cpu, &mut actual.memory, &mut actual.index, false, limit, 0x88);
                    assert_eq!(closed, Some((limit, (limit % cost) as usize)), "{code:x?} limit={limit}");
                    let (cpu, _, _, bytes) = snapshot(&actual);
                    let expected = &states[(cost + limit) as usize];
                    assert_eq!(cpu.registers, expected.0.registers, "{code:x?} limit={limit}");
                    assert_eq!(cpu.flags, expected.0.flags, "{code:x?} limit={limit}");
                    assert_eq!(bytes, expected.3, "{code:x?} limit={limit}");
                }
            }
            for split in 0..=total {
                let mut actual = setup();
                for n in [split, total - split] {
                    assert_eq!(actual.run(n, &mut NoProcessIo), Stop::Budget);
                    assert_eq!(
                        snapshot(&actual),
                        states[actual.work.units as usize],
                        "guest={guest} code={code:x?} split={split}"
                    );
                }
                if split == 0 {
                    if code[0] != 0xf3 && code[0] != 0xf2 {
                        assert!(actual.region_work().groups > 0, "no stream {code:x?}");
                    }
                    assert!(
                        actual.work.placement_hits < reference.work.placement_hits,
                        "no grouping guest={guest} code={code:x?} actual={:?}",
                        actual.work
                    );
                }
            }
        }
    }
}

#[test]
fn a_taken_edge_cannot_outlive_an_instruction_change_or_a_page_fault() {
    let code = [0x48, 0x83, 0xc0, 1, 0x80, 0x38, 0, 0x75, 0xf7, 0xf4];
    let (mut e, ram) = paged(&code);
    ram.write(0x12000, &[7; 16]).unwrap();
    e.cpu.registers[0] = 0x11fff;
    assert_eq!(e.run(3, &mut NoProcessIo), Stop::Budget);
    ram.write(START as u64 + 6, &[7]).unwrap();
    assert_eq!(e.run(40, &mut NoProcessIo), Stop::Halt);
    assert_eq!((e.cpu.registers[0], e.work.retired, e.work.units), (0x12001, 7, 7));

    let (mut e, ram) = paged(&code);
    ram.write(0x1fffe0, &[7; 32]).unwrap();
    e.cpu.registers[0] = 0x1fffdf;
    assert!(matches!(e.run(200,&mut NoProcessIo),Stop::Fault(f) if f.address == 0x200000));
    assert_eq!((e.cpu.pc, e.cpu.registers[0]), (START as u64 + 4, 0x200000));
    assert_eq!((e.work.retired, e.work.units), (97, 98));
}

#[test]
fn reverse_alias_and_segment_wrapping_obey_the_element_order() {
    // DF=1, overlapping word copy through an FS-relative alternate VA.
    // Read the whole word first, including at a distance of one byte.
    let (mut e, ram) = paged(&[0x64, 0xf3, 0x66, 0xa5]);
    ram.write(0x3008, &0x83u64.to_le_bytes()).unwrap();
    let mut expected = std::array::from_fn::<u8, 80, _>(|i| i as u8);
    ram.write(0x13000, &expected).unwrap();
    e.cpu.fs_base = 0x213041;
    e.cpu.flags |= 1 << 10;
    e.cpu.registers[1] = 32;
    e.cpu.registers[6] = u64::MAX;
    e.cpu.registers[7] = 0x1303f;
    for i in 0..32 {
        let from = 64 - 2 * i;
        let word = [expected[from], expected[from + 1]];
        expected[from - 1..from + 1].copy_from_slice(&word);
    }
    assert_eq!(e.run(32, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.registers[1], e.cpu.registers[6], e.cpu.registers[7]), (0, u64::MAX - 64, 0x12fff));
    assert_eq!((e.work.retired, e.work.units, e.work.placement_hits), (1, 32, 0));
    let mut received = [0; 80];
    ram.read(0x13000, &mut received).unwrap();
    assert_eq!(received, expected);
}

#[test]
fn observed_diamond_uses_live_values_and_both_successors_on_every_split() {
    use crate::mem::READ;
    // Read a byte, branch on its low bit, add or subtract, then write
    // through another register. The output feeds a later input.
    let code = [
        0x0f, 0xb6, 0x06, // movzx eax, byte [rsi]
        0xa8, 1, // test al, 1
        0x74, 4, // jz even
        0x01, 0xc3, // add ebx, eax
        0xeb, 2, // jmp store
        0x29, 0xc3, // even: sub ebx, eax
        0x88, 0x1f, // store: mov [rdi], bl
        0x48, 0xff, 0xc6, // inc rsi
        0x48, 0xff, 0xc7, // inc rdi
        0xff, 0xc9, // dec ecx
        0x75, 0xe7, // jnz head
    ];
    for guest in [false, true] {
        let start = || {
            let mut e = if guest {
                paged(&code).0
            } else {
                let mut e = Engine::new(0, 0x20000);
                let c = e.new_frame(&code);
                let data = e.new_frame(&[]);
                e.map(START as u64, c, READ | EXECUTE).unwrap();
                e.map(0x12000, data, READ | WRITE).unwrap();
                e.cpu.pc = START as u64;
                e
            };
            e.cpu.registers[1] = 18;
            e.cpu.registers[3] = 0x31;
            e.cpu.registers[6] = 0x12000;
            e.cpu.registers[7] = 0x12004;
            e.write_memory(0x12000, 4, 0x02071403).unwrap();
            e
        };
        let snapshot = |e: &Engine| {
            (
                e.cpu.clone(),
                e.work.units,
                e.work.retired,
                [0, 8, 16].map(|i| e.read_memory(0x12000 + i, 8).unwrap()),
            )
        };
        let mut slow = start();
        let mut states = vec![snapshot(&slow)];
        while slow.cpu.pc != START as u64 + code.len() as u64 {
            assert!(states.len() <= 180);
            assert_eq!(slow.run(1, &mut NoProcessIo), Stop::Budget);
            states.push(snapshot(&slow));
        }
        let total = slow.work.units as u32;
        assert!((163..180).contains(&total));
        for split in 0..=total {
            let mut fast = start();
            for n in [split, total - split] {
                assert_eq!(fast.run(n, &mut NoProcessIo), Stop::Budget);
                assert_eq!(snapshot(&fast), states[fast.work.units as usize]);
            }
            assert_eq!(fast.work.placement_hits, slow.work.placement_hits);
            assert!(fast.region_work().followed * 3 > fast.work.placement_hits * 2);
        }
    }
}

#[test]
fn stream_review_stops_at_the_first_unsupported_op_and_retries_after_a_change() {
    // xor eax,eax / lea rdi,[rdi+1] / dec ecx / jnz head
    let (mut e, ram) = paged(&[0x31, 0xc0, 0x48, 0x8d, 0x7f, 1, 0xff, 0xc9, 0x75, 0xf6]);
    e.cpu.registers[1] = 32;
    e.cpu.registers[7] = 0x12000;
    assert_eq!(e.run(128, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.region_work().stream_lookups, 1);
    assert_eq!(e.region_work().groups, 0);

    // Replace the first operation with mov [rdi],al at the same PC.
    ram.write(START as u64, &[0x88, 0x07]).unwrap();
    e.cpu.pc = START as u64;
    e.cpu.registers[0] = 0x45;
    e.cpu.registers[1] = 32;
    e.cpu.registers[7] = 0x12000;
    assert_eq!(e.run(128, &mut NoProcessIo), Stop::Budget);
    assert!(e.region_work().groups > 0);
    assert_eq!(e.cpu.registers[7], 0x12020);
    assert_eq!(e.read_memory(0x12018, 8), Ok(0x4545454545454545));
}

#[test]
fn a_search_stops_in_the_same_lap_in_grants_of_any_length() {
    // movzbl 1(%rsi),%eax; cmp $65,%al; a branch taken to leave, one taken
    // over a jump out, or one that goes on either way; add $1,%rsi;
    // dec %ecx; jnz; hlt
    let head = [0x0f, 0xb6, 0x46, 0x01, 0x3c, 0x41];
    let step = [0x48, 0x83, 0xc6, 0x01, 0xff, 0xc9, 0x75];
    // The same against a second stream: cmp 64(%rsi),%al
    let pair = [0x0f, 0xb6, 0x46, 0x01, 0x3a, 0x46, 0x40];
    let cases: [(&[u8], &[u8], u8); 4] = [
        (&head, &[0x75, 0x08], 0xf0), (&head, &[0x74, 0x02, 0xeb, 0x08], 0xee), (&head, &[0x74, 0x00], 0xf0),
        (&pair, &[0x75, 0x08], 0xef),
    ];
    for (test, branch, back) in cases {
        let code = [test, branch, &step, &[back, 0xf4]].concat();
        let end = (START + code.len() - 1) as u64;
        for run in [70, 75, 82, 95, 120, 300] {
            let start = || {
                let (mut e, ram) = paged(&code);
                ram.write(0x12000, &vec![65; run]).unwrap();
                ram.write(0x12000 + run as u64, &[32; 900]).unwrap();
                e.cpu.registers[1] = 400;
                e.cpu.registers[6] = 0x12000;
                e
            };
            let mut slow = start();
            while slow.cpu.pc < end { slow.run(1, &mut NoProcessIo); }
            slow.run(1, &mut NoProcessIo);
            // Grants that double as well: a group then starts at any lap. No
            // grant is cut to the work left, so a group could go too far.
            for grant in [8, 64, 128, 1024, 0] {
                let mut fast = start();
                let mut next = 1;
                while fast.cpu.pc < end {
                    fast.run(if grant == 0 { next } else { grant }, &mut NoProcessIo);
                    next = next.saturating_mul(2);
                }
                fast.run(1, &mut NoProcessIo);
                let name = format!("{branch:x?} after {run} in grants of {grant}");
                assert_eq!((fast.cpu.pc, fast.cpu.registers), (slow.cpu.pc, slow.cpu.registers), "{name}");
                assert_eq!(fast.cpu.flags & 0x8d5, slow.cpu.flags & 0x8d5, "{name}");
            }
        }
    }
}

#[test]
fn a_committed_scan_reads_both_of_its_streams() {
    let (e, ram) = paged(&[0xf4]);
    ram.write(0x12000, &[65; 100]).unwrap();
    ram.write(0x12000 + 100, &[32; 100]).unwrap();
    let mut memory = e.memory;
    for at in [0x12000, 0x12040] { memory.check(at, 1, crate::mem::READ).unwrap(); memory.read(at, 1).unwrap(); }
    let request = crate::mem::Transfer::new(Some(0x12000), Some(0x12040), 1, false, 100).until(0, false);
    let done = memory.committed(request).unwrap();
    assert_eq!((done.count, done.last, done.extra[0]), (37, 65, 32));
}

#[test]
fn a_store_replacing_the_next_instruction_ends_a_live_chain() {
    // mov [rdi], al / add bl, 1 / jnz head
    let (mut e, ram) = paged(&[0x88, 7, 0x80, 0xc3, 1, 0x75, 0xf9]);
    e.cpu.registers[0] = 9;
    e.cpu.registers[3] = 0;
    e.cpu.registers[7] = 0x14000;
    ram.write(0x3008, &0x83u64.to_le_bytes()).unwrap();
    assert_eq!(e.run(12, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[3], 4);
    e.cpu.registers[7] = 0x200000 + START as u64 + 4;
    assert_eq!(e.run(2, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[3], 13);
    assert_eq!(e.work.retired, 14);
}

#[test]
fn a_renewed_run_must_include_the_last_byte_of_its_branch() {
    // Two NOPs and JMP -4. Change the displacement on the next page
    // after the engine has observed several full returns to the start.
    for offset in [4092, 4093, 4094] {
        let (mut e, ram) = paged(&[]);
        let start = START + offset;
        ram.0.borrow_mut().put(start, &[0x90, 0x90, 0xeb, 0xfc]);
        e.cpu.pc = start as u64;
        assert_eq!(e.run(12, &mut NoProcessIo), Stop::Budget);
        assert_eq!(e.cpu.pc, start as u64);
        ram.0.borrow_mut().put(start + 3, &[0]);
        assert_eq!(e.run(3, &mut NoProcessIo), Stop::Budget);
        assert_eq!(e.cpu.pc, start as u64 + 4);
        assert_eq!((e.work.units, e.work.retired), (15, 15));
    }
}

#[test]
fn one_current_fetch_renews_only_an_intact_same_page_run() {
    use crate::{mem::index::SpanIndex, jit::region::{Graph, Stamp}, exec::rules::{Rule, Resolved}, arch::x86::decode::Instruction};
    let (mut cpu, ram) = paged(&[0x90, 0x90, 0xeb, 0xfc]);
    let mut graph = Graph::new(0, u32::MAX);
    let mut index = SpanIndex::with_watches(4, false);
    let pc = START as u64;
    let before = Stamp::current(&cpu.memory, &index, pc);
    let nop = Rule::new(Instruction::Nop, 1);
    let mut handles = Vec::new();
    for (i, rule) in [nop, nop, Rule::new(Instruction::Jump(-4), 2)].into_iter().enumerate() {
        let at = pc + i as u64;
        let mut sources = [ram.fetch(at).unwrap().1; 15];
        for n in 1..rule.length {
            sources[n as usize] = ram.fetch(at + u64::from(n)).unwrap().1;
        }
        let resolved = Resolved { id: i as u32, sources, length: rule.length, contiguous: true };
        let h = index.place(at, &resolved, before.epoch, &cpu.memory).unwrap();
        handles.push(h);
        graph.admit_at(at, at as u32, rule, h, before).unwrap();
        if i > 0 {
            let edge = graph.reach(i as u32 - 1, at, &mut None);
            graph.arrive(edge, before, before, &index, |_, _| panic!(), || false).unwrap();
        }
    }
    assert!(handles[0].shares_grant(handles[2]));
    assert_eq!(graph.end(0, before, 3), 2);
    ram.0.borrow_mut().invalidate();
    let now = Stamp::current(&cpu.memory, &index, pc);
    assert_ne!(graph.stamp(0), now);
    let source = ram.fetch(pc).unwrap().1;
    assert!(cpu.memory.authorized(pc, source));
    assert!(!index.fetched(handles[0], now.epoch, &cpu.memory));
    assert_eq!(index.refresh(handles[0], now.epoch, &mut cpu.memory), Some(0));
    graph.admit_at(pc, pc as u32, nop, handles[0], now).unwrap();
    assert!(index.fetched(handles[2], now.epoch, &cpu.memory));
    assert_eq!(graph.end(0, now, 3), 2);
    index.invalidate(handles[1]);
    assert_ne!(graph.stamp(0), Stamp::current(&cpu.memory, &index, pc));
    assert_eq!(index.refresh(handles[0], now.epoch, &mut cpu.memory), None);
}

#[test]
fn a_linked_edge_does_not_step_past_the_pit_deadline() {
    use crate::arch::x86::decode::Width::Byte;
    let (mut e, ram) = paged(&[0x48, 0x01, 0xd8, 0x83, 0xe0, 3, 0xeb, 0xf8]);
    let handler = install_gate(&mut e, &ram, 32);
    let b = e.board_mut().unwrap();
    for (port, value) in
        [(0x20, 0x11), (0x21, 32), (0x21, 4), (0x21, 1), (0x21, 254), (0x43, 0x30), (0x40, 2), (0x40, 0)]
    {
        b.ports.access(port, Byte, Some(value), 0).unwrap();
    }
    e.cpu.flags = 514;
    assert_eq!(e.run(513, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.pc, e.work.units, e.work.retired), (handler, 513, 512));
    assert!(e.region_work().followed > 460);
}

#[test]
fn data_remaps_only_revoke_their_own_walks() {
    let (_, ram) = paged(&[0x90]);
    let pc = START as u64;
    let (_, source) = ram.fetch(pc).unwrap();
    let epoch = ram.epoch();
    // Two adjacent large-page entries. Only the first grants instruction fetch.
    ram.write(0x11000, &[1]).unwrap();
    ram.0.borrow_mut().put(0x211000, &[2]);
    for i in 0..512 {
        let base = (i & 1) * 0x200000u64;
        ram.write(0x3008, &(base | 0x83).to_le_bytes()).unwrap();
        let mut byte = [0];
        ram.read(0x211000, &mut byte).unwrap();
        assert_eq!(byte, [1 + (i & 1) as u8]);
        assert_eq!(ram.epoch(), epoch);
    }
    assert!(ram.authorized(pc, source));
    ram.write(0x3007, &[0x80]).unwrap();
    assert_ne!(ram.epoch(), epoch);
    assert!(!ram.authorized(pc, source));
}

#[test]
fn permission_only_renewal_watches_every_level_without_setting_accessed() {
    let (_, ram) = paged(&[0x90]);
    let pc = START as u64;
    let (_, source) = ram.fetch(pc).unwrap();
    for (at, value) in [(0x1000, 0x2003u64), (0x2000, 0x3003), (0x3000, 0x83)] {
        let mut s = ram.0.borrow_mut();
        s.put(at, &value.to_le_bytes());
        drop(s);
        assert!(ram.authorized(pc, source));
        assert_eq!(ram.0.borrow().byte(at as u64), Some(value as u8));
        let before = ram.epoch();
        ram.0.borrow_mut().put(at + 7, &[0x80]);
        assert_ne!(ram.epoch(), before);
        assert!(!ram.authorized(pc, source));
        ram.0.borrow_mut().put(at + 7, &[0]);
    }
    assert!(ram.refetch(pc, source));
    for at in [0x1000, 0x2000, 0x3000] {
        assert_eq!(ram.0.borrow().byte(at).unwrap() & 0x20, 0x20);
    }
}

#[test]
fn repeated_execute_probes_preserve_offset_privilege_and_first_fetch() {
    let (_, ram) = paged(&[0x90, 0xcc]);
    let pc = START as u64;
    let (_, first) = ram.fetch(pc).unwrap();
    let (_, second) = ram.fetch(pc + 1).unwrap();
    ram.0.borrow_mut().put(0x3000, &0x83u64.to_le_bytes());
    for _ in 0..128 {
        assert!(ram.authorized(pc, first));
        assert!(ram.authorized(pc + 1, second));
        assert!(!ram.authorized(pc, second));
        assert_eq!(ram.0.borrow_mut().inspect(pc + 1), Some(0xcc));
    }
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x83));
    ram.0.borrow_mut().set_user(true);
    assert!(!ram.authorized(pc, first));
    ram.0.borrow_mut().set_user(false);
    assert!(ram.authorized(pc, first));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x83));
    assert!(ram.refetch(pc, first));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0xa3));
    // A new physical frame can have the same page offset and version.
    ram.0.borrow_mut().put(0x3000, &0x200083u64.to_le_bytes());
    assert!(!ram.authorized(pc, first));
    assert_eq!(ram.0.borrow_mut().inspect(pc), Some(0));
}

#[test]
fn permission_probes_never_cache_an_uncommitted_translation() {
    use crate::mem::READ;
    let (_, ram) = paged(&[0x90]);
    let va = 0x211000;
    ram.write(0x3008, &0x83u64.to_le_bytes()).unwrap();
    assert!(ram.permits(va, 1, WRITE));
    assert_eq!(ram.0.borrow().byte(0x3008), Some(0x83));
    ram.read(va, &mut [0]).unwrap();
    assert_eq!(ram.0.borrow().byte(0x3008), Some(0xa3));
    ram.write(va, &[42]).unwrap();
    assert_eq!(ram.0.borrow().byte(0x3008), Some(0xe3));
    ram.0.borrow_mut().set_user(true);
    assert!(!ram.permits(va, 1, READ));
    ram.0.borrow_mut().set_user(false);
    ram.write(0x3008, &0x200081u64.to_le_bytes()).unwrap();
    assert!(ram.write(va, &[99]).is_err());
    let mut byte = [255];
    ram.read(va, &mut byte).unwrap();
    assert_eq!(byte, [0]);
    assert_eq!(ram.0.borrow().byte(0x11000), Some(42));
}

#[test]
fn comparison_fault_on_the_second_source_preserves_restart_flags() {
    let (mut e, ram) = paged(&[0xf3, 0xa6]);
    e.cpu.registers[1] = 65;
    e.cpu.registers[6] = 0x12000;
    e.cpu.registers[7] = 0x1fffe0;
    e.cpu.flags = 0x803;
    e.board_mut().unwrap().idtr = (0, 0);
    assert!(matches!(e.run(65, &mut NoProcessIo), Stop::Fault(_)));
    assert_eq!(e.cpu.flags, 0x803);
    assert_eq!((e.work.units, e.work.retired), (33, 0));
    assert_eq!((e.cpu.registers[1], e.cpu.registers[6], e.cpu.registers[7]), (33, 0x12020, 0x200000));
    ram.write(0x3008, &0x200083u64.to_le_bytes()).unwrap();
    ram.write(0x200003, &[1]).unwrap();
    assert_eq!(e.run(4, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.registers[1], e.work.retired), (29, 1));
    assert_eq!(e.cpu.flags & crate::arch::x86::ZF, 0);
}

#[test]
fn verify_segment_checks_rights_without_loading_or_marking_a_descriptor() {
    use crate::arch::x86::ZF;
    let (mut e, ram) = paged(&[0x0f, 0x00, 0xe0, 0x0f, 0x00, 0xe8]); // VERR AX, VERW AX
    let original = e.board_mut().unwrap().selectors;
    for (access, selector, read, write) in [
        (0x92u8, 24, true, true),  // writable data
        (0x90, 24, true, false),   // read-only data
        (0x98, 24, false, false),  // execute-only
        (0x9a, 24, true, false),   // readable code
        (0x89, 24, false, false),  // system
        (0x92, 27, false, false),  // RPL exceeds DPL
        (0x9e, 27, true, false),   // readable conforming code
        (0x92, 28, false, false),  // null LDT
        (0x92, 0, false, false),   // null selector
        (0x92, 32, false, false),  // beyond GDTR.limit
    ] {
        ram.0.borrow_mut().put(GDT + 29, &[access]);
        e.cpu.pc = START as u64;
        e.cpu.registers[0] = 0xffff_0000 | selector;
        for expected in [read, write] {
            let flags = 0x897;
            e.cpu.flags = flags | if expected { 0 } else { ZF };
            assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
            assert_eq!(e.cpu.flags, flags | if expected { ZF } else { 0 });
        }
        assert_eq!(e.board_mut().unwrap().selectors, original);
        assert_eq!(ram.0.borrow().byte((GDT + 29) as u64), Some(access));
    }
}

#[test]
fn verify_segment_uses_the_callers_operand_and_the_supervisors_table() {
    use crate::arch::x86::ZF;
    let (mut e, ram) = paged(&[]);
    let user_pc = 0x200000;
    {
        let mut s = ram.0.borrow_mut();
        for (at, word) in [(0x1000, 0x2007u64), (0x2000, 0x3007), (0x3008, 0x200087)] {
            s.put(at, &word.to_le_bytes());
        }
        s.put(user_pc, &[0x0f, 0x00, 0x2b, 0x0f, 0x00, 0x2b, 0x0f, 0x00, 0x2b]); // VERW [RBX]
        s.put(user_pc + 64, &[24, 0]);
        s.put(GDT + 29, &[0xf2]);
        s.set_user(true);
    }
    e.cpu.pc = user_pc as u64;
    e.cpu.registers[3] = (user_pc + 64) as u64;
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.flags & ZF, ZF);
    ram.0.borrow_mut().put(GDT + 29, &[0x92]); // DPL 0
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.flags & ZF, 0);
    e.cpu.registers[3] = GDT as u64;
    e.cpu.flags |= ZF;
    assert!(matches!(e.run(1, &mut NoProcessIo), Stop::Fault(f) if f.address == GDT as u64));
    assert_eq!((e.cpu.flags & ZF, e.work.retired, e.cpu.pc), (ZF, 2, user_pc as u64 + 6));
    assert!(ram.0.borrow().user);
}

#[test]
fn code_window_reuse_rechecks_the_full_pc_page_tables_and_code_version() {
    let (mut e, ram) = paged(&[0xb8, 1, 0, 0, 0]);
    let low = START as u64;
    let high = (1u64 << 32) + low;
    // Same low 32 bits, different page directories and physical frames.
    {
        let mut m = ram.0.borrow_mut();
        m.put(0x2020, &0x4003u64.to_le_bytes());
        m.put(0x4000, &0x200083u64.to_le_bytes());
        m.put(0x200000 + START, &[0xb8, 2, 0, 0, 0]);
    }
    let run = |e: &mut Engine, pc, expected| {
        e.cpu.pc = pc;
        e.cpu.registers[0] = 0;
        assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
        assert_eq!((e.cpu.pc, e.cpu.registers[0]), (pc + 5, expected));
    };
    for _ in 0..3 {
        run(&mut e, low, 1);
        run(&mut e, high, 2);
    }
    assert_eq!((e.work.decoded, e.work.unique_starts, e.work.placement_hits), (2, 2, 4));
    assert_eq!(e.region_work().admitted, 2);
    // A page-table rewrite can present the same bytes, yet a real
    // instruction fetch still has to mark the mapping accessed again.
    ram.0.borrow_mut().put(0x3000, &0x83u64.to_le_bytes());
    e.cpu.pc = low;
    assert_eq!(e.instruction_byte(0), Some(0xb8));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x83));
    run(&mut e, low, 1);
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0xa3));
    ram.0.borrow_mut().put(0x200000 + START + 1, &[3]);
    run(&mut e, high, 3);
    run(&mut e, low, 1);
    ram.0.borrow_mut().put(0x4000, &(0x200083u64 | (1 << 63)).to_le_bytes());
    e.cpu.pc = high;
    assert!(matches!(e.run(1, &mut NoProcessIo), Stop::Fault(f) if f.address == high && f.access == EXECUTE));
    assert_eq!((e.cpu.pc, e.work.retired), (high, 9));
    ram.0.borrow_mut().put(0x4000, &0x83u64.to_le_bytes());
    run(&mut e, high, 1);
}

#[test]
fn a_window_retains_observed_edges_but_not_an_unfinished_transition() {
    let (mut e, ram) = paged(&[0x90, 0xb8, 1, 0, 0, 0]);
    let low = START as u64;
    let high = (1u64 << 32) + low;
    {
        let mut m = ram.0.borrow_mut();
        m.put(0x2020, &0x4003u64.to_le_bytes());
        m.put(0x4000, &0x200083u64.to_le_bytes());
        m.put(0x200000 + START, &[0x90, 0xb8, 2, 0, 0, 0]);
    }
    let run = |e: &mut Engine, pc, count| {
        e.cpu.pc = pc;
        assert_eq!(e.run(count, &mut NoProcessIo), Stop::Budget);
        e.cpu.registers[0]
    };
    for _ in 0..3 {
        assert_eq!(run(&mut e, low, 2), 1);
        assert_eq!(run(&mut e, high, 2), 2);
    }
    let w = e.region_work();
    assert_eq!((w.admitted, w.edge_updates, w.splits), (4, 2, 0));

    // A direct entry in the middle of the old block must split it, even
    // when this is where the interrupted sequential edge would have led.
    run(&mut e, low, 1);
    assert_eq!(run(&mut e, high, 2), 2);
    assert_eq!(run(&mut e, low + 1, 1), 1);
    let w = e.region_work();
    assert_eq!((w.admitted, w.edge_updates, w.splits), (4, 2, 1));

    // A nonresident successor is still subject to byte and execute checks.
    ram.0.borrow_mut().put(0x200000 + START + 2, &[9]);
    assert_eq!(run(&mut e, high, 2), 9);
    assert_eq!(run(&mut e, low, 2), 1);
    ram.0.borrow_mut().put(0x4000, &(0x200083u64 | (1 << 63)).to_le_bytes());
    e.cpu.pc = high;
    assert!(matches!(e.run(2, &mut NoProcessIo), Stop::Fault(f) if f.address == high && f.access == EXECUTE));
    assert_eq!(e.cpu.registers[0], 1);
}

#[test]
fn the_baseline_cpu_exposes_mmx_and_preserves_its_aliases_across_fxsave() {
    let (mut e, _) = paged(&[
        0x0f, 0xa2,                   // CPUID
        0x48, 0x0f, 0x6e, 0xc0,       // MOVQ MM0,RAX
        0x0f, 0x73, 0xf0, 2,          // PSLLQ MM0,2
        0x0f, 0xae, 0x07,             // FXSAVE [RDI]
        0x0f, 0x77,                   // EMMS
        0x0f, 0xae, 0x0f,             // FXRSTOR [RDI]
        0x48, 0x0f, 0x7e, 0xc3,       // MOVQ RBX,MM0
        0xdb, 0xe3,                   // FNINIT
    ]);
    let base = 0x12000;
    e.cpu.registers[0] = 1;
    e.cpu.registers[7] = base;
    e.cpu.vectors[0] = [0x55; 16];
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    let baseline = 1 | (1 << 8) | (1 << 15) | (15 << 23);
    assert_eq!(e.cpu.registers[2] & baseline, baseline);
    e.cpu.registers[0] = 21;
    assert_eq!(e.run(3, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.read_memory(base + 4, 1), Ok(0xff));
    assert_eq!(e.read_memory(base + 32, 8), Ok(84));
    assert_eq!(e.read_memory(base + 40, 2), Ok(0xffff));
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.fpu.tags, 0);
    e.cpu.fpu.registers[0] = [0; 10];
    assert_eq!(e.run(2, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.fpu.tags, e.cpu.registers[3]), (0xff, 84));
    assert_eq!(e.cpu.vectors[0], [0x55; 16]);
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.fpu.tags, 0);
}

#[test]
fn a_faulting_mmx_source_does_not_enter_mmx_state() {
    let (mut e, _) = paged(&[0x0f, 0x6f, 0x03]); // MOVQ MM0,[RBX]
    e.cpu.registers[3] = 0x1ffffc;
    let before = e.cpu.clone();
    assert!(matches!(e.run(1, &mut NoProcessIo), Stop::Fault(f) if f.address == 0x200000));
    assert_eq!(e.cpu, before);
    assert_eq!(e.work.retired, 0);
}

#[test]
fn implicit_descriptor_fault_uses_supervisor_error_bits_and_the_user_return_frame() {
    let (mut e, ram) = paged(&[]);
    let handler = install_gate(&mut e, &ram, 14);
    let (pc, top) = (0x400000u64, 0x60000u64);
    {
        let b = e.board_mut().unwrap();
        // The handler descriptor is mapped, the queried entry crosses
        // into an absent page. The source selector lives in AX.
        b.gdtr = (0x1fffe0, 0x27);
        b.task = Some((0x38, 0xb000, 0x67));
        b.selectors[1] = 0x33;
        b.selectors[2] = 0x2b;
        let mut s = ram.0.borrow_mut();
        for (at, word) in [
            (0x1000, 0x2007u64), (0x2000, 0x3007), (0x3010, 0x200087),
            (0x1ffff0, 0x00af9b000000ffff), (0xb004, top),
        ] {
            s.put(at, &word.to_le_bytes());
        }
        s.put(0x200000, &[0x0f, 0x00, 0xe8]);
        s.set_user(true);
    }
    e.cpu.pc = pc;
    e.cpu.registers[0] = 0x23;
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!((e.cpu.pc, e.work.retired, e.work.units), (handler, 0, 1));
    assert_eq!(e.cpu.cr2, 0x200000);
    assert_eq!(e.read_memory(top - 48, 8), Ok(0));
    assert_eq!(e.read_memory(top - 40, 8), Ok(pc));
    assert_eq!(e.read_memory(top - 32, 8), Ok(0x33));
}

#[test]
fn a_page_run_renews_access_once_and_still_rejects_versions_and_seams() {
    let (_, ram) = paged(&[0xb8, 1, 2, 3, 4]);
    let pc = START as u64;
    let (_, source) = ram.fetch(pc).unwrap();
    ram.0.borrow_mut().put(0x3000, &0x83u64.to_le_bytes());
    assert!(ram.authorized_run(pc, source, 5));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x83));
    assert!(ram.refetch_run(pc, source, 5));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0xa3));
    let (_, last) = ram.fetch(pc + 4095).unwrap();
    assert!(ram.authorized_run(pc + 4095, last, 1));
    assert!(!ram.authorized_run(pc + 4095, last, 2));
    assert!(!ram.refetch_run(pc + 4095, last, 2));
    // Change only the last byte. The first source token must also expire.
    ram.0.borrow_mut().put(START + 4, &[9]);
    assert!(!ram.authorized_run(pc, source, 5));
    assert!(!ram.refetch_run(pc, source, 5));
}

#[test]
fn only_a_committed_fetch_can_renew_neighbours_until_the_next_revocation() {
    let (mut cpu, ram) = paged(&[0x90; 8]);
    let pc = START as u64;
    let (_, first) = ram.fetch(pc).unwrap();
    let (_, next) = ram.fetch(pc + 1).unwrap();
    let (_, last) = ram.fetch(pc + 4095).unwrap();
    let m = &mut cpu.memory;
    ram.0.borrow_mut().put(0x3000, &0x83u64.to_le_bytes());
    let epoch = ram.epoch();
    assert!(m.authorized(pc, first));
    assert!(!m.fetched(epoch, pc + 1, next, 1));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x83));
    assert!(m.refetch(epoch, pc, first, 1));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0xa3));
    assert!(m.fetched(epoch, pc + 1, next, 7));
    assert!(m.fetched(epoch, pc + 4095, last, 1));
    assert!(!m.fetched(epoch, pc + 4095, last, 2));
    assert!(!m.fetched(epoch, pc + 1, first, 1));
    assert!(!m.fetched(epoch, pc + 4096, first, 1));
    assert!(!m.fetched(epoch, pc, crate::mem::index::ByteSource { frame: first.frame + 1, ..first }, 1));

    ram.0.borrow_mut().set_user(true);
    assert!(!m.fetched(ram.epoch(), pc + 1, next, 1));
    assert!(!m.refetch(ram.epoch(), pc, first, 1));
    ram.0.borrow_mut().set_user(false);
    assert!(m.refetch(ram.epoch(), pc, first, 1));
    // A store through a different virtual address revokes the physical frame.
    ram.0.borrow_mut().put(0x3008, &0x83u64.to_le_bytes());
    ram.write(0x200000 + pc + 7, &[0xf4]).unwrap();
    assert!(!m.fetched(ram.epoch(), pc + 1, next, 1));
    assert!(!m.refetch(ram.epoch(), pc, first, 1));
    let (_, fresh) = ram.fetch(pc).unwrap();
    assert!(m.refetch(ram.epoch(), pc, fresh, 1));
    assert!(!m.fetched(ram.epoch(), pc, first, 1));
    ram.0.borrow_mut().put(0x3007, &[0x80]);
    assert!(!m.fetched(ram.epoch(), pc, fresh, 1));
    assert!(!m.refetch(ram.epoch(), pc, fresh, 1));
}

#[test]
fn a_renewed_edge_still_checks_every_run_and_the_handle() {
    let (mut cpu, ram) = paged(&[0x90]);
    let pc = START as u64 + 4095;
    let first = ram.fetch(pc).unwrap().1;
    let next = ram.fetch(pc + 1).unwrap().1;
    let split = cpu.index.insert(pc, 1, &[first, next]).unwrap();
    let single = cpu.index.insert(pc + 1, 2, &[next]).unwrap();
    let epoch = ram.epoch();
    assert!(cpu.memory.refetch(epoch, pc, first, 1));
    assert!(!cpu.index.fetched(split, epoch, &cpu.memory));
    assert!(cpu.memory.refetch(epoch, pc + 1, next, 1));
    assert!(!cpu.index.fetched(split, epoch, &cpu.memory));
    assert!(cpu.index.fetched(single, epoch, &cpu.memory));
    cpu.index.invalidate(single);
    assert!(!cpu.index.fetched(single, epoch, &cpu.memory));
}

#[test]
fn a_remembered_run_stops_inside_the_prefix_on_fault_or_self_write() {
    let code = [
        0xff, 0xc3, // inc ebx
        0x88, 0x07, // mov [rdi], al
        0xff, 0xc2, // inc edx
        0x48, 0x81, 0xc7, 0, 0x10, 0, 0, // add rdi, 4096
        0xeb, 0xf1, // jmp back
    ];
    for target in [START as u64 + 4, 0x200000] {
        let (mut e, _) = paged(&code);
        e.cpu.registers[0] = 0xf4; // HLT, replacing the next INC in the first case
        e.cpu.registers[7] = target - 8 * 4096;
        let stop = e.run(128, &mut NoProcessIo);
        assert!(e.region_work().followed >= 25);
        assert_eq!((e.cpu.registers[3], e.cpu.registers[2]), (9, 8));
        if target == 0x200000 {
            assert!(matches!(stop, Stop::Fault(f) if f.address == target));
            assert_eq!(e.cpu.pc, START as u64 + 2);
            assert_eq!((e.work.retired, e.work.units), (41, 42));
        } else {
            assert_eq!(stop, Stop::Halt);
            assert_eq!((e.work.retired, e.work.units), (43, 43));
        }
    }
}

#[test]
fn only_reused_plans_keep_their_dependencies_across_a_cold_scan() {
    let (cpu, ram) = paged(&[0x90; 32]);
    let pc = START as u64;
    for reused in [false, true] {
        let mut index = crate::mem::index::SpanIndex::new(4);
        let h: Vec<_> = (pc..pc + 4).map(|at| {
            index.insert(at, 0, &[ram.fetch(at).unwrap().1]).unwrap()
        }).collect();
        if reused { assert_eq!(index.hit(h[1]), Some(0)); }
        let deps = [h[0], h[1]];
        index.bind(&deps, &cpu.memory).unwrap();
        index.bind(&deps, &cpu.memory).unwrap();
        let epoch = index.code_epoch();
        if reused {
            // More than two complete scans cannot split this pair.
            let mut next = h[3];
            for at in pc + 4..pc + 20 {
                next = index.insert(at, 0, &[ram.fetch(at).unwrap().1]).unwrap();
                assert!(deps.iter().all(|&d| index.get(d).is_some()));
                assert_eq!(index.code_epoch(), epoch);
            }
            // A competing plan can displace the oldest protected slot.
            assert_eq!(index.hit(next), Some(0));
            index.bind(&[next], &cpu.memory).unwrap();
        }
        index.insert(pc, 0, &[ram.fetch(pc).unwrap().1]).unwrap();
        assert!(index.get(h[0]).is_none());
        assert_ne!(index.code_epoch(), epoch);
    }
}

#[test]
fn a_bound_plan_checks_distinct_translations_and_still_rejects_recycling() {
    let (mut cpu, ram) = paged(&[0x90; 128]);
    let pc = START as u64;
    let mut deps = Vec::new();
    // Two pages, revisited in alternating order. The final instruction
    // crosses the same boundary, so contributes no further probes.
    for i in 0..128 {
        for at in [pc + i, pc + 4096 + i] {
            deps.push(cpu.index.insert(at, 0, &[ram.fetch(at).unwrap().1]).unwrap());
        }
    }
    let seam = [ram.fetch(pc + 4095).unwrap().1, ram.fetch(pc + 4096).unwrap().1];
    deps.push(cpu.index.insert(pc + 4095, 0, &seam).unwrap());
    let permissions = cpu.index.bind(&deps, &cpu.memory).unwrap();
    let mut checks = 0;
    ram.0.borrow_mut().put(0x3000, &0x83u64.to_le_bytes());
    assert!(permissions.recheck(&cpu.index, &cpu.memory, &deps, true, false, &mut checks));
    assert_eq!(checks, 2);
    // A plan check did not satisfy an instruction fetch or set A.
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x83));
    assert!(!cpu.memory.fetched(ram.epoch(), pc + 4095, seam[0], 1));
    let epoch = cpu.index.code_epoch();
    cpu.index.invalidate(deps[127]);
    assert_ne!(cpu.index.code_epoch(), epoch);
    assert!(!permissions.recheck(&cpu.index, &cpu.memory, &deps, true, true, &mut checks));
    assert!(!permissions.recheck(&cpu.index, &cpu.memory, &deps, false, true, &mut checks));
    assert!(cpu.index.bind(&deps, &cpu.memory).is_none());
}

#[test]
fn a_plan_keeps_virtual_aliases_and_both_halves_of_a_split_instruction() {
    let (mut cpu, ram) = paged(&[0x90]);
    let pc = START as u64;
    let alias = pc + 0x200000;
    ram.0.borrow_mut().put(0x3008, &0x83u64.to_le_bytes());
    let a = ram.fetch(pc).unwrap().1;
    assert_eq!(a, ram.fetch(alias).unwrap().1);
    let seam = [ram.fetch(pc + 4095).unwrap().1, ram.fetch(pc + 4096).unwrap().1];
    let first = cpu.index.insert(pc, 0, &[a]).unwrap();
    let other = cpu.index.insert(alias, 0, &[a]).unwrap();
    let split = cpu.index.insert(pc + 4095, 0, &seam).unwrap();
    let mut checks = 0;
    let both = cpu.index.bind(&[first, other], &cpu.memory).unwrap();
    let crossing = cpu.index.bind(&[split], &cpu.memory).unwrap();
    ram.0.borrow_mut().put(0x300f, &[0x80]); // Only the alias becomes NX.
    assert!(!both.recheck(&cpu.index, &cpu.memory, &[first, other], true, false, &mut checks));
    assert!(crossing.recheck(&cpu.index, &cpu.memory, &[split], true, false, &mut checks));
    assert_eq!(checks, 4);
    ram.0.borrow_mut().put(START + 4096 + 3, &[1]);
    assert!(!crossing.recheck(&cpu.index, &cpu.memory, &[split], true, false, &mut checks));
    // An earlier matching run cannot mask a different version or offset.
    let stale = cpu.index.insert(pc, 0, &[crate::mem::index::ByteSource { mapping: a.mapping + 1, ..a }]).unwrap();
    let shifted = cpu.index.insert(pc + 1, 0, &[a]).unwrap();
    assert!(cpu.index.bind(&[first, stale], &cpu.memory).is_none());
    assert!(cpu.index.bind(&[first, shifted], &cpu.memory).is_none());
}

#[test]
fn scalar_ram_matches_byte_access_at_all_widths_and_page_edges() {
    let (mut cpu, ram) = paged(&[]);
    let value = 0x8976_4567_3210_abcd;
    for width in 0..=8 {
        for delta in 0..=10 {
            let at = 0x18000 - delta;
            cpu.memory.write(at, width, value, &mut cpu.index).unwrap();
            let mut out = [0; 8];
            ram.read(at, &mut out[..width]).unwrap();
            assert_eq!(&out[..width], &value.to_le_bytes()[..width]);
            assert_eq!(cpu.memory.read(at, width), Ok(u64::from_le_bytes(out)));
        }
    }
    assert_eq!(cpu.memory.read(0x1ff000, 8), Ok(0));
    assert_eq!(cpu.memory.read(0x200000, 0), Ok(0));
    assert_eq!(cpu.memory.read(0x1ffffd, 4).unwrap_err().address, 0x200000);
    assert_eq!(cpu.memory.write(0x1ffffd, 4, value, &mut cpu.index).unwrap_err().address, 0x200000);
    assert_eq!(cpu.memory.read(0x1ffffd, 3), Ok(0));
}

#[test]
fn a_decode_prefix_stops_at_the_page_boundary_and_counts_only_consumed_bytes() {
    use crate::exec::rules::{RuleStore, Work};
    let (_, ram) = paged(&[]);
    let mut rules = RuleStore::default();
    let mut work = Work::default();
    let m = Memory::external(Box::new(ram.clone()));
    let last = 0x1fffff;
    ram.0.borrow_mut().put(last, &[0x90]);
    let end = rules.resolve(&m, last as u64, &mut work).unwrap();
    assert_eq!((end.length, end.contiguous, work.fetched), (1, true, 1));
    ram.0.borrow_mut().put(last, &[0xb8]); // MOV needs four more bytes.
    let failed = rules.resolve(&m, last as u64, &mut work);
    assert!(matches!(failed, Err(crate::arch::x86::fetch::DecodeError::Fault(f)) if f.address == 0x200000));
    assert_eq!(work.fetched, 2);

    let bytes = [0xb8, 1, 2, 3, 4, 0xf4];
    for at in [START, START + 4094] {
        ram.0.borrow_mut().put(at, &bytes);
        let mut prefix = [0; 15];
        let (_, n) = ram.fetch_prefix(at as u64, &mut prefix).unwrap();
        assert_eq!(n, if at == START { 15 } else { 2 });
        let result = rules.resolve(&m, at as u64, &mut work).unwrap();
        assert_eq!((result.length, result.contiguous), (5, at == START));
        for i in 0..5 {
            assert_eq!(result.sources[i], ram.fetch((at + i) as u64).unwrap().1);
        }
    }
    assert_eq!(work.fetched, 12); // Only bytes actually consumed count.
}

#[test]
fn word_access_observes_remaps_in_both_directions_and_preserves_fault_order() {
    use crate::mem::READ;
    let (mut cpu, ram) = paged(&[]);
    let a = 0x211001;
    let value = 0x1234_5678_9abc_def0u64;
    // Map the second large page onto the first. A permission probe on
    // behalf of an update must leave both A and D clear on a write fault.
    ram.0.borrow_mut().put(0x3008, &0x81u64.to_le_bytes());
    let fault = cpu.memory.read_for_update(a, 8).unwrap_err();
    assert_eq!((fault.address, fault.access, fault.present), (a, WRITE, true));
    assert_eq!(ram.0.borrow().byte(0x3008), Some(0x81));
    assert_eq!(cpu.memory.read(a, 8).unwrap(), 0);
    assert_eq!(ram.0.borrow().byte(0x3008), Some(0xa1));
    assert!(cpu.memory.write(a, 8, value, &mut cpu.index).is_err());
    ram.write(0x3008, &0x83u64.to_le_bytes()).unwrap();
    cpu.memory.write(a, 8, value, &mut cpu.index).unwrap();
    assert_eq!(ram.0.borrow().byte(0x3008), Some(0xe3));
    assert_eq!(ram.read_word(0x11001, 8).unwrap(), value);
    ram.write(0x11001, &[42]).unwrap();
    assert_eq!(cpu.memory.read(a, 1).unwrap(), 42);
    // A store through the engine invalidates the owner's byte translation.
    cpu.memory.write(0x3008, 8, 0x200083, &mut cpu.index).unwrap();
    assert_eq!(ram.read_word(a, 8).unwrap(), 0);
    cpu.memory.write(a, 2, 17, &mut cpu.index).unwrap();
    assert_eq!(ram.0.borrow().byte(a), Some(17));
    ram.0.borrow_mut().set_user(true);
    assert_eq!(cpu.memory.read(a, 1).unwrap_err().access, READ);
    assert_eq!(cpu.memory.write(a, 1, 0, &mut cpu.index).unwrap_err().access, WRITE);
    assert_eq!(ram.0.borrow().byte(a), Some(17));
}

#[test]
fn a_cached_word_store_still_observes_new_code_and_split_page_faults() {
    let (mut cpu, ram) = paged(&[]);
    let pc = START as u64;
    let alias = pc + 0x200000;
    ram.0.borrow_mut().put(0x3008, &0x83u64.to_le_bytes());
    cpu.memory.write(alias, 1, 0x90, &mut cpu.index).unwrap();
    let (_, source) = ram.fetch(pc).unwrap();
    let epoch = cpu.memory.code_epoch();
    cpu.memory.write(alias, 1, 0xcc, &mut cpu.index).unwrap();
    assert_ne!(cpu.memory.code_epoch(), epoch);
    assert!(!ram.authorized(pc, source));
    let seam = 0x1ffffc;
    cpu.memory.write(seam, 8, 0x0102_0304_0506_0708, &mut cpu.index).unwrap();
    assert_eq!(cpu.memory.read(seam, 8).unwrap(), 0x0102_0304_0506_0708);
    ram.0.borrow_mut().put(0x3008, &0u64.to_le_bytes());
    let f = cpu.memory.write(seam, 8, 0, &mut cpu.index).unwrap_err();
    assert_eq!((f.address, f.access, f.present), (0x200000, WRITE, false));
    assert_eq!(cpu.memory.read(seam, 4).unwrap(), 0x0506_0708);
    assert_eq!(cpu.memory.read(seam, 8).unwrap_err().address, 0x200000);
}

#[test]
fn overlapping_starts_share_one_receipt_without_sharing_their_rule_or_extent() {
    use crate::{mem::index::SpanIndex, exec::rules::{RuleStore, Work}};
    let (mut cpu, ram) = paged(&[0xb8, 0x90, 0x90, 0x90, 0x90]);
    let mut rules = RuleStore::default();
    let mut index = SpanIndex::with_watches(1, false);
    let pc = START as u64;
    let mut handles = Vec::new();
    for offset in [2, 0, 4, 1, 3] {
        let at = pc + offset;
        let epoch = ram.epoch();
        let d = rules.resolve(&cpu.memory, at, &mut Work::default()).unwrap();
        let h = index.place(at, &d, epoch, &cpu.memory).unwrap();
        assert_eq!(index.get(h), Some(d.id));
        assert_eq!(index.pc(h), Some(at));
        let mut bytes = Vec::new();
        assert!(index.authorize(h, |a, s| {
            assert_eq!(ram.fetch(a).unwrap().1, s);
            bytes.push(a);
            true
        }));
        assert_eq!(bytes, (at..at + if offset == 0 { 5 } else { 1 }).collect::<Vec<_>>());
        handles.push(h);
    }
    assert_ne!(index.get(handles[0]), index.get(handles[1]));
    assert_eq!((index.live(), index.work().evictions), (1, 0));
    let deps = [handles.as_slice(), handles.as_slice()].concat();
    let proof = index.bind(&deps, &cpu.memory).unwrap();
    let mut checks = 0;
    assert!(proof.recheck(&index, &cpu.memory, &deps, true, true, &mut checks));
    assert_eq!(checks, 2); // One page and one generation, even with repeated, overlapping starts.
    ram.0.borrow_mut().put(0x3000, &0x83u64.to_le_bytes());
    let now = ram.epoch();
    assert!(handles.iter().all(|&h| !index.fetched(h, now, &cpu.memory)));
    assert!(index.publish(&deps, &cpu.memory, &proof));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0x83));
    assert!(index.refresh(handles[0], now, &mut cpu.memory).is_some());
    assert!(handles.iter().all(|&h| index.fetched(h, now, &cpu.memory)));
    assert_eq!(ram.0.borrow().byte(0x3000), Some(0xa3));

    // A write to the interior through the physical owner revokes the whole page.
    ram.0.borrow_mut().put(START + 3, &[0xcc]);
    assert!(!index.publish(&deps, &cpu.memory, &proof));
    assert_eq!(index.refresh(handles[4], ram.epoch(), &mut cpu.memory), None);
    assert!(handles.iter().all(|&h| index.get(h).is_none()));
    let d = rules.resolve(&cpu.memory, pc, &mut Work::default()).unwrap();
    let new = index.place(pc, &d, ram.epoch(), &cpu.memory).unwrap();
    assert_eq!(index.get(new), Some(d.id));
    assert_ne!(new, handles[1]);
    assert!(!proof.recheck(&index, &cpu.memory, &deps, false, true, &mut checks));
}

#[test]
fn a_page_cover_is_independent_of_grouping_and_keeps_aliases_and_seams() {
    use crate::{mem::index::SpanIndex, exec::rules::{RuleStore, Work}};
    let (cpu, ram) = paged(&[0x90; 8192]);
    ram.0.borrow_mut().put(0x3008, &0x83u64.to_le_bytes());
    ram.0.borrow_mut().put(START + 4095, &[0xb8]);
    let mut rules = RuleStore::default();
    let mut index = SpanIndex::with_watches(4, false);
    let pc = START as u64;
    let mut handles = Vec::new();
    for offset in [0, 4096, 0x200000, 4095, 15, 4100, 0x200080] {
        let at = pc + offset;
        let d = rules.resolve(&cpu.memory, at, &mut Work::default()).unwrap();
        handles.push(index.place(at, &d, ram.epoch(), &cpu.memory).unwrap());
    }
    assert_eq!((index.live(), index.work().evictions), (4, 0));
    for ids in [[0, 1, 2, 3, 4, 5, 6, 3], [4, 0, 1, 5, 2, 6, 3, 3], [3, 6, 5, 4, 3, 2, 1, 0]] {
        let deps = ids.map(|i| handles[i]);
        let proof = index.bind(&deps, &cpu.memory).unwrap();
        let mut checks = 0;
        assert!(proof.recheck(&index, &cpu.memory, &deps, true, true, &mut checks));
        assert_eq!(checks, 3 + 4); // Three translations, plus their slots and the seam.
    }
    let proof = index.permissions(&handles, &cpu.memory).unwrap();
    ram.0.borrow_mut().put(0x300f, &[0x80]);
    assert!(!index.publish(&handles, &cpu.memory, &proof));
    // The primary page and split instruction are still executable.
    assert!(index.bind(&handles[..2], &cpu.memory).is_some());
    assert!(index.bind(&handles[3..6], &cpu.memory).is_some());
    let d = rules.resolve(&cpu.memory, pc + 8192, &mut Work::default()).unwrap();
    index.place(pc + 8192, &d, ram.epoch(), &cpu.memory).unwrap();
    assert_eq!(index.work().evictions, 1);
    assert_eq!(index.get(handles[0]), None);
    assert_eq!(index.get(handles[4]), None);
    assert_eq!(index.get(handles[6]), index.get(handles[2]));
    assert!(index.get(handles[2]).is_some());
}

#[test]
fn a_checked_slice_matches_single_steps_at_every_cut() {
    let mut code = vec![
        0xf9,                         // stc
        0x88, 0xe3,                   // mov bl, ah
        0x0f, 0xcb,                   // bswap ebx
        0x48, 0x8d, 0x15, 9, 0, 0, 0, // lea rdx, [rip + 9]
        0x11, 0xd8,                   // adc eax, ebx
        0x89, 0x07,                   // mov [rdi], eax
        0x01, 0x17,                   // add [rdi], edx
        0x33, 0x07,                   // xor eax, [rdi]
        0xd1, 0xc0,                   // rol eax, 1
        0xff, 0xc9,                   // dec ecx
        0x75, 0,                      // jnz head
    ];
    *code.last_mut().unwrap() = (-(code.len() as i8)) as u8;
    let setup = || {
        let (mut e, _) = paged(&code);
        e.cpu.registers[0] = 0xfedc_ba98;
        e.cpu.registers[1] = 13;
        e.cpu.registers[7] = 0x18000;
        e
    };
    let state = |e: &Engine| {
        (e.cpu.clone(), e.read_memory(0x18000, 4), e.work.units, e.work.retired)
    };
    let mut reference = setup();
    let total = 13 * 11;
    let mut states = vec![state(&reference)];
    for _ in 0..total {
        assert_eq!(reference.run(1, &mut NoProcessIo), Stop::Budget);
        states.push(state(&reference));
    }
    assert_eq!(reference.cpu.pc, START as u64 + code.len() as u64);
    for cut in 0..=total {
        let mut e = setup();
        for count in [cut, total - cut] {
            assert_eq!(e.run(count, &mut NoProcessIo), Stop::Budget);
            assert_eq!(state(&e), states[e.work.units as usize], "cut {cut}");
        }
        assert!(e.region_work().followed > 0);
    }
}

#[test]
fn an_alias_write_rebinds_a_previously_local_action() {
    // Change ADD to SUB, then change a register input into a memory input.
    let (mut e, ram) = paged(&[0x03, 0xc3, 0xeb, 0xfc]);
    ram.write(0x3008, &0x83u64.to_le_bytes()).unwrap();
    e.cpu.registers[0] = 0;
    e.cpu.registers[3] = 3;
    e.cpu.registers[7] = 0x18000;
    e.write_memory(0x18000, 4, 7).unwrap();
    assert_eq!(e.run(16, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 24);
    let alias = 0x200000 + START as u64;
    for (bytes, expected) in [([0x2b, 0xc3], 21), ([0x2b, 0x07], 14), ([0x03, 0xc3], 17)] {
        ram.write(alias, &bytes).unwrap();
        assert_eq!(e.run(2, &mut NoProcessIo), Stop::Budget);
        assert_eq!(e.cpu.pc, START as u64);
        assert_eq!(e.cpu.registers[0], expected);
    }
    assert_eq!((e.work.units, e.work.retired), (22, 22));
}

#[test]
fn execution_grants_follow_the_root_and_privilege_until_a_watched_write() {
    let (_, ram) = paged(&[0x90]);
    let pc = START as u64;
    let (_, source) = ram.fetch(pc).unwrap();
    let initial = ram.epoch();
    ram.0.borrow_mut().invalidate_address(0x90000);
    assert_eq!(ram.epoch(), initial);
    ram.0.borrow_mut().set_user(true);
    assert!(!ram.authorized(pc, source));
    ram.0.borrow_mut().set_user(false);
    assert_eq!(ram.epoch(), initial);

    ram.0.borrow_mut().reload_root(0x4000);
    assert!(!ram.authorized(pc, source));
    ram.0.borrow_mut().reload_root(0x1000);
    assert_eq!(ram.epoch(), initial);
    assert!(ram.authorized(pc, source));
    ram.0.borrow_mut().reload_root(0x4000);
    ram.0.borrow_mut().put(0x3000, &0x200083u64.to_le_bytes());
    ram.0.borrow_mut().reload_root(0x1000);
    assert_ne!(ram.epoch(), initial);
    assert!(!ram.authorized(pc, source));
    let newer = ram.epoch();
    ram.0.borrow_mut().reload_root(0x5000);
    assert_ne!(ram.epoch(), newer);
    assert!(!ram.authorized(pc, source));
}

#[test]
fn upper_half_proofs_survive_roots_that_share_the_kernel_half() {
    let (_, ram) = paged(&[0x90]);
    let upper = || ram.0.borrow().code_epoch.upper();
    let before = upper();
    // Three roots with the same (empty) upper half: only the lower
    // generation moves when a third root replaces the reversible pair.
    ram.0.borrow_mut().reload_root(0x4000);
    ram.0.borrow_mut().reload_root(0x1000);
    let lower = ram.epoch();
    ram.0.borrow_mut().reload_root(0x5000);
    assert_ne!(ram.epoch(), lower);
    assert_eq!(upper(), before);
    // A root whose upper half differs expires upper-half proofs.
    ram.0.borrow_mut().put(0x6000 + 4088, &0x2003u64.to_le_bytes());
    ram.0.borrow_mut().reload_root(0x6000);
    assert_ne!(upper(), before);
}

#[test]
fn rewriting_a_walked_entry_with_its_value_keeps_every_proof() {
    let (_, ram) = paged(&[0x90]);
    let pc = START as u64;
    let (_, source) = ram.fetch(pc).unwrap();
    let initial = ram.epoch();
    // The walk has set the accessed bit; store exactly what is there.
    let entry: [u8; 8] = std::array::from_fn(|i| ram.0.borrow().byte(0x1000 + i as u64).unwrap());
    ram.0.borrow_mut().put(0x1000, &entry);
    assert_eq!(ram.epoch(), initial);
    assert!(ram.authorized(pc, source));
    ram.0.borrow_mut().put(0x1000, &0x2007u64.to_le_bytes());
    assert_ne!(ram.epoch(), initial);
}

#[test]
fn a_rollback_keeps_exactly_the_kernel_proofs_whose_walk_is_unchanged() {
    use crate::mem::ExternalMemory;
    let high = 0xffff_ff80_0000_0000 | START as u64;
    type Change = fn(&mut super::memory::Space);
    let nothing: Change = |_| {};
    let cases: [(&str, bool, Change); 8] = [
        ("nothing", true, nothing),
        ("another process and its data", true, |s| {
            // The fetch below has set the accessed bit.
            s.put(0x4000 + 4088, &0x2023u64.to_le_bytes());
            s.put(0x208000, &[7]);
            s.reload_root(0x4000);
        }),
        ("a page table entry, put back by the rollback", false, |s| s.put(0x3000, &0x200083u64.to_le_bytes())),
        ("the active upper half", false, |s| s.put(0x1000 + 4088, &0x9003u64.to_le_bytes())),
        ("a root with another upper half", false, |s| {
            s.put(0x4000 + 4088, &0x9003u64.to_le_bytes());
            s.reload_root(0x4000);
        }),
        ("translated code", false, |s| s.put(START, &[0xf4])),
        ("cr4", false, |s| s.cr[4] ^= 0x80),
        ("cr0", false, |s| s.cr[0] ^= 0x10000),
    ];
    for (name, keeps, change) in cases {
        let (cpu, ram) = paged(&[0x90; 4]);
        ram.0.borrow_mut().put(0x1000 + 4088, &0x2003u64.to_le_bytes());
        let source = ram.fetch(high).unwrap().1;
        ram.0.borrow_mut().pages.mark_code(START / 4096, 0, 4);
        let saved = {
            let mut s = ram.0.borrow_mut();
            s.pages.checkpoint();
            s.control.clone()
        };
        let (upper, lower) = (cpu.memory.fetch_epoch(high), cpu.memory.fetch_epoch(START as u64));
        change(&mut ram.0.borrow_mut());
        ram.0.borrow_mut().roll_back(&saved);
        assert_eq!(cpu.memory.fetch_epoch(high) == upper, keeps, "{name}");
        assert_ne!(cpu.memory.fetch_epoch(START as u64), lower, "{name}");
        // Page tables are restored to what was proved. Restored code is
        // a new version of its frame.
        assert_eq!(ram.authorized(high, source), name != "translated code", "{name}");
        // A kept proof is still watched after the rollback.
        let kept = cpu.memory.fetch_epoch(high);
        ram.0.borrow_mut().put(0x3000, &0x200083u64.to_le_bytes());
        assert_ne!(cpu.memory.fetch_epoch(high), kept, "{name}");
    }
}

#[test]
fn a_kernel_fetch_outlives_a_new_process_but_not_a_change_of_privilege() {
    let (cpu, ram) = paged(&[0x90; 8]);
    let high = 0xffff_ff80_0000_0000 | START as u64;
    for root in [0x1000, 0x4000, 0x5000] {
        ram.0.borrow_mut().put(root + 4088, &0x2023u64.to_le_bytes());
    }
    let _ = ram.fetch(high).unwrap();
    let epoch = |pc| cpu.memory.fetch_epoch(pc);
    let (kernel, user, wrapping) = (epoch(high), epoch(START as u64), epoch(u64::MAX - 14));
    for root in [0x4000, 0x5000] { ram.0.borrow_mut().reload_root(root); }
    assert_eq!(epoch(high), kernel);
    assert_eq!(epoch(u64::MAX - 15), kernel);
    assert_ne!(epoch(START as u64), user);
    // Up to 15 bytes from here reach address 0.
    assert_ne!(epoch(u64::MAX - 14), wrapping);
    ram.0.borrow_mut().set_user(true);
    assert_ne!(epoch(high), kernel);
    ram.0.borrow_mut().set_user(false);
    assert_eq!(epoch(high), kernel);
    ram.0.borrow_mut().put(0x3000, &0x200083u64.to_le_bytes());
    assert_ne!(epoch(high), kernel);
}

#[test]
fn an_inactive_top_level_table_cannot_expire_upper_half_code() {
    let (_, ram) = paged(&[0x90]);
    // Walk an upper-half address for execution through root 0x1000, then
    // leave that root: its entries keep their watches.
    ram.0.borrow_mut().put(0x1000 + 4088, &0x2003u64.to_le_bytes());
    ram.0.borrow_mut().put(0x4000 + 4088, &0x2003u64.to_le_bytes());
    let _ = ram.fetch(0xffff_ff80_0000_0000 | START as u64);
    ram.0.borrow_mut().reload_root(0x4000);
    let upper = ram.0.borrow().code_epoch.upper();
    ram.0.borrow_mut().put(0x1000 + 4088, &0x9003u64.to_le_bytes());
    assert_eq!(ram.0.borrow().code_epoch.upper(), upper);
    // The same write to the active root does expire them.
    let _ = ram.fetch(0xffff_ff80_0000_0000 | START as u64);
    ram.0.borrow_mut().put(0x4000 + 4088, &0x9003u64.to_le_bytes());
    let changed = ram.0.borrow().code_epoch.upper();
    assert_ne!(changed, upper);
    // Root 0x5000 still holds the half that the old generation described.
    ram.0.borrow_mut().put(0x5000 + 4088, &0x2003u64.to_le_bytes());
    ram.0.borrow_mut().reload_root(0x5000);
    assert_ne!(ram.0.borrow().code_epoch.upper(), changed);
}

#[test]
fn another_roots_kernel_half_neither_stops_a_copy_nor_expires_anything() {
    use crate::mem::{Progress, Transfer};
    let (_, ram) = paged(&[0x90]);
    // Execute through root 0x1000, then switch to 0x4000 with the same
    // halves. Entry 511 of 0x1000 keeps its top-level execute watch.
    for root in [0x1000, 0x4000] {
        ram.0.borrow_mut().put(root, &0x2003u64.to_le_bytes());
        ram.0.borrow_mut().put(root + 4088, &0x2003u64.to_le_bytes());
    }
    let _ = ram.fetch(0xffff_ff80_0000_0000 | START as u64);
    ram.0.borrow_mut().reload_root(0x4000);
    ram.read_word(0x4ff0, 8).unwrap();
    ram.write(0x1ff0, &[0; 8]).unwrap();
    let clock = &ram.0.borrow().code_epoch.clone();
    let (lower, upper, epoch) = (clock.get(), clock.upper(), ram.epoch());
    // Copying the active kernel half over it runs past the watched entry.
    let copy = Transfer::new(Some(0x4ff0), Some(0x1ff0), 8, false, 2);
    assert_eq!(ram.transfer(copy), Some(Progress { count: 2, last: 0x2003, ..Progress::default() }));
    // Neither does a different value expire a proof or a translation.
    ram.write(0x1ff8, &0x9003u64.to_le_bytes()).unwrap();
    assert_eq!((clock.get(), clock.upper(), ram.epoch()), (lower, upper, epoch));
    // The next load of that root compares its half and expires the code.
    ram.0.borrow_mut().reload_root(0x1000);
    assert_ne!(clock.upper(), upper);
}

#[test]
fn a_former_top_level_entry_walked_below_the_active_root_still_expires_code() {
    let (_, ram) = paged(&[0x90]);
    ram.0.borrow_mut().put(0x1000 + 4088, &0x2003u64.to_le_bytes());
    let _ = ram.fetch(0xffff_ff80_0000_0000 | START as u64);
    // Root 0x4000 uses the former root as its upper directory pointer
    // table, so the same entry 511 is now read one level down.
    ram.0.borrow_mut().put(0x4000, &0x2003u64.to_le_bytes());
    ram.0.borrow_mut().put(0x4000 + 4088, &0x1003u64.to_le_bytes());
    ram.0.borrow_mut().reload_root(0x4000);
    let _ = ram.fetch(0xffff_ffff_c000_0000);
    let upper = ram.0.borrow().code_epoch.upper();
    ram.0.borrow_mut().put(0x1000 + 4088, &0x9003u64.to_le_bytes());
    assert_ne!(ram.0.borrow().code_epoch.upper(), upper);
}

#[test]
fn joined_branches_recheck_direction_and_stop_at_every_budget() {
    // test eax,eax / jz second / mov ebx,1 / jmp end / mov ebx,2 / jmp start
    let code = [0x85,0xc0, 0x74,7, 0xbb,1,0,0,0, 0xeb,5, 0xbb,2,0,0,0, 0xeb,0xee];
    for first in [0, 1] {
        let (mut fast, ram) = paged(&code);
        let (mut one, reference) = paged(&code);
        for i in 0..60 {
            if i == 35 {
                for memory in [&ram, &reference] {
                    memory.0.borrow_mut().put(START + 12, &[9]);
                }
            }
            let value = if i < 10 { first } else { i & 1 };
            fast.cpu.registers[0] = value;
            one.cpu.registers[0] = value;
            let budget = (i % 13 + 1) as u32;
            assert_eq!(fast.run(budget, &mut NoProcessIo), Stop::Budget);
            for _ in 0..budget {
                assert_eq!(one.run(1, &mut NoProcessIo), Stop::Budget);
            }
            assert_eq!(fast.cpu.pc, one.cpu.pc);
            assert_eq!(fast.cpu.registers, one.cpu.registers);
            assert_eq!(fast.cpu.flags, one.cpu.flags);
            assert_eq!(fast.work.retired, one.work.retired);
            assert_eq!(fast.work.units, one.work.units);
        }
    }
}

#[test]
fn one_return_pays_the_long_and_short_arms_in_guest_order() {
    for branch in [0x72, 0x74, 0x75] {
        check_paid_arms(branch);
    }
}

fn check_paid_arms(branch: u8) {
    use crate::jit::region::{Exit, ExitKind, Operation, Plan, Target::{Inside, Outside}};
    use crate::exec::rules::{Work, decode_for_entry};
    use crate::exec::stream::Lap;
    // ADD, ADD, CMP, JB join, ADD, ADD, DEC, JNZ head.
    let mut bytes = [
        0x4d,0x01,0xd0, 0x49,0x83,0xc6,1, 0x4d,0x39,0xf0, 0x72,8,
        0x49,0x83,0xc1,7, 0x49,0x83,0xc5,11, 0x48,0xff,0xc9, 0x75,0xe7,
    ];
    if branch != 0x72 {
        bytes[7..12].copy_from_slice(&[0x4d, 0x85, 0xc0, branch, 8]); // TEST r8,r8 and JE/JNE
    }
    let (mut engine, _) = paged(&bytes);
    let entry = START as u64;
    let end = entry + bytes.len() as u64;
    let exit = Outside(Exit { pc: end, kind: ExitKind::Cold });
    // Breadth-first order puts the latch before one of its producers.
    let operations = [(0,1), (3,2), (7,3), (10,4), (20,6), (12,7), (23,0), (16,4)]
        .into_iter().map(|(at, to)| {
            let pc = entry + at;
            let rule = decode_for_entry(&engine.memory, pc, &mut Work::default()).unwrap().rule;
            Operation { pc, rule, taken: Inside(to), fallthrough: if at == 10 { Inside(5) } else { exit } }
        }).collect();
    let mut plan = Plan { entry, operations, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
    let lap = Lap::at(&plan, 6).unwrap();
    engine.cpu.pc = entry;
    engine.cpu.registers = [0; 16];
    engine.cpu.registers[10] = 1 << 63;
    engine.cpu.registers[14] = 1;
    engine.cpu.registers[1] = 6;
    let start = engine.cpu.clone();
    for paid in 1..=42 {
        let last = engine.cpu.pc;
        assert_eq!(engine.run(1, &mut NoProcessIo), Stop::Budget);
        let mut cpu = start.clone();
        let cut = lap.apply(&plan, 6, &mut cpu, &mut engine.memory, &mut engine.index, false, paid, 0);
        assert_eq!(cut, Some((paid, last, engine.cpu.pc)));
        assert_eq!(cpu.registers, engine.cpu.registers);
        assert_eq!(cpu.flags, engine.cpu.flags);
    }
    let mut cpu = start.clone();
    let n = 1 << 24;
    cpu.registers[1] = n;
    assert_eq!(lap.apply(&plan, 6, &mut cpu, &mut engine.memory, &mut engine.index, false, u32::MAX, 0),
        Some(((7 * n) as u32, entry + 23, end)));
    assert_eq!((cpu.registers[1], cpu.registers[9], cpu.registers[13]), (0, 7*n/2, 11*n/2));
    // Without the long arm the lap leaves at its entry, and every paid
    // prefix agrees with the interpreter.
    plan.operations[3].fallthrough = exit;
    let lap = Lap::at(&plan, 6).unwrap();
    for budget in 1..=42 {
        let mut cpu = start.clone();
        let Some((paid, _, next)) = lap.apply(&plan, 6, &mut cpu, &mut engine.memory, &mut engine.index, false, budget, 0)
            else { continue };
        let mut expected = paged(&bytes).0;
        expected.cpu = start.clone();
        for _ in 0..paid { assert_eq!(expected.run(1, &mut NoProcessIo), Stop::Budget); }
        assert_eq!((cpu.registers, next), (expected.cpu.registers, expected.cpu.pc), "budget {budget}");
    }
}


#[test]
fn projected_and_disjoint_words_recover_the_last_lap_and_every_partial_grant() {
    use crate::jit::region::{Exit, ExitKind, Operation, Plan, Target::{Inside, Outside}};
    use crate::exec::rules::{Work, decode_for_entry};
    use crate::exec::stream::Lap;
    for op in [0xf0, 0xe0, 0xd0] { // XOR, AND, ADC
        // XOR/ADC with an independent register, or ADD followed by AND
        // to project the same coordinate before each return.
        let bytes = [
            0x49, 0x83, 0xc1, 3, 0x49, 0x83, op, 7,
            0x48, 0xff, 0xc9, 0x75, 0xf3,
        ];
        let mut bytes = bytes;
        if op == 0xe0 { bytes[2] = 0xc0; }
        if op == 0xd0 { bytes[0..4].copy_from_slice(&[0x4d, 0x8d, 0x49, 3]); }
        let (mut e, _) = paged(&bytes);
        let entry = START as u64;
        let end = entry + bytes.len() as u64;
        let exit = Outside(Exit { pc: end, kind: ExitKind::Cold });
        let operations = [0, 4, 8, 11].into_iter().enumerate().map(|(i, offset)| {
            let pc = entry + offset;
            let rule = decode_for_entry(&e.memory, pc, &mut Work::default()).unwrap().rule;
            Operation {pc, rule, taken: Inside(((i + 1) % 4) as u32), fallthrough: exit}
        }).collect();
        let plan = Plan {entry, operations, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false};
        let lap = Lap::at(&plan, 3).unwrap();
        e.cpu.pc = entry;
        e.cpu.registers = [0;16];
        e.cpu.registers[0] = u64::MAX - 2;
        e.cpu.flags |= crate::arch::x86::CF;
        e.cpu.registers[1] = 13;
        let start = e.cpu.clone();
        for budget in 1..=52 {
            let last = e.cpu.pc;
            assert_eq!(e.run(1,&mut NoProcessIo), Stop::Budget);
            let mut cpu = start.clone();
            let got = lap.apply(&plan, 3, &mut cpu, &mut e.memory, &mut e.index, false,budget,0);
            assert_eq!(got, Some((budget, last, e.cpu.pc)), "op {op:x} budget {budget}");
            assert_eq!(cpu.registers, e.cpu.registers, "op {op:x} budget {budget}");
            assert_eq!(cpu.flags, e.cpu.flags, "op {op:x} budget {budget}");
        }
        let mut cpu = start;
        cpu.registers[1] = 1 << 28;
        assert_eq!(lap.apply(&plan, 3, &mut cpu, &mut e.memory, &mut e.index, false,u32::MAX,0),
            Some((1 << 30, entry+11, end)));
    }
}

#[test]
fn a_frozen_stream_rechecks_live_origins_and_fill_words_before_any_effect() {
    use crate::jit::region::{Operation, Plan, Target::Inside};
    use crate::exec::rules::{Work, decode_for_entry};
    use crate::exec::stream::Lap;
    let check = |bytes: &[u8], fill: bool| {
        let (mut e, _) = paged(bytes);
        let entry = START as u64;
        let end = entry + bytes.len() as u64;
        let mut pc = entry;
        let mut ops = Vec::new();
        while pc < end {
            let rule = decode_for_entry(&e.memory, pc, &mut Work::default()).unwrap().rule;
            let next = pc + u64::from(rule.length);
            let taken = Inside(if next == end { 0 } else { ops.len() as u32 + 1 });
            ops.push(Operation { pc, rule, taken, fallthrough: taken });
            pc = next;
        }
        // Arrange the plan in reverse order to exercise the cut ordinals.
        ops.reverse();
        let cost = ops.len() as u32;
        for op in &mut ops {
            let Inside(i) = op.taken else { unreachable!() };
            op.taken = Inside(cost - 1 - i);
        }
        let plan = Plan { entry, operations: ops, dependencies: vec![], handoffs: 0, fanout: Vec::new(), tree: false };
        let frozen = Lap::at(&plan, 0).unwrap();
        for (round, valid) in [true, false, true].into_iter().enumerate() {
            let source = 0x12000 + 32 * round as u64;
            let dest = 0x13000 + 64 * round as u64;
            let seed = 0x1234_5678_aabb_ccdd + round as u64;
            // A generated stream borrows only translations already
            // committed by the first ordinary lap.
            e.write_memory(source, 8, seed).unwrap();
            e.write_memory(dest, 8, 0).unwrap();
            assert_eq!(e.read_memory(source, 8).unwrap(), seed);
            e.cpu.pc = entry;
            e.cpu.registers[0] = seed;
            e.cpu.registers[1] = 2;
            e.cpu.registers[2] = dest;
            e.cpu.registers[3] = seed + u64::from(!valid);
            e.cpu.registers[6] = source;
            e.cpu.registers[7] = if fill { dest } else { source + 1 + u64::from(!valid) };
            let before = e.cpu.clone();
            let result = frozen.apply(&plan, 0, &mut e.cpu, &mut e.memory, &mut e.index, false, 2 * cost, 0);
            if valid {
                assert_eq!(result, Some((2 * cost, plan.operations[0].pc, end)));
                assert_eq!(e.read_memory(dest, 8).unwrap(), if fill { seed } else { seed & 0xffff_ffff });
                if fill { assert_eq!(e.read_memory(dest + 24, 8).unwrap(), seed); }
            } else {
                assert!(result.is_none());
                assert_eq!(e.cpu.registers, before.registers);
                assert_eq!(e.cpu.flags, before.flags);
                assert_eq!(e.read_memory(dest, 8).unwrap(), 0);
            }
        }
    };
    // Two independent source bases must be adjacent on every invocation.
    check(&[0x8a,0x06, 0x8a,0x1f, 0x88,0x02, 0x88,0x5a,1, 0x48,0x8d,0x76,2,
        0x48,0x8d,0x7f,2, 0x48,0x8d,0x52,2, 0xff,0xc9, 0x75,0xe7], false);
    // Two independent fill registers must still agree over the full word.
    check(&[0x48,0x89,0x07, 0x48,0x89,0x5f,8, 0x48,0x8d,0x7f,16, 0xff,0xc9, 0x75,0xf1], true);
}

#[test]
fn batch_translation_excludes_rom_writes_and_never_aliases_the_holes() {
    use crate::mem::{PAGE, READ};
    let bytes = 4 * MIB;
    let ram = Ram::new(bytes + 5 * PAGE);
    let mut s = ram.0.borrow_mut();
    s.batch = Some((bytes, PAGE));
    s.put(bytes, &[0x90]);
    assert_eq!(s.translate(ROOT as u64, EXECUTE, true).unwrap(), bytes);
    assert_eq!(s.translate(ROOT as u64, READ, true).unwrap(), bytes);
    assert!(s.translate(ROOT as u64, WRITE, true).is_err());
    for addr in [bytes, ROOT - 1, ROOT + PAGE, IO - 1, IO + 4 * PAGE] {
        assert!(s.translate(addr as u64, READ, true).is_err());
    }
    assert_eq!(s.translate(IO as u64, WRITE, true).unwrap(), bytes + PAGE);
}

#[test]
fn rollback_restores_guest_page_walk_accessed_and_dirty_bits() {
    let (_, ram) = paged(&[0x90]);
    let mut s = ram.0.borrow_mut();
    s.pages.checkpoint();
    assert_eq!(s.translate(START as u64, WRITE, true).unwrap(), START);
    assert_eq!(s.byte(0x1000), Some(0x23));
    assert_eq!(s.byte(0x3000), Some(0xe3));
    assert_eq!(s.pages.rollback().0, 3);
    s.invalidate();
    assert_eq!(s.byte(0x1000), Some(3));
    assert_eq!(s.byte(0x3000), Some(0x83));
    assert_eq!(s.cached_page(START as u64, WRITE), None);
}

#[test]
fn floating_stack_survives_a_task_switch_and_reports_the_remainder() {
    let (mut cpu, _) = paged(&[
        0xdd,0x07,            // fld [rdi]
        0xdd,0x47,8,          // fld [rdi+8]
        0x0f,0xae,0x06,       // fxsave [rsi]
        0xdb,0xe3,            // fninit
        0x0f,0xae,0x0e,       // fxrstor [rsi]
        0xd9,0xf8,0xdf,0xe0,  // fprem, fnstsw ax
        0xdd,0xd9,            // fstp st(1)
        0xdd,0x5f,16,         // fstp [rdi+16]
    ]);
    cpu.cpu.registers[7] = 0x12000;
    cpu.cpu.registers[6] = 0x13000;
    cpu.write_memory(0x12000, 8, 5.0f64.to_bits()).unwrap();
    cpu.write_memory(0x12008, 8, 17.5f64.to_bits()).unwrap();
    assert_eq!(cpu.run(9, &mut NoProcessIo), Stop::Budget);
    assert_eq!(cpu.read_memory(0x12010, 8), Ok(2.5f64.to_bits()));
    assert_eq!(cpu.cpu.registers[0] & 0x4700, 0x4200);
    assert_eq!(cpu.cpu.fpu.tags, 0);
}

#[test]
fn large_leaf_reuse_obeys_ad_user_and_page_table_changes() {
    let (_, ram) = paged(&[0x90]);
    let mut s = ram.0.borrow_mut();
    s.translate(0x10000, crate::mem::READ, true).unwrap();
    assert_eq!(s.byte(0x3000), Some(0xa3));
    s.translate(0x14000, WRITE, true).unwrap();
    assert_eq!(s.byte(0x3000), Some(0xe3));
    s.set_user(true);
    assert!(s.translate(0x15000, crate::mem::READ, true).is_err());
    s.set_user(false);
    // Redirect an entire PMD. The next address was never in the small TLB.
    s.put(0x3000, &0x200081u64.to_le_bytes());
    assert_eq!(s.translate(0x16000, crate::mem::READ, true), Ok(0x216000));
    assert!(s.translate(0x17000, WRITE, true).is_err());
    assert_eq!(s.translate(0x10000, crate::mem::READ, true), Ok(0x210000));
}

#[test]
fn translations_follow_each_root_and_keep_a_shared_upper_half() {
    use crate::mem::READ;
    const HIGH: u64 = 0xffff_ff80_0000_1000;
    let (_, ram) = paged(&[0x90]);
    let mut s = ram.0.borrow_mut();
    // Root 0x4000 shares the upper half of root 0x1000 and maps its lower
    // half elsewhere: PDPT 0x6000 -> PD 0x7000 -> 2 MiB at 0x200000.
    // Shared entries are already accessed, as after each root's first walk.
    for (a, v) in [(0x1000 + 4088, 0x2023u64), (0x4000 + 4088, 0x2023), (0x4000, 0x6003),
                   (0x6000, 0x7003), (0x7000, 0x200083), (0x8000, 0x6003), (0x8000 + 4088, 0x6003)] {
        s.put(a, &v.to_le_bytes());
    }
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x1000);
    assert_eq!(s.translate(0x1000, READ, true).unwrap(), 0x1000);
    s.reload_root(0x4000);
    // The kernel half survives without a walk; the user half does not.
    assert_eq!(s.cached_page(HIGH, READ), Some(1));
    assert_eq!(s.cached_page(0x1000, READ), None);
    assert_eq!(s.translate(0x1000, READ, true).unwrap(), 0x201000);
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x1000);
    // A write to the inactive root's upper half is seen at the next load.
    s.put(0x1000 + 4088, &0x6003u64.to_le_bytes());
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x1000);
    s.reload_root(0x1000);
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x201000);
    // A root with a different upper half retires every translation.
    s.put(0x1000 + 4088, &0x2003u64.to_le_bytes());
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x1000);
    s.reload_root(0x8000);
    assert_eq!(s.cached_page(HIGH, READ), None);
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x201000);
    // A write to an entry the active root walked for the upper half.
    s.reload_root(0x1000);
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x1000);
    s.put(0x3000, &0x200083u64.to_le_bytes());
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x201000);
    // A kept half was walked through the other root. A write to the
    // active root's copy of the same entry retires it as well.
    s.reload_root(0x4000);
    s.reload_root(0x1000);
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x201000);
    s.reload_root(0x4000);
    s.put(0x3000, &0x83u64.to_le_bytes());
    s.put(0x1000 + 4088, &0x2023u64.to_le_bytes());
    s.reload_root(0x1000);
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x1000);
    s.reload_root(0x4000);
    assert_eq!(s.cached_page(HIGH, READ), Some(1));
    s.put(0x4000 + 4088, &0x6023u64.to_le_bytes());
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x201000);
    s.reload_root(0x1000);
    s.put(0x3000, &0x200083u64.to_le_bytes());
    assert_eq!(s.translate(HIGH, READ, true).unwrap(), 0x201000);
    // Reloading the same root keeps the coherent cache whole.
    s.reload_root(0x1000);
    assert_eq!(s.cached_page(HIGH, READ), Some(0x201));
}

#[test]
fn sti_keeps_the_grant_when_nothing_can_arrive_before_its_end() {
    let (mut cpu, _) = paged(&[0x90]);
    let board = cpu.board_mut().unwrap();
    board.inhibit_until = 11;
    assert!(board.check_unmask(10, 1_000));
}

#[test]
fn an_unmapped_placement_survives_until_its_address_maps_other_bytes() {
    use crate::{mem::index::SpanIndex, exec::rules::{RuleStore, Work}};
    let (mut cpu, ram) = paged(&[0x90, 0x90]);
    let mut index = SpanIndex::with_watches(4, false);
    let mut rules = RuleStore::default();
    let pc = START as u64;
    let d = rules.resolve(&cpu.memory, pc, &mut Work::default()).unwrap();
    let h = index.place(pc, &d, ram.epoch(), &cpu.memory).unwrap();
    let map = |entry: u64| {
        ram.0.borrow_mut().put(0x3000, &entry.to_le_bytes());
        ram.0.borrow_mut().invalidate();
    };
    // Unmapped: nothing can execute there, so the bytes are kept.
    map(0);
    assert_eq!(index.refresh(h, ram.epoch(), &mut cpu.memory), None);
    assert_eq!(index.get(h), Some(d.id));
    // The same frame mapped again is the same instruction.
    map(0x83);
    assert_eq!(index.refresh(h, ram.epoch(), &mut cpu.memory), Some(d.id));
    // Other bytes at the address retire it.
    map(0x200083);
    assert_eq!(index.refresh(h, ram.epoch(), &mut cpu.memory), None);
    assert_eq!(index.get(h), None);
}

#[test]
fn an_unmapped_compiled_entry_keeps_its_binding_for_the_same_bytes() {
    use crate::{
        mem::index::SpanIndex,
        exec::{blocks::Code, rules::{Rule, RuleStore, Work}},
        jit::region::{Exit, ExitKind, Operation, Plan, Target},
        arch::x86::decode::Instruction,
    };
    let (cpu, ram) = paged(&[0x90]);
    let mut index = SpanIndex::with_watches(4, false);
    let mut rules = RuleStore::default();
    let pc = START as u64;
    let d = rules.resolve(&cpu.memory, pc, &mut Work::default()).unwrap();
    let h = index.place(pc, &d, ram.epoch(), &cpu.memory).unwrap();
    let exit = Target::Outside(Exit { pc: pc + 1, kind: ExitKind::Cold });
    let plan = Plan {
        entry: pc,
        operations: vec![Operation { pc, rule: Rule::new(Instruction::Nop, 1), taken: exit, fallthrough: exit }],
        dependencies: vec![h],
        handoffs: 0, fanout: Vec::new(), tree: false,
    };
    let mut code = Code::new(pc, 4096);
    assert!(code.prepare(plan));
    assert!(code.bind(code.request(), 5, &mut index, &cpu.memory, false));
    let map = |entry: u64| {
        ram.0.borrow_mut().put(0x3000, &entry.to_le_bytes());
        ram.0.borrow_mut().invalidate();
    };
    map(0);
    assert!(!code.ready(pc, &index, &cpu.memory));
    assert_eq!(code.released(), None);
    map(0x83);
    assert!(code.ready(pc, &index, &cpu.memory));
    map(0x200083);
    assert!(!code.ready(pc, &index, &cpu.memory));
    assert_eq!(code.released(), Some(5));
}

#[test]
fn a_grant_outlives_system_instructions_exactly_as_single_steps_do() {
    use crate::arch::x86::decode::Width::Byte;
    // CLI, RDTSC, ADD RBX,RAX, SWAPGS, STI, NOP, INC RCX, JMP to CLI.
    const LOOP: [u8; 16] = [0xfa, 0x0f, 0x31, 0x48, 1, 0xc3, 0x0f, 1, 0xf8, 0xfb, 0x90, 0x48, 0xff, 0xc1, 0xeb, 0xf0];
    // INC R8, acknowledge IRQ0, IRETQ.
    const HANDLER: [u8; 9] = [0x49, 0xff, 0xc0, 0xb0, 0x20, 0xe6, 0x20, 0x48, 0xcf];
    // Each lead moves the timer edge to another instruction of the loop.
    for lead in 0..8 {
        let engine = || {
            let mut code = vec![0x90; lead];
            code.extend(LOOP);
            let (mut e, ram) = paged(&code);
            let handler = install_gate(&mut e, &ram, 32);
            ram.0.borrow_mut().put(handler as usize, &HANDLER);
            e.cpu.gs_base = 1;
            e.cpu.kernel_gs = 2;
            let b = e.board_mut().unwrap();
            for (port, value) in
                [(0x20, 0x11), (0x21, 32), (0x21, 4), (0x21, 1), (0x21, 254), (0x43, 0x30), (0x40, 2), (0x40, 0)]
            {
                b.ports.access(port, Byte, Some(value), 0).unwrap();
            }
            e
        };
        let (mut whole, mut single) = (engine(), engine());
        for units in [490, 7, 5, 3, 11, 13, 171] {
            assert_eq!(whole.run(units, &mut NoProcessIo), Stop::Budget);
            for _ in 0..units { assert_eq!(single.run(1, &mut NoProcessIo), Stop::Budget); }
            assert_eq!(whole.cpu, single.cpu, "lead {lead}");
            assert_eq!((whole.work.units, whole.work.retired), (single.work.units, single.work.retired));
        }
        assert_eq!(whole.cpu.registers[8], 1);
        // Once the loop is known, one grant holds many laps.
        assert!(whole.region_work().followed > 600, "{}", whole.region_work().followed);
    }
}

#[test]
fn an_expired_edge_fetches_its_target_only_when_it_runs() {
    const FAR: u64 = 0x200000;
    // Two jumps, one on each 2 MiB page.
    let (mut e, ram) = paged(&[]);
    let jump = |from: u64, to: u64| {
        let mut code = vec![0xe9];
        code.extend((to.wrapping_sub(from + 5) as u32).to_le_bytes());
        ram.0.borrow_mut().put(from as usize, &code);
    };
    jump(START as u64, FAR);
    jump(FAR, START as u64);
    let unmark = || ram.0.borrow_mut().put(0x3008, &(FAR | 0x83).to_le_bytes());
    let marked = || ram.0.borrow_mut().inspect(0x3008).unwrap() & 0x20 != 0;
    unmark();
    assert_eq!(e.run(16, &mut NoProcessIo), Stop::Budget);
    assert!(marked());
    unmark();
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.pc, FAR);
    assert!(!marked());
    assert_eq!(e.run(1, &mut NoProcessIo), Stop::Budget);
    assert!(marked());
    // The renewed target continues the grant instead of ending it.
    unmark();
    let before = e.region_work().followed;
    assert_eq!(e.run(16, &mut NoProcessIo), Stop::Budget);
    assert!(marked());
    assert!(e.region_work().followed >= before + 15, "{}", e.region_work().followed - before);
    // A target replaced by other bytes is decoded again.
    ram.0.borrow_mut().put(FAR as usize, &[0x48, 0xff, 0xc3, 0xeb, 0xfb]);
    assert_eq!(e.run(9, &mut NoProcessIo), Stop::Budget);
    assert_eq!(e.cpu.registers[3], 4);
}

const RING: usize = 0x20000;
const DATA: usize = 0x30000;

/// A machine with one disk of a four-entry queue, whose driver set the ring.
fn with_disk() -> (Engine, Ram) {
    let (mut e, ram) = protected(&[0xf4]);
    assert!(e.attach_device(virtio::Device::new(2, 0b101, &[4], &[7, 0, 0, 0]).unwrap()));
    let bus = &mut e.board_mut().unwrap().ports.bus;
    bus.access(0xc008, Width::Dword, Some((RING / PAGE) as u32));
    (e, ram)
}
fn port(e: &mut Engine, port: u16, width: Width, out: Option<u32>) -> Option<u32> {
    e.board_mut().unwrap().ports.bus.access(port, width, out)
}
fn describe(ram: &Ram, at: usize, address: usize, length: u32, flags: u16, next: u16) {
    let mut s = ram.0.borrow_mut();
    let d = RING + 16 * at;
    s.put(d, &(address as u64).to_le_bytes());
    s.put(d + 8, &length.to_le_bytes());
    s.put(d + 12, &flags.to_le_bytes());
    s.put(d + 14, &next.to_le_bytes());
}
fn announce(e: &mut Engine, ram: &Ram, heads: &[u16], count: u16) {
    {
        let mut s = ram.0.borrow_mut();
        for (i, head) in heads.iter().enumerate() { s.put(RING + 64 + 4 + 2 * i, &head.to_le_bytes()); }
        s.put(RING + 64 + 2, &count.to_le_bytes());
    }
    port(e, 0xc010, Width::Word, Some(0));
}

#[test]
fn a_bus_scan_finds_the_devices_and_nothing_else() {
    let (mut e, _) = with_disk();
    let mut read = |slot: u32, at: u32| {
        port(&mut e, 0xcf8, Width::Dword, Some(1 << 31 | slot << 11 | at));
        port(&mut e, 0xcfc, Width::Dword, None).unwrap()
    };
    assert_eq!(read(0, 0), 0x1237_8086);
    assert_eq!(read(1, 0), 0x1001_1af4);
    assert_eq!((read(1, 0x10), read(1, 0x2c), read(1, 0x3c)), (0xc001, 0x2_1af4, 0x105));
    assert_eq!(read(2, 0), u32::MAX);
    // The size of the port range is what stays writable.
    port(&mut e, 0xcf8, Width::Dword, Some(1 << 31 | 1 << 11 | 0x10));
    port(&mut e, 0xcfc, Width::Dword, Some(u32::MAX));
    assert_eq!(port(&mut e, 0xcfc, Width::Dword, None), Some(0xffff_ff01));
    assert_eq!(port(&mut e, 0xc200, Width::Dword, None), None);
}

#[test]
fn a_machine_without_devices_has_an_empty_bus() {
    let (mut e, _) = protected(&[0xf4]);
    port(&mut e, 0xcf8, Width::Dword, Some(1 << 31));
    assert_eq!(port(&mut e, 0xcfc, Width::Dword, None), Some(u32::MAX));
}

#[test]
fn features_are_only_those_both_sides_know() {
    let (mut e, _) = with_disk();
    assert_eq!(port(&mut e, 0xc000, Width::Dword, None), Some(0b101));
    port(&mut e, 0xc004, Width::Dword, Some(0b110));
    assert_eq!(port(&mut e, 0xc004, Width::Dword, None), Some(0b100));
    assert_eq!(port(&mut e, 0xc014, Width::Dword, None), Some(7));
}

#[test]
fn a_request_crosses_its_descriptors_and_its_answer_fills_the_writable_ones() {
    let (mut e, ram) = with_disk();
    ram.0.borrow_mut().put(DATA, b"question");
    describe(&ram, 0, DATA, 3, 1, 1);
    describe(&ram, 1, DATA + 3, 5, 1, 2);
    describe(&ram, 2, DATA + PAGE - 2, 4, 3, 3);
    describe(&ram, 3, DATA + 0x2000, 8, 2, 0);
    announce(&mut e, &ram, &[0], 1);
    let r = e.device_request().unwrap();
    assert_eq!((r.device, r.queue, r.token, r.room, &r.bytes[..]), (0, 0, 0, 12, &b"question"[..]));
    assert!(e.device_request().is_none());
    assert!(!e.device_reply(0, 0, 0, &[0; 13]), "an answer larger than its room");
    assert!(!e.device_reply(0, 0, 1, b""), "a request nobody made");
    assert!(e.device_reply(0, 0, 0, b"answer"));
    assert!(!e.device_reply(0, 0, 0, b"answer"), "a second answer");
    let s = ram.0.borrow();
    let read = |at: usize, n: usize| (0..n).map(|i| s.byte((at + i) as u64).unwrap()).collect::<Vec<_>>();
    assert_eq!((read(DATA + PAGE - 2, 4), read(DATA + 0x2000, 2)), (b"answ".to_vec(), b"er".to_vec()));
    assert_eq!(read(RING + PAGE + 2, 10), [1, 0, 0, 0, 0, 0, 6, 0, 0, 0]);
    drop(s);
    assert_eq!(port(&mut e, 0xc013, Width::Byte, None), Some(1));
    assert_eq!(port(&mut e, 0xc013, Width::Byte, None), Some(0));
}

#[test]
fn broken_rings_reach_no_host() {
    let (mut e, ram) = with_disk();
    describe(&ram, 0, DATA, 4, 1, 0); // a chain that never ends
    describe(&ram, 1, 4 * MIB - 2, 4, 0, 0); // past the end of memory
    describe(&ram, 2, usize::MAX, 4, 0, 0);
    describe(&ram, 3, DATA, 5 << 20, 0, 0);
    announce(&mut e, &ram, &[0, 1, 2, 3], 4);
    assert!(e.device_request().is_none());
    announce(&mut e, &ram, &[9], 5);
    assert!(e.device_request().is_none());
    port(&mut e, 0xc008, Width::Dword, Some(u32::MAX));
    port(&mut e, 0xc010, Width::Word, Some(0));
    assert!(e.device_request().is_none());
}

#[test]
fn a_reset_withdraws_requests_and_a_new_host_gets_the_held_ones_again() {
    let (mut e, ram) = with_disk();
    for i in 0..3 { describe(&ram, i, DATA + 16 * i, 1, 0, 0); }
    ram.0.borrow_mut().put(DATA + 16, b"b");
    ram.0.borrow_mut().put(DATA + 32, b"c");
    announce(&mut e, &ram, &[0, 1, 2], 3);
    let tokens = |e: &mut Engine| std::iter::from_fn(|| e.device_request().map(|r| (r.token, r.bytes))).collect::<Vec<_>>();
    assert_eq!(tokens(&mut e).len(), 3);
    assert!(e.device_reply(0, 0, 1, b""));
    e.device_restart();
    assert_eq!(tokens(&mut e), [(0, vec![0]), (2, b"c".to_vec())]);
    port(&mut e, 0xc012, Width::Byte, Some(0));
    assert!(!e.device_reply(0, 0, 0, b""));
}

#[test]
fn a_live_machine_leaves_idle_time_to_its_host() {
    // STI, HLT with nothing that will interrupt.
    let (mut e, _) = paged(&[0xfb, 0xf4]);
    assert_eq!(e.idle(), None);
    assert!(e.follow_clock(0));
    assert_eq!(e.run(100, &mut NoProcessIo), Stop::Halt);
    assert_eq!(e.idle(), Some(u64::MAX));
    let before = e.work.units;
    e.elapse(500);
    assert_eq!(e.work.units, before + 500);
    // A byte that comes once it has halted is work, not the end of it.
    for (at, value) in [(0x20, 0x11), (0x21, 32), (0x21, 4), (0x21, 1), (0x21, 0xef), (0x3fc, 8), (0x3f9, 1)] {
        e.board_mut().unwrap().ports.access(at, Width::Byte, Some(value), 0).unwrap();
    }
    assert_eq!(e.idle(), Some(u64::MAX));
    assert!(e.receive(0, 42));
    assert_eq!(e.idle(), Some(0));
    // Halted for good is not idle.
    let (mut e, _) = paged(&[0xf4]);
    e.follow_clock(0);
    assert_eq!(e.run(100, &mut NoProcessIo), Stop::Halt);
    assert_eq!(e.idle(), None);
}
