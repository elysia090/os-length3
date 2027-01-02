//! SSE and SSE2 beyond the operations translation knows: everything with a
//! floating-point exception, a NaN, a denormal or a conversion in it, and
//! the rarer packed integer forms of MMX and XMM registers.
use super::{
    CF, PF, ZF,
    decode::{Address, Instruction, Operand, Register, Width},
    float::{Arithmetic, DENORMAL, Env, F32, F64, Format, INVALID, Kind, Num, ZERO_DIVIDE},
};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefix { None, Word, Single, Double }

/// One operation of the 0F map with its prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sse {
    pub prefix: Prefix,
    pub opcode: u8,
    /// General registers take 64 bits.
    pub wide: bool,
    pub register: u8,
    pub source: Operand,
    pub immediate: u8,
}

/// Where an operand lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum File { Vector, Mmx, General }

pub(crate) enum Outcome { Value([u8; 16]), Flags(u64) }

const N: u8 = 1;
const W: u8 = 2;
const S: u8 = 4;
const D: u8 = 8;

/// The prefixes an opcode takes, and whether its operand may be a register
/// or be in memory.
const fn forms(opcode: u8) -> (u8, bool, bool) {
    match opcode {
        0x2a | 0x2c | 0x2d | 0x51 | 0x58..=0x5a | 0x5c..=0x5f | 0xc2 => (N | W | S | D, true, true),
        0x14 | 0x15 | 0x2e | 0x2f | 0xc6 | 0xd1..=0xd3 | 0xd5 | 0xd8 | 0xd9 | 0xdc | 0xdd | 0xe0..=0xe5
            | 0xe8..=0xea | 0xec..=0xee | 0xf1..=0xf3 | 0xf5 | 0xf6 => (N | W, true, true),
        0x52 | 0x53 => (N | S, true, true),
        0x5b => (N | W | S, true, true),
        0xe6 => (W | S | D, true, true),
        0x70 | 0xc4 => (N, true, true),
        0xd6 => (S | D, true, false),
        0x50 | 0xc5 | 0xf7 => (N | W, true, false),
        0xd7 => (N, true, false),
        0x2b | 0xe7 => (N | W, false, true),
        0xc3 => (N, false, true),
        _ => (0, false, false),
    }
}

impl Sse {
    pub(crate) fn known(prefix: Prefix, opcode: u8, modrm: u8) -> bool {
        let (prefixes, register, memory) = forms(opcode);
        prefixes >> prefix as u8 & 1 != 0 && if modrm >= 0xc0 { register } else { memory }
    }
    pub(crate) fn immediate(opcode: u8) -> bool { matches!(opcode, 0x70 | 0xc2 | 0xc4..=0xc6) }

    /// MMX forms ignore the high bit of a register number.
    pub(crate) fn new(
        prefix: Prefix, opcode: u8, wide: bool, register: u8, source: Operand, immediate: u8,
    ) -> Self {
        let mut op = Self { prefix, opcode, wide, register, source, immediate };
        if op.target() == File::Mmx { op.register &= 7; }
        if op.origin() == File::Mmx && let Operand::Register(r) = &mut op.source { r.index &= 7; }
        op
    }

    /// The same operation as an instruction translation knows.
    pub(crate) fn of(instruction: &Instruction) -> Option<Self> {
        use Instruction::*;
        let double = |opcode, wide, register, source|
            Some(Self { prefix: Prefix::Double, opcode, wide, register, source, immediate: 0 });
        match *instruction {
            Sse(op) => Some(op),
            SignedIntToDouble(w, r, s) => double(0x2a, w == Width::Qword, r, s),
            TruncateDouble(w, r, s) => double(0x2c, w == Width::Qword, r.index, s),
            NormalScalarMath(op, r, s) => double([0x58, 0x59, 0x5c, 0x5e][usize::from(op)], false, r, s),
            MinDouble(r, s) => double(0x5d, false, r, s),
            MaxDouble(r, s) => double(0x5f, false, r, s),
            CompareDoubles(signals, r, s) => Some(Self {
                prefix: Prefix::Word, opcode: 0x2e + u8::from(signals), wide: false, register: r, source: s, immediate: 0,
            }),
            ScalarFloat(opcode, w, register, source) if opcode > 0x11 => {
                let prefix = match (opcode, w) {
                    (0x2e | 0x2f, _) => Prefix::None,
                    (0x5a, Width::Qword) => Prefix::Double,
                    _ => Prefix::Single,
                };
                Some(Self { prefix, opcode, wide: w == Width::Qword, register, source, immediate: 0 })
            }
            _ => None,
        }
    }

    fn scalar(self) -> bool { matches!(self.prefix, Prefix::Single | Prefix::Double) }

    pub(crate) fn target(self) -> File {
        match (self.opcode, self.prefix) {
            (0x2c | 0x2d, Prefix::None | Prefix::Word) => File::Mmx,
            (0x2c | 0x2d | 0x50 | 0xc5 | 0xd7, _) => File::General,
            (0xc3, _) => File::General,
            (0xd6, Prefix::Double) => File::Mmx,
            (0x70 | 0xc4 | 0xd1..=0xff, Prefix::None) => File::Mmx,
            _ => File::Vector,
        }
    }

    pub(crate) fn origin(self) -> File {
        match (self.opcode, self.prefix) {
            (0x2a, Prefix::None | Prefix::Word) => File::Mmx,
            (0x2a, _) | (0xc4, _) => File::General,
            (0xd6, Prefix::Single) => File::Mmx,
            (0x70 | 0xc5 | 0xd1..=0xff, Prefix::None) => File::Mmx,
            _ => File::Vector,
        }
    }

    /// The bytes read from memory, or written there by a store.
    pub(crate) fn bytes(self) -> usize {
        match (self.opcode, self.prefix) {
            (0xc4, _) => 2,
            (0xc3, _) | (0x2a, Prefix::Single | Prefix::Double) => if self.wide { 8 } else { 4 },
            (0x2a, _) | (0x2c | 0x2d | 0x5a, Prefix::None) | (0xe6, Prefix::Single) => 8,
            (0x2e | 0x2f, Prefix::None) => 4,
            (0x2e | 0x2f, _) => 8,
            (0x5b | 0xe6, _) => 16,
            (_, Prefix::Single) => 4,
            (_, Prefix::Double) => 8,
            (0x70 | 0xd1..=0xff, Prefix::None) => 8,
            _ => 16,
        }
    }

    pub(crate) fn stores(self) -> bool { matches!(self.opcode, 0x2b | 0xc3 | 0xe7) }

    /// MASKMOVQ and MASKMOVDQU write bytes of the register at [RDI].
    pub(crate) fn masked(self) -> bool { self.opcode == 0xf7 }

    pub(crate) fn destination(self) -> Address {
        Address { base: Some(7), index: None, scale: 0, displacement: 0, rip: false,
            segment: super::decode::Segment::Flat, narrow: false }
    }

    pub(crate) fn general(self) -> Register { Register { index: self.register, high: false } }

    /// The new value of the register, or of the arithmetic flags. An error
    /// is an unmasked exception, which `csr` then describes.
    pub(crate) fn evaluate(self, a: [u8; 16], b: [u8; 16], csr: &mut u32) -> Result<Outcome, ()> {
        let mut unit = Unit { csr: *csr, flags: 0 };
        let out = unit.evaluate(self, a, b);
        // An operand that stops one lane keeps all from being rounded.
        const BEFORE: u16 = INVALID | DENORMAL | ZERO_DIVIDE;
        let masks = (*csr >> 7) as u16;
        let flags = if unit.flags & BEFORE & !masks != 0 { unit.flags & BEFORE } else { unit.flags };
        *csr |= u32::from(flags & 63);
        if flags & !masks & 63 != 0 { Err(()) } else { Ok(out) }
    }
}

struct Unit { csr: u32, flags: u16 }

fn get(v: &[u8; 16], at: usize, n: usize) -> u64 {
    let mut word = [0; 8];
    word[..n].copy_from_slice(&v[at..at + n]);
    u64::from_le_bytes(word)
}
fn put(v: &mut [u8; 16], at: usize, n: usize, value: u64) {
    v[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
}

impl Unit {
    fn load(&self, format: Format, bits: u64) -> Num {
        let value = format.unpack(bits.into());
        // Denormals are zeros.
        if value.denormal && self.csr & 64 != 0 { Num::zero(value.sign) } else { value }
    }

    fn lane(&mut self, format: Format, f: impl FnOnce(&mut Env) -> Num) -> u64 {
        let mut env = Env::sse(self.csr, format);
        let value = f(&mut env);
        self.flags |= env.flags;
        format.pack(value) as u64
    }

    fn compare(&mut self, format: Format, a: Num, b: Num, quiet: bool) -> Option<Ordering> {
        let mut env = Env::sse(self.csr, format);
        let order = env.compare(a, b, quiet);
        self.flags |= env.flags;
        order
    }

    /// `n` bytes of an integer.
    fn integer(&mut self, value: Num, truncate: bool, n: usize) -> u64 {
        let mut env = Env::sse(self.csr, F64);
        if truncate { env.rounding = 3; }
        let bits = 8 * n as u32;
        let result = env.to_integer(value, bits);
        self.flags |= env.flags;
        result.unwrap_or(i64::MIN >> (64 - bits)) as u64
    }

    fn convert(&mut self, to: Format, value: Num) -> u64 {
        self.lane(to, |env| {
            if value.denormal { env.flags |= DENORMAL; }
            env.convert(value)
        })
    }

    fn evaluate(&mut self, op: Sse, a: [u8; 16], b: [u8; 16]) -> Outcome {
        let mut out = a;
        let (format, size) = if matches!(op.prefix, Prefix::Word | Prefix::Double) { (F64, 8) } else { (F32, 4) };
        let lanes = if op.scalar() { 1 } else { 16 / size };
        match op.opcode {
            0x51..=0x53 | 0x58 | 0x59 | 0x5c..=0x5f | 0xc2 => for i in 0..lanes {
                let at = i * size;
                let (x, y) = (get(&a, at, size), get(&b, at, size));
                let value = self.float(op, format, x, y);
                put(&mut out, at, size, value);
            },
            0x2e | 0x2f => {
                let (x, y) = (self.load(format, get(&a, 0, size)), self.load(format, get(&b, 0, size)));
                return Outcome::Flags(match self.compare(format, x, y, op.opcode == 0x2e) {
                    Some(Ordering::Greater) => 0,
                    Some(Ordering::Less) => CF,
                    Some(Ordering::Equal) => ZF,
                    None => CF | PF | ZF,
                });
            }
            0x5a => {
                let (to, n) = if size == 4 { (F64, 8) } else { (F32, 4) };
                if !op.scalar() { out = [0; 16]; }
                for i in 0..lanes.min(2) {
                    let value = self.load(format, get(&b, i * size, size));
                    let value = self.convert(to, value);
                    put(&mut out, i * n, n, value);
                }
            }
            0x5b => for i in 0..4 {
                let word = get(&b, 4 * i, 4);
                let value = if op.prefix == Prefix::None { self.convert(F32, Num::integer(word as i32 as i64)) }
                    else {
                        let value = self.load(F32, word);
                        self.integer(value, op.prefix == Prefix::Single, 4)
                    };
                put(&mut out, 4 * i, 4, value);
            },
            0xe6 => {
                out = [0; 16];
                for i in 0..2 {
                    if op.prefix == Prefix::Single {
                        let value = self.convert(F64, Num::integer(get(&b, 4 * i, 4) as i32 as i64));
                        put(&mut out, 8 * i, 8, value);
                    } else {
                        let value = self.load(F64, get(&b, 8 * i, 8));
                        let value = self.integer(value, op.prefix == Prefix::Word, 4);
                        put(&mut out, 4 * i, 4, value);
                    }
                }
            }
            0x2a => {
                let n = if op.scalar() && op.wide { 8 } else { 4 };
                for i in 0..lanes.min(2) {
                    let word = get(&b, i * n, n);
                    let word = if n == 4 { i64::from(word as i32) } else { word as i64 };
                    let value = self.convert(format, Num::integer(word));
                    put(&mut out, i * size, size, value);
                }
            }
            0x2c | 0x2d => {
                let n = if op.scalar() && op.wide { 8 } else { 4 };
                out = [0; 16];
                for i in 0..lanes.min(2) {
                    let value = self.load(format, get(&b, i * size, size));
                    let value = self.integer(value, op.opcode == 0x2c, n);
                    put(&mut out, i * n, n, value);
                }
            }
            0x14 | 0x15 => {
                let first = if op.opcode == 0x14 { 0 } else { 8 };
                for i in 0..lanes / 2 {
                    put(&mut out, 2 * i * size, size, get(&a, first + i * size, size));
                    put(&mut out, (2 * i + 1) * size, size, get(&b, first + i * size, size));
                }
            }
            0xc6 => for i in 0..lanes {
                let from = if i < lanes / 2 { &a } else { &b };
                let lane = if size == 8 { op.immediate >> i & 1 } else { op.immediate >> (2 * i) & 3 };
                put(&mut out, i * size, size, get(from, usize::from(lane) * size, size));
            },
            0x70 => for i in 0..4 {
                put(&mut out, 2 * i, 2, get(&b, 2 * usize::from(op.immediate >> (2 * i) & 3), 2));
            },
            0x50 | 0xd7 => {
                let (n, lanes) = if op.opcode == 0x50 { (size, lanes) } else { (1, 8) };
                let mask = (0..lanes).fold(0, |m, i| m | u64::from(b[(i + 1) * n - 1] >> 7) << i);
                out = [0; 16];
                put(&mut out, 0, 8, mask);
            }
            0xc4 => {
                let lane = usize::from(op.immediate & 3);
                put(&mut out, 2 * lane, 2, get(&b, 0, 2));
            }
            0xc5 => {
                let lane = usize::from(op.immediate & if op.prefix == Prefix::None { 3 } else { 7 });
                out = [0; 16];
                put(&mut out, 0, 2, get(&b, 2 * lane, 2));
            }
            0xd6 => {
                out = [0; 16];
                put(&mut out, 0, 8, get(&b, 0, 8));
            }
            opcode => out = packed(opcode, a, b),
        }
        Outcome::Value(out)
    }

    fn float(&mut self, op: Sse, format: Format, x: u64, y: u64) -> u64 {
        let (a, b) = (self.load(format, x), self.load(format, y));
        let arithmetic = match op.opcode {
            0x58 => Arithmetic::Add,
            0x59 => Arithmetic::Multiply,
            0x5c => Arithmetic::Subtract,
            0x5e => Arithmetic::Divide,
            0x51 => return self.lane(format, |env| env.square_root(b)),
            0x52 | 0x53 => return format.pack(estimate(b, op.opcode == 0x52)) as u64,
            // The second operand wins unless the first is strictly beyond it.
            0x5d | 0x5f => {
                let wins = if op.opcode == 0x5d { Ordering::Less } else { Ordering::Greater };
                let first = self.compare(format, a, b, false) == Some(wins);
                let (bits, value) = if first { (x, a) } else { (y, b) };
                return if value.kind == Kind::Zero { format.pack(value) as u64 } else { bits };
            }
            _ => {
                let kind = op.immediate & 3;
                let order = self.compare(format, a, b, matches!(kind, 0 | 3));
                let holds = match kind {
                    0 => order == Some(Ordering::Equal),
                    1 => order == Some(Ordering::Less),
                    2 => matches!(order, Some(Ordering::Less | Ordering::Equal)),
                    _ => order.is_none(),
                };
                return if holds != (op.immediate & 4 != 0) { u64::MAX } else { 0 };
            }
        };
        self.lane(format, |env| env.arithmetic(arithmetic, a, b))
    }
}

/// The reciprocal, or that of the square root, to twelve bits. The
/// architecture bounds only the error. No exception is reported.
fn estimate(a: Num, root: bool) -> Num {
    let quiet = &mut Env::sse(0x1f80, F32);
    match a.kind {
        _ if Env::special(a, a) => return quiet.propagate(a, a),
        Kind::Zero => return Num::infinity(a.sign),
        _ if a.denormal => return Num::infinity(a.sign),
        _ if root && a.sign => return quiet.invalid(),
        Kind::Infinity => return Num::zero(a.sign),
        _ => {}
    }
    let value = if root { quiet.square_root(a) } else { a };
    let one = Num::integer(1);
    let result = quiet.arithmetic(Arithmetic::Divide, one, value);
    if result.exp < -126 { return Num::zero(a.sign); }
    Num::finite(result.sign, result.exp, result.mant & !0 << 51)
}

fn packed(opcode: u8, a: [u8; 16], b: [u8; 16]) -> [u8; 16] {
    let mut out = a;
    let signed = |v: u64, n: usize| (v << (64 - 8 * n)) as i64 >> (64 - 8 * n);
    let n = match opcode {
        // One count for all lanes.
        0xd1..=0xd3 | 0xe1 | 0xe2 | 0xf1..=0xf3 => {
            let n = 1 << (opcode & 3);
            let bits = 8 * n as u64;
            let count = get(&b, 0, 8);
            for at in (0..16).step_by(n) {
                let value = get(&a, at, n);
                let value = match opcode >> 4 {
                    0xe => (signed(value, n) >> count.min(bits - 1)) as u64,
                    _ if count >= bits => 0,
                    0xd => value >> count,
                    _ => value << count,
                };
                put(&mut out, at, n, value);
            }
            return out;
        }
        0xf6 => {
            for at in [0, 8] {
                let sum = (at..at + 8).map(|i| u64::from(a[i].abs_diff(b[i]))).sum();
                put(&mut out, at, 8, sum);
            }
            return out;
        }
        0xf5 => {
            for at in (0..16).step_by(4) {
                let product = |at| signed(get(&a, at, 2), 2) * signed(get(&b, at, 2), 2);
                put(&mut out, at, 4, (product(at) + product(at + 2)) as u64);
            }
            return out;
        }
        0xd8 | 0xdc | 0xe0 | 0xe8 | 0xec => 1,
        _ => 2,
    };
    for at in (0..16).step_by(n) {
        let (x, y) = (get(&a, at, n), get(&b, at, n));
        let (p, q) = (signed(x, n), signed(y, n));
        let most = u64::MAX >> (64 - 8 * n);
        let limit = (most >> 1) as i64;
        let value = match opcode {
            0xd5 => x.wrapping_mul(y),
            0xe4 => x * y >> 16,
            0xe5 => (p * q >> 16) as u64,
            0xd8 | 0xd9 => x.saturating_sub(y),
            0xdc | 0xdd => (x + y).min(most),
            0xe0 | 0xe3 => (x + y + 1) >> 1,
            0xe8 | 0xe9 => (p - q).clamp(-limit - 1, limit) as u64,
            0xec | 0xed => (p + q).clamp(-limit - 1, limit) as u64,
            0xea => p.min(q) as u64,
            _ => p.max(q) as u64,
        };
        put(&mut out, at, n, value);
    }
    out
}

#[cfg(all(test, target_arch = "x86_64", target_os = "linux"))]
#[path = "../../../test/unit/arch/x86/sse.rs"]
mod tests;
