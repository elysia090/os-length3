use super::{Engine, InitialStack, Stop};
use crate::{
    memory::index::ByteSource,
    memory::{ExternalMemory, Fault, Memory, READ, WRITE},
};
use std::{cell::RefCell, rc::Rc};

#[test]
fn argument_stack_is_final_owned_memory_and_restarts_with_fresh_ranges() {
    let mut engine = Engine::new(0x400000, 4096);
    engine.entry = 0x400123;
    engine.phdr = 0x400040;
    engine.phnum = 3;
    let first = vec![65; 61477];
    let second = vec![66; 51767];
    let args: [&[u8]; 4] = [&first, &second, b"", b"RND=test"];
    let random = *b"0123456789ABCDEF";
    engine.start_slices(3, &args, random).unwrap();
    let top = InitialStack::BASE + (InitialStack::PAGES as usize * super::PAGE) as u64;
    let mut addresses = Vec::new();
    let mut start = top;
    for &arg in &args {
        start -= arg.len() as u64 + 1;
        addresses.push(start);
        let mut actual = Vec::new();
        for i in 0..=arg.len() {
            actual.push(engine.read_memory(start + i as u64, 1).unwrap() as u8);
        }
        assert_eq!(&actual[..arg.len()], arg);
        assert_eq!(actual[arg.len()], 0);
    }
    let aux_address = start - 16;
    let aux = [
        (3, 0x400040), (4, 56), (5, 3), (6, 4096), (7, 0), (8, 0), (9, 0x400123),
        (11, 65534), (12, 65534), (13, 65534), (14, 65534), (16, 0), (17, 100),
        (23, 0), (25, aux_address), (31, addresses[0]), (0, 0),
    ];
    let mut words = vec![3, addresses[0], addresses[1], addresses[2], 0, addresses[3], 0];
    for (kind, value) in aux { words.extend_from_slice(&[kind, value]); }
    let pointer = engine.cpu.registers[4];
    assert_eq!(pointer, (aux_address - words.len() as u64 * 8) & !15);
    for (i, word) in words.into_iter().enumerate() {
        assert_eq!(engine.read_memory(pointer + i as u64 * 8, 8).unwrap(), word);
    }
    assert_eq!(engine.memory.block::<16>(aux_address).unwrap(), random);
    assert_eq!(engine.cpu.pc, 0x400123);

    // Start again with a smaller image. Old stored args cannot remain visible,
    // and ordinary permissions/protection still address the same stack pages.
    engine.start_slices(1, &[b"next"], [0; 16]).unwrap();
    assert_eq!(engine.read_memory(addresses[1], 8).unwrap(), 0);
    engine.memory.protect(addresses[1] & !4095, READ, &mut engine.index).unwrap();
    assert!(engine.write_memory(addresses[1], 1, 1).is_err());
    engine.start_slices(1, &[b"next"], [0; 16]).unwrap();
    assert_eq!(engine.read_memory(addresses[1], 8).unwrap(), 0);
    engine.write_memory(addresses[1], 1, 1).unwrap();
    let rsp = engine.cpu.registers[4];
    assert_eq!(engine.start_slices(1, &[b"bad\0"], [0; 16]), Err(Stop::Capacity));
    assert_eq!(engine.cpu.registers[4], rsp);
    assert_eq!(engine.read_memory(addresses[1], 1).unwrap(), 1);
}

type Trace = Rc<RefCell<Vec<(u64, Vec<u8>)>>>;
struct RecordingProvider { writes: Trace, fail_at: Option<u64> }
impl ExternalMemory for RecordingProvider {
    fn fetch(&self, address: u64) -> Result<(u8, ByteSource), Fault> {
        Err(Fault { address, access: READ, present: false })
    }
    fn read(&self, address: u64, _: &mut [u8]) -> Result<(), Fault> {
        Err(Fault { address, access: READ, present: false })
    }
    fn write(&self, address: u64, bytes: &[u8]) -> Result<(), Fault> {
        if self.fail_at == Some(address) {
            return Err(Fault { address, access: WRITE, present: true });
        }
        self.writes.borrow_mut().push((address, bytes.to_vec()));
        Ok(())
    }
    fn permits(&self, _: u64, _: usize, _: u8) -> bool { false }
    fn epoch(&self) -> u64 { 0 }
    fn authorized(&self, _: u64, _: ByteSource) -> bool { false }
}

#[test]
fn observes_same_external_write_granularity_and_exact_fault_boundary() {
    let writes = Trace::default();
    let mut engine = Engine::new(0x400000, 4096);
    engine.memory = Memory::external(Box::new(RecordingProvider { writes: writes.clone(), fail_at: None }));
    engine.start(&[b"AB".to_vec()], &[b"C".to_vec()], [5; 16]).unwrap();
    let top = InitialStack::BASE + (InitialStack::PAGES as usize * super::PAGE) as u64;
    let actual = writes.borrow();
    assert_eq!(&actual[..5], &[(top - 3, vec![65]), (top - 2, vec![66]), (top - 1, vec![0]),
        (top - 5, vec![67]), (top - 4, vec![0])]);
    assert_eq!(&actual[5..21], &(top - 21..top - 5).map(|at|(at,vec![5])).collect::<Vec<_>>());
    assert_eq!(actual.len(), 21 + 39);
    for (i,rec) in actual[21..].iter().enumerate() {
        assert_eq!((rec.0,rec.1.len()), (engine.cpu.registers[4] + i as u64 * 8,8));
    }

    let prefix = Trace::default();
    let mut rejected = Engine::new(0x400000, 4096);
    rejected.memory = Memory::external(Box::new(RecordingProvider { writes: prefix.clone(), fail_at: Some(top - 2) }));
    assert_eq!(rejected.start(&[b"AB".to_vec()], &[b"C".to_vec()], [5; 16]),
        Err(Stop::Fault(Fault { address: top - 2, access: WRITE, present: true })));
    assert_eq!(&prefix.borrow()[..], &actual[..1]);
}
