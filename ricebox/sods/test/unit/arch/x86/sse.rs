use super::super::native::{Page, Vectors};
use crate::{exec::{Engine, Io, Stop}, mem::{EXECUTE, READ, WRITE}};

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 { (self.next() >> 20) % n }

    fn float(&mut self, exponent: u32, fraction: u32) -> u64 {
        let most = (1u64 << exponent) - 1;
        let e = match self.below(8) {
            0 => 0,
            1 => most,
            2 => 1 + self.below(3),
            3 => most - 1 - self.below(3),
            _ => (most / 2 - 40 + self.below(80)).min(most),
        };
        let whole = (1u64 << fraction) - 1;
        let f = match self.below(4) {
            0 => 0,
            1 => 1 << self.below(fraction.into()),
            2 => whole << self.below(fraction.into()) & whole,
            _ => self.next() & whole,
        };
        (self.next() & 1) << (exponent + fraction) | e << fraction | f
    }

    fn vector(&mut self) -> [u8; 16] {
        let (a, b) = match self.below(3) {
            0 => (self.float(11, 52), self.float(11, 52)),
            1 => (self.float(8, 23) | self.float(8, 23) << 32, self.float(8, 23) | self.float(8, 23) << 32),
            _ => (self.next(), self.next()),
        };
        (u128::from(a) | u128::from(b) << 64).to_le_bytes()
    }
}

struct NoIo;
impl Io for NoIo {
    fn write(&mut self, _: u32, _: &[u8]) -> i64 { unreachable!() }
}

/// Every opcode of the 0F map that belongs to MMX, SSE or SSE2, with the
/// prefixes that make it one: none, 66, F3 and F2.
fn baseline(op: u8) -> u8 {
    match op {
        0x10 | 0x11 | 0x51 | 0x58..=0x5a | 0x5c..=0x5f | 0xc2 | 0x2a | 0x2c | 0x2d => 15,
        0x12..=0x17 | 0x28 | 0x29 | 0x2b | 0x2e | 0x2f | 0x50 | 0x54..=0x57 | 0xc4..=0xc6 => 3,
        0x52 | 0x53 => 5,
        0x5b => 7,
        0x6c | 0x6d => 2,
        0x6f | 0x7e | 0x7f => 7,
        0x70 => 15,
        0xc3 => 1,
        0xd6 | 0xe6 => 14,
        0xd0 | 0xf0 | 0xff => 0,
        0x60..=0x6e | 0x71..=0x76 | 0xd1..=0xfe => 3,
        _ => 0,
    }
}

const CODE: u64 = 0x1000;
const DATA: u64 = 0x2000;

fn run(code: &[u8], state: &mut Vectors) -> Stop {
    let mut e = Engine::new(CODE, 2 * 4096);
    let f = e.new_frame(code);
    e.map(CODE, f, READ | EXECUTE).unwrap();
    let f = e.new_frame(&state.memory);
    e.map(DATA, f, READ | WRITE).unwrap();
    e.cpu.vectors[..2].copy_from_slice(&state.xmm);
    for i in 0..2 {
        e.cpu.fpu.registers[i][..8].copy_from_slice(&state.mm[i]);
        e.cpu.registers[i] = state.general[i];
    }
    e.cpu.pc = CODE;
    e.cpu.registers[6] = DATA;
    e.cpu.flags = state.flags;
    e.cpu.mxcsr = state.mxcsr;
    let stop = e.run(1, &mut NoIo);
    state.xmm.copy_from_slice(&e.cpu.vectors[..2]);
    for i in 0..2 {
        state.mm[i].copy_from_slice(&e.cpu.fpu.registers[i][..8]);
        state.general[i] = e.cpu.registers[i];
    }
    state.flags = e.cpu.flags;
    state.mxcsr = e.cpu.mxcsr;
    state.memory = e.memory.block(DATA).unwrap();
    stop
}

/// Both answers of RCPPS and RSQRTPS may err by 1.5 * 2^-12.
fn close(a: [u8; 16], b: [u8; 16]) -> bool {
    a.chunks(4).zip(b.chunks(4)).all(|(a, b)| {
        let (x, y) = (f32::from_le_bytes(a.try_into().unwrap()), f32::from_le_bytes(b.try_into().unwrap()));
        a == b || ((x - y) / y).abs() < 0.0008 || (x - y).abs() < 1.2e-38
    })
}

#[test]
fn every_baseline_vector_instruction_agrees_with_this_processor() {
    let page = Page::new();
    let mut random = Random(0x9876_5432_10fe_dcb1);
    let mut wrong = std::collections::BTreeSet::new();
    for op in 0..=255u8 {
        for (p, prefix) in [&[][..], &[0x66], &[0xf3], &[0xf2]].into_iter().enumerate() {
            if baseline(op) >> p & 1 == 0 { continue; }
            for (memory, wide) in [(false, false), (false, true), (true, false), (true, true)] {
                let group = matches!(op, 0x71..=0x73);
                let register_only = matches!(op, 0x50 | 0xc5 | 0xd7) || op == 0xd6 && p != 1 || group;
                let memory_only = matches!(op, 0x13 | 0x17 | 0x2b | 0xc3 | 0xe7)
                    || matches!((op, p), (0x12 | 0x16, 1));
                // MASKMOV stores through a register the harness uses.
                if op == 0xf7 || if memory { register_only } else { memory_only } { continue; }
                let fields: &[u8] = match op { 0x71 | 0x72 => &[2, 4, 6], 0x73 if p == 1 => &[2, 3, 6, 7], 0x73 => &[2, 6], _ => &[0] };
                for round in 0..120 {
                    let field = fields[round % fields.len()];
                    let modrm = if memory { field << 3 | 6 } else { 0xc1 | field << 3 };
                    let mut code = prefix.to_vec();
                    if wide { code.push(0x48); }
                    code.extend([0x0f, op, modrm]);
                    if group || matches!(op, 0x70 | 0xc2 | 0xc4..=0xc6) {
                        code.push(random.below(if op == 0xc2 { 8 } else { 256 }) as u8);
                    }
                    let small = random.below(70);
                    let shift = matches!(op, 0xd1..=0xd3 | 0xe1 | 0xe2 | 0xf1..=0xf3) && round % 4 != 0;
                    let vector = |r: &mut Random| if shift { u128::from(small).to_le_bytes() } else { r.vector() };
                    let (x, y, memory_operand) = (random.vector(), vector(&mut random), vector(&mut random));
                    let half = |v: [u8; 16]| v[..8].try_into().unwrap();
                    let from = Vectors {
                        xmm: [x, y],
                        mm: [half(random.vector()), half(vector(&mut random))],
                        mxcsr: 0x1f80 | match random.below(4) { 0 => random.next() as u32 & 0xe07f, _ => 0 },
                        plain: 0x1f80,
                        general: [random.next(), random.next()],
                        flags: 0x202 | random.next() & 0x8d5,
                        memory: memory_operand,
                    };
                    let (mut ours, mut real) = (from, from);
                    page.vector(&code, &mut real);
                    let stop = run(&code, &mut ours);
                    let same = if matches!(op, 0x52 | 0x53) {
                        close(ours.xmm[0], real.xmm[0]) && ours.mxcsr == real.mxcsr
                    } else { ours == real };
                    if (stop != Stop::Budget || !same) && wrong.insert((op, p, memory)) {
                        eprintln!("{op:02x} prefix {p} memory {memory}: {code:02x?} {stop:?}\n  from {from:02x?}\n  ours {ours:02x?}\n  real {real:02x?}");
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:02x?}");
}

#[test]
fn an_unmasked_exception_stops_before_the_result() {
    let mut state = Vectors {
        xmm: [[0; 16]; 2], mm: [[0; 8]; 2], mxcsr: 0x1f80 & !(1 << 9), plain: 0, general: [0; 2],
        flags: 0x202, memory: [0; 16],
    };
    state.xmm[0][..8].copy_from_slice(&1.0f64.to_le_bytes());
    let before = state;
    // divsd xmm0,xmm1 by zero
    assert_eq!(run(&[0xf2, 0x0f, 0x5e, 0xc1], &mut state), Stop::FloatingPoint(true));
    assert_eq!(state, Vectors { mxcsr: before.mxcsr | 4, ..before });
}

#[test]
fn a_masked_move_writes_only_the_selected_bytes() {
    let mut e = Engine::new(CODE, 2 * 4096);
    let f = e.new_frame(&[0x66, 0x0f, 0xf7, 0xc1]);
    e.map(CODE, f, READ | EXECUTE).unwrap();
    let f = e.new_frame(&[7; 32]);
    e.map(DATA, f, READ | WRITE).unwrap();
    e.cpu.vectors[0] = std::array::from_fn(|i| i as u8);
    e.cpu.vectors[1] = std::array::from_fn(|i| if i % 3 == 0 { 0x80 } else { 0x7f });
    e.cpu.pc = CODE;
    e.cpu.registers[7] = DATA + 1;
    assert_eq!(e.run(1, &mut NoIo), Stop::Budget);
    assert_eq!(e.memory.block::<16>(DATA + 1).unwrap(), std::array::from_fn(|i| if i % 3 == 0 { i as u8 } else { 7 }));
}
