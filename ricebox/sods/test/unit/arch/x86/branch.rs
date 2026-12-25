use crate::{exec::{Engine, Io, Stop}, mem::{EXECUTE, READ}};

struct NoIo;
impl Io for NoIo {
    fn write(&mut self, _: u32, _: &[u8]) -> i64 { unreachable!() }
}

#[test]
fn a_counted_branch_compares_the_address_sized_counter() {
    const CODE: u64 = 0x40_0000;
    const HIGH: u64 = 1 << 32;
    let zf = crate::arch::x86::ZF;
    // (bytes, RCX, ZF, RCX after, taken)
    for (code, count, zero, left, taken) in [
        (&[0xe2, 5][..], 2, false, 1, true),
        (&[0xe2, 5], 1, false, 0, false),
        (&[0xe2, 5], 0, false, u64::MAX, true),
        (&[0x67, 0xe2, 5], HIGH | 1, false, 0, false),
        (&[0x67, 0xe2, 5], HIGH, false, u64::from(u32::MAX), true),
        (&[0xe1, 5], 2, true, 1, true),
        (&[0xe1, 5], 2, false, 1, false),
        (&[0xe0, 5], 2, false, 1, true),
        (&[0xe0, 5], 2, true, 1, false),
        (&[0xe3, 5], 0, false, 0, true),
        (&[0xe3, 5], HIGH, false, HIGH, false),
        (&[0x67, 0xe3, 5], HIGH, false, HIGH, true),
    ] {
        let mut e = Engine::new(CODE, 4096);
        let f = e.new_frame(code);
        e.map(CODE, f, READ | EXECUTE).unwrap();
        e.cpu.pc = CODE;
        e.cpu.registers[1] = count;
        if zero { e.cpu.flags |= zf; } else { e.cpu.flags &= !zf; }
        let flags = e.cpu.flags;
        assert_eq!(e.run(1, &mut NoIo), Stop::Budget);
        let next = CODE + code.len() as u64 + if taken { 5 } else { 0 };
        assert_eq!((e.cpu.registers[1], e.cpu.pc, e.cpu.flags), (left, next, flags), "{code:02x?} {count:x} {zero}");
    }
}
