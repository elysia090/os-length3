use super::*;

const DOUBLE: Address = Address { base: None, index: None, scale: 0, displacement: 0, rip: false,
    segment: super::super::decode::Segment::Flat, narrow: false };

use super::super::native;

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 { (self.next() >> 20) % n }
    fn significand(&mut self) -> u64 {
        match self.below(6) {
            0 => 0,
            1 => 1 << self.below(64),
            2 => u64::MAX << self.below(64),
            3 => self.next() & u64::MAX << 40,
            _ => self.next(),
        }
    }
    fn extended(&mut self) -> [u8; 10] {
        let exponent = match self.below(12) {
            0 => 0,
            1 => 0x7fff,
            2 => self.below(70),
            3 => 0x7fff - self.below(70),
            4 => self.below(0x8000),
            _ => 0x3fff - 66 + self.below(132),
        };
        let integer = if exponent == 0 || self.below(40) == 0 { self.next() & 1 << 63 } else { 1 << 63 };
        let mant = self.significand() & !(1 << 63) | integer;
        let head = exponent as u16 | (self.next() as u16 & 0x8000);
        let mut out = [0; 10];
        out[..8].copy_from_slice(&mant.to_le_bytes());
        out[8..].copy_from_slice(&head.to_le_bytes());
        out
    }
    fn memory(&mut self) -> [u8; 16] {
        let mut out = [0; 16];
        match self.below(4) {
            0 => out[..10].copy_from_slice(&self.extended()),
            1 => out[..8].copy_from_slice(&(f64::from_bits(self.next()) as f32).to_bits().to_le_bytes().repeat(2)),
            2 => {
                let bits = self.significand() >> 12 | self.below(2048) << 52 | self.next() & 1 << 63;
                out[..8].copy_from_slice(&bits.to_le_bytes());
            }
            _ => out[..8].copy_from_slice(&self.significand().to_le_bytes()),
        }
        out
    }
    fn state(&mut self) -> Fpu {
        let mut fpu = Fpu { status: (self.next() as u16) & 0x7800, ..Fpu::default() };
        if self.below(3) == 0 { fpu.control = fpu.control & !0xf00 | self.next() as u16 & 0xf00; }
        if self.below(6) == 0 { fpu.control = fpu.control & !63 | self.next() as u16 & 63; }
        fpu.tags = if self.below(8) == 0 { self.next() as u8 } else { 0x7f_u8.rotate_left(fpu.top() as u32) };
        for r in &mut fpu.registers { *r = self.extended(); }
        fpu
    }
}

/// Neighbouring values of one sign are one apart.
fn place(a: u128) -> u128 { a >> 64 << 63 | a & u128::from(u64::MAX >> 1) }

fn image(fpu: &Fpu) -> [u8; 108] {
    fpu.clone().memory(5, 6, &[]).try_into().unwrap()
}

/// Every instruction, or only those of `chosen`, against this processor.
fn against_native(rounds: u32, chosen: impl Fn(u8, u8) -> bool, slack: u64) {
    let page = native::Page::new();
    let mut random = Random(std::env::var("SODS_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x1234_5678_9abc_def1));
    let mut seen = std::collections::BTreeSet::new();
    for op in 0..8u8 {
        for modrm in 0..=255u8 {
            if modrm < 0xc0 && modrm & 0xc7 != 2 || !chosen(op, modrm) { continue; }
            let Ok(ins) = X87::decode(op, modrm, || Ok(DOUBLE)) else { continue };
            // Whole images are what every comparison goes through.
            if matches!(ins, X87::Memory(1 | 5, 4 | 6, _)) { continue; }
            for _ in 0..rounds {
                let mut fpu = random.state();
                // These two are defined on a small interval only.
                let head = fpu.registers[fpu.top()];
                let limit = match (op, modrm) { (1, 0xf0) => 0x3ffe, (1, 0xf9) => 0x3ffc, _ => 0x7fff };
                if u16::from_le_bytes([head[8], head[9] & 0x7f]) > limit { continue; }
                let before = fpu;
                let memory = random.memory();
                let mut own = memory;
                let mut real = memory;
                if (op, modrm) == (7, 0x22) {
                    for b in &mut own { *b = (*b >> 4) % 10 << 4 | (*b & 15) % 10; }
                    own[9] &= 0x80;
                    real = own;
                }
                let (mut ax, mut flags) = (0, 0x202 | random.next() & 0x8d5);
                let mut native_flags = flags;
                let bytes = [&[0xd8 | op, modrm][..]].concat();
                let expected = page.x87(&bytes, &image(&before), &mut real, &mut native_flags);
                let input = match ins.transfer() { Transfer::Load(n) => own[..n].to_vec(), _ => Vec::new() };
                let out = fpu.execute(ins, &input, &mut ax, &mut flags).unwrap();
                own[..out.len()].copy_from_slice(&out);
                let actual = image(&fpu);
                let word = |i: &[u8; 108], at: usize| u16::from_le_bytes([i[at], i[at + 1]]);
                let mut same = flags == native_flags && own == real && word(&actual, 0) == word(&expected, 0);
                // C1 has no meaning where the last place may differ.
                let ignored = if slack != 0 { C1 | INEXACT | UNDERFLOW } else { 0 };
                same &= (word(&actual, 4) ^ word(&expected, 4)) & !ignored == 0;
                same &= slack != 0 || word(&actual, 8) == word(&expected, 8);
                for (a, b) in actual[28..].chunks(10).zip(expected[28..].chunks(10)) {
                    let (a, b) = (raw(a), raw(b));
                    same &= place(a).abs_diff(place(b)) <= u128::from(slack);
                }
                if !same && seen.insert((op, modrm)) {
                    let show = |i: &[u8; 108]| format!("{:04x} {:04x} {}", word(i, 4), word(i, 8), i[28..].chunks(10)
                        .map(|c| format!("{:021x}", raw(c))).collect::<Vec<_>>().join(" "));
                    eprintln!("{op:x} {modrm:02x} control {:04x} memory {:020x}\n  {}\n  {} {flags:x} {:020x}\n  {} {native_flags:x} {:020x}",
                        before.control, raw(&memory[..10]), show(&image(&before)), show(&actual), raw(&own[..10]), show(&expected), raw(&real[..10]));
                }
            }
        }
    }
    assert!(seen.is_empty(), "{seen:02x?}");
}

fn approximate(op: u8, modrm: u8) -> bool {
    op == 1 && matches!(modrm, 0xf0 | 0xf1 | 0xf2 | 0xf3 | 0xf9 | 0xfb | 0xfe | 0xff)
}

#[test]
fn every_exact_instruction_agrees_with_this_processor() {
    against_native(2000, |op, modrm| !approximate(op, modrm), 0);
}

#[test]
fn transcendental_functions_agree_within_one_unit() {
    against_native(3000, approximate, 1);
}
