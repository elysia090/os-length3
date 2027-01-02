use super::{path_resolution_tests::{Fixture, NAME, OUT}, *};
use crate::exec::TimeSample;

struct Clock(i64, u32);
impl Io for Clock {
    fn write(&mut self, _: u32, _: &[u8]) -> i64 { unreachable!() }
    fn clock(&mut self, _: u32) -> Option<TimeSample> {
        Some(TimeSample { seconds: self.0, nanoseconds: self.1 })
    }
}

impl Fixture {
    fn raw(&mut self, op: u64, arguments: [u64; 4], io: &mut Clock) -> SyscallOutcome {
        let mut cpu = Cpu::default();
        cpu.registers[0] = op;
        for (r, v) in [7, 6, 2, 10].into_iter().zip(arguments) { cpu.registers[r] = v; }
        self.process.syscall(&mut cpu, &mut self.memory, &mut self.index, io)
    }
    fn value(&mut self, op: u64, arguments: [u64; 4]) -> i64 {
        match self.raw(op, arguments, &mut Clock(7, 0)) {
            SyscallOutcome::Value(value) => value,
            other => panic!("{other:?}"),
        }
    }
    fn put(&self, at: u64, bytes: &[u8]) {
        let at = (at - NAME) as usize;
        self.page.bytes.borrow_mut()[at..at + bytes.len()].copy_from_slice(bytes);
    }
    fn get<const N: usize>(&self, at: u64) -> [u8; N] {
        let at = (at - NAME) as usize;
        self.page.bytes.borrow()[at..at + N].try_into().unwrap()
    }
    fn open(&mut self, name: &[u8]) -> u64 { self.call(2, 0, name, 0) as u64 }
}

#[test]
fn positioned_and_vectored_reads_follow_their_own_offsets() {
    let mut f = Fixture::new();
    let fd = f.open(b"/f");
    assert_eq!(f.value(17, [fd, OUT, 9, 1]), 2);
    assert_eq!(f.get(OUT), *b"at");
    assert_eq!(f.value(17, [fd, OUT, 9, 3]), 0);
    assert_eq!(f.value(17, [fd, OUT, 9, u64::MAX]), -22);
    for (i, word) in [OUT + 8, 1, OUT + 16, 9].into_iter().enumerate() {
        f.put(OUT + 32 + i as u64 * 8, &word.to_le_bytes());
    }
    assert_eq!(f.value(19, [fd, OUT + 32, 2, 0]), 3);
    assert_eq!((f.get(OUT + 8), f.get(OUT + 16)), (*b"c", *b"at"));
    assert_eq!(f.value(19, [fd, OUT + 32, 2, 0]), 0);
    assert_eq!(f.value(19, [fd, OUT + 32, 1025, 0]), -22);
    assert_eq!(f.value(19, [99, OUT + 32, 2, 0]), -9);
}

#[test]
fn a_complete_directory_lists_itself_its_parent_and_its_entries_once() {
    let mut f = Fixture::new();
    let fd = f.open(b"/a");
    let record = |f: &Fixture, at| {
        let head = f.get::<24>(at);
        (u16::from_le_bytes([head[16], head[17]]), head[18], head[19..].split(|b| *b == 0).next().unwrap().to_vec())
    };
    // Room for two records: the third comes with the next call.
    assert_eq!(f.value(217, [fd, OUT, 50, 0]), 48);
    assert_eq!(record(&f, OUT), (24, 4, b".".to_vec()));
    assert_eq!(record(&f, OUT + 24), (24, 4, b"..".to_vec()));
    assert_eq!(f.value(217, [fd, OUT, 10, 0]), -22);
    assert_eq!(f.value(217, [fd, OUT, 50, 0]), 24);
    assert_eq!(record(&f, OUT), (24, 4, b"b".to_vec()));
    assert_eq!(f.value(217, [fd, OUT, 50, 0]), 0);
    let file = f.open(b"/f");
    assert_eq!(f.value(217, [file, OUT, 50, 0]), -20);
    // A listing that could miss an entry is refused, not shortened.
    let partial = f.open(b"/partial");
    assert!(matches!(f.raw(217, [partial, OUT, 50, 0], &mut Clock(0, 0)), SyscallOutcome::Unsupported));
}

#[test]
fn a_sleep_asks_again_until_its_time_has_passed() {
    let mut f = Fixture::new();
    f.put(OUT, &1i64.to_le_bytes());
    f.put(OUT + 8, &600_000_000i64.to_le_bytes());
    for (now, done) in [((5, 500_000_000), false), ((7, 99_999_999), false), ((7, 100_000_000), true), ((7, 100_000_000), false)] {
        let out = f.raw(35, [OUT, 0, 0, 0], &mut Clock(now.0, now.1));
        assert_eq!(matches!(out, SyscallOutcome::Value(0)), done, "{now:?}");
        assert_eq!(matches!(out, SyscallOutcome::Again), !done, "{now:?}");
    }
    let mut f = Fixture::new();
    f.put(OUT, &9i64.to_le_bytes());
    f.put(OUT + 8, &0i64.to_le_bytes());
    assert!(matches!(f.raw(230, [1, 1, OUT, 0], &mut Clock(8, 0)), SyscallOutcome::Again));
    assert!(matches!(f.raw(230, [1, 1, OUT, 0], &mut Clock(9, 0)), SyscallOutcome::Value(0)));
    assert_eq!(f.value(230, [10, 1, OUT, 0]), -22);
    f.put(OUT + 8, &1_000_000_000i64.to_le_bytes());
    assert_eq!(f.value(35, [OUT, 0, 0, 0]), -22);
}

#[test]
fn process_queries_answer_for_one_thread_on_one_processor() {
    let mut f = Fixture::new();
    assert_eq!(f.value(95, [0o77, 0, 0, 0]), 0o22);
    assert_eq!(f.value(95, [0o22, 0, 0, 0]), 0o77);
    assert_eq!(f.value(204, [0, 128, OUT, 0]), 8);
    assert_eq!(f.get(OUT), 1u64.to_le_bytes());
    assert_eq!(f.value(204, [0, 4, OUT, 0]), -22);
    assert_eq!(f.value(98, [5, OUT, 0, 0]), -22);
    assert_eq!(f.value(98, [0, OUT, 0, 0]), 0);
    assert_eq!(f.value(229, [1, OUT, 0, 0]), 0);
    assert_eq!(f.get(OUT + 8), 1_000_000u64.to_le_bytes());
    f.put(NAME, b"/f\0");
    assert_eq!(f.value(89, [NAME, OUT, 8, 0]), -22);
    assert_eq!(f.value(137, [NAME, OUT, 0, 0]), 0);
}
