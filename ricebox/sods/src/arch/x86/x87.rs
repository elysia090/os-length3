//! The x87 unit: its register stack, its environment and all instructions.
//!
//! An instruction works on a copy of the state. The caller commits it once
//! every memory access has succeeded.
use super::{
    CF, PF, ZF,
    decode::Address,
    fetch::DecodeError,
    float::{Arithmetic, DENORMAL, Env, F32, F64, F80, INDEFINITE, INEXACT, INVALID, Kind, Num,
        OVERFLOW, UNDERFLOW, ZERO_DIVIDE},
    transcend::{self, LN2, LOG10_2, LOG2_10, LOG2_E, PI, Wide},
};
use std::cmp::Ordering;

/// The first opcode byte without D8, and the ModRM byte or its reg field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X87 {
    Memory(u8, u8, Address),
    Register(u8, u8),
    Wait,
}

const STACK_FAULT: u16 = 1 << 6;
pub(crate) const SUMMARY: u16 = 1 << 7;
const BUSY: u16 = 1 << 15;
const C0: u16 = 1 << 8;
pub(crate) const C1: u16 = 1 << 9;
const C2: u16 = 1 << 10;
const C3: u16 = 1 << 14;
const CODES: u16 = C0 | C1 | C2 | C3;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fpu {
    /// Physical registers. The low 64 bits alias MM0..MM7.
    pub registers: [[u8; 10]; 8],
    /// A set bit is an occupied physical register.
    pub tags: u8,
    /// CR0 keeps the unit from use: EM or TS is set.
    pub barred: bool,
    pub control: u16,
    pub status: u16,
}
impl Default for Fpu {
    fn default() -> Self { Self { registers: [[0; 10]; 8], tags: 0, barred: false, control: 0x37f, status: 0 } }
}

pub(crate) enum Transfer { None, Load(usize), Store }

impl X87 {
    pub(crate) fn decode(op: u8, modrm: u8, address: impl FnOnce() -> Result<Address, DecodeError>) -> Result<Self, DecodeError> {
        let field = modrm >> 3 & 7;
        if modrm < 0xc0 {
            return if matches!((op, field), (1, 1) | (3, 4 | 6) | (5, 5)) { Err(DecodeError::Unsupported) }
                else { Ok(Self::Memory(op, field, address()?)) };
        }
        let known = match (op, field) {
            (1, 2) => modrm == 0xd0,
            (1, 4) => !matches!(modrm, 0xe2 | 0xe3 | 0xe6 | 0xe7),
            (1, 5) => modrm != 0xef,
            (2, 5) => modrm == 0xe9,
            (3, 4) => matches!(modrm, 0xe0..=0xe4),
            (6, 3) => modrm == 0xd9,
            (7, 4) => modrm == 0xe0,
            (2, 4 | 6 | 7) | (3, 7) | (5, 6 | 7) | (7, 7) => false,
            _ => true,
        };
        if known { Ok(Self::Register(op, modrm)) } else { Err(DecodeError::Unsupported) }
    }

    /// Instructions that ignore a pending exception.
    fn waits(self) -> bool {
        !matches!(self, Self::Memory(1, 6 | 7, _) | Self::Memory(5, 6 | 7, _)
            | Self::Register(3, 0xe0..=0xe4) | Self::Register(7, 0xe0))
    }

    pub(crate) fn transfer(self) -> Transfer {
        let Self::Memory(op, field, _) = self else { return Transfer::None };
        let size = match (op, field) {
            (1, 4 | 6) => 28,
            (5, 4 | 6) => 108,
            (1 | 5, 7) | (1, 5) => 2,
            (3, 5 | 7) | (7, 4 | 6) => 10,
            (7, 5 | 7) => 8,
            (0..=3, _) => 4,
            (4 | 5, _) => 8,
            _ => 2,
        };
        if op & 1 == 0 || matches!((op, field), (_, 0) | (1, 4 | 5) | (3, 5) | (5, 4) | (7, 4 | 5)) {
            Transfer::Load(size)
        } else {
            Transfer::Store
        }
    }
}

fn raw(bytes: &[u8]) -> u128 {
    let mut word = [0; 16];
    word[..bytes.len()].copy_from_slice(bytes);
    u128::from_le_bytes(word)
}
fn register(n: Num) -> [u8; 10] { F80.pack(n).to_le_bytes()[..10].try_into().unwrap() }
fn number(bytes: &[u8; 10]) -> Num { F80.unpack(raw(bytes)) }

impl Fpu {
    pub(crate) fn top(&self) -> usize { usize::from(self.status >> 11 & 7) }
    fn turn(&mut self, by: u16) {
        self.status = self.status & !(7 << 11) | (self.status.wrapping_add(by << 11)) & 7 << 11;
    }
    fn slot(&self, i: u8) -> usize { (self.top() + usize::from(i)) & 7 }
    fn full(&self, i: u8) -> bool { self.tags >> self.slot(i) & 1 != 0 }
    fn free(&mut self, i: u8) { self.tags &= !(1 << self.slot(i)); }
    fn pop(&mut self) {
        self.free(0);
        self.turn(1);
    }
    fn set(&mut self, i: u8, value: [u8; 10]) {
        let slot = self.slot(i);
        self.registers[slot] = value;
        self.tags |= 1 << slot;
    }

    /// A saved state: the registers from the top of the stack on.
    pub(crate) fn load(&mut self, control: u16, status: u16, tags: u8, registers: &[u8]) {
        (self.control, self.status, self.tags) = (control & 0x1f3f | 0x40, status, tags);
        let top = self.top();
        for (i, bytes) in registers.chunks_exact((registers.len() / 8).max(10)).enumerate() {
            self.registers[(top + i) & 7].copy_from_slice(&bytes[..10]);
        }
        self.summarize();
    }

    fn summarize(&mut self) {
        let pending = self.status & !self.control & 63 != 0;
        self.status = self.status & !(SUMMARY | BUSY) | if pending { SUMMARY | BUSY } else { 0 };
    }

    /// An empty source or a full destination. True if the default answer
    /// takes the place of the result.
    fn stack_fault(&mut self, overflow: bool) -> bool {
        self.status = self.status & !C1 | INVALID | STACK_FAULT | if overflow { C1 } else { 0 };
        self.summarize();
        self.control & INVALID != 0
    }

    fn push(&mut self, value: [u8; 10]) {
        if self.full(7) {
            if self.stack_fault(true) {
                self.turn(7);
                self.set(0, register(INDEFINITE));
            }
            return;
        }
        self.turn(7);
        self.set(0, value);
        self.status &= !C1;
    }

    /// Records what an operation met. False if an unmasked exception
    /// keeps its result from being written.
    fn settle(&mut self, mut env: Env, store: bool) -> bool {
        const BEFORE: u16 = INVALID | DENORMAL | ZERO_DIVIDE;
        if env.unmasked() & BEFORE != 0 {
            // The operands alone stopped it. Nothing was rounded.
            env.flags &= BEFORE;
            env.up = false;
        } else if store && env.unmasked() & (OVERFLOW | UNDERFLOW) != 0 {
            env.flags &= !INEXACT;
        }
        self.status = self.status & !C1 | env.flags | if env.up && env.flags & INEXACT != 0 { C1 } else { 0 };
        self.summarize();
        env.unmasked() & (BEFORE | if store { OVERFLOW | UNDERFLOW } else { 0 }) == 0
    }

    /// Runs one instruction. Returns the bytes it stores.
    pub(crate) fn execute(&mut self, op: X87, input: &[u8], ax: &mut u64, flags: &mut u64) -> Result<Vec<u8>, ()> {
        if op.waits() && self.status & SUMMARY != 0 { return Err(()); }
        match op {
            X87::Wait => {}
            X87::Memory(op, field, _) => return Ok(self.memory(op, field, input)),
            X87::Register(op, modrm) => self.internal(op, modrm, ax, flags),
        }
        Ok(Vec::new())
    }

    fn memory(&mut self, op: u8, field: u8, input: &[u8]) -> Vec<u8> {
        let word = || input.try_into().map(u16::from_le_bytes).unwrap();
        let signed = || {
            let shift = 64 - 8 * input.len();
            ((raw(input) as u64) << shift) as i64 >> shift
        };
        match (op, field) {
            (0 | 2 | 4 | 6, _) => {
                let value = match op {
                    0 => F32.unpack(raw(input)),
                    4 => F64.unpack(raw(input)),
                    _ => Num::integer(signed()),
                };
                if !self.full(0) {
                    if matches!(field, 2 | 3) { self.status |= C0 | C2 | C3; }
                    if self.stack_fault(false) {
                        if !matches!(field, 2 | 3) { self.set(0, register(INDEFINITE)); }
                        if field == 3 { self.pop(); }
                    }
                } else if matches!(field, 2 | 3) {
                    if self.compare(value, false) && field == 3 { self.pop(); }
                } else {
                    self.arithmetic(field, value, 0);
                }
            }
            (1 | 5, 0) => {
                let mut env = Env::x87(self.control | 0x300);
                let value = (if op == 1 { F32 } else { F64 }).unpack(raw(input));
                if self.full(7) {
                    self.push([0; 10]);
                    return Vec::new();
                }
                if value.denormal { env.flags |= DENORMAL; }
                let value = env.convert(value);
                // A denormal operand is reported after the load.
                if self.settle(env, false) || env.unmasked() & INVALID == 0 {
                    let status = self.status;
                    self.push(register(value));
                    self.status = self.status & 7 << 11 | status & !(7 << 11);
                }
            }
            (3 | 7, 0) | (7, 5) => self.push(register(Num::integer(signed()))),
            (3, 5) => self.push(input.try_into().unwrap()),
            (7, 4) => {
                let digits = input[..9].iter().rev()
                    .fold(0u64, |n, b| n * 100 + u64::from(b >> 4) * 10 + u64::from(b & 15));
                self.push(register(Num::finite(input[9] & 0x80 != 0, 63, digits)));
            }
            (1, 5) => {
                self.control = word() & 0x1f3f | 0x40;
                self.summarize();
            }
            (1, 7) => return self.control.to_le_bytes().to_vec(),
            (5, 7) => return self.status.to_le_bytes().to_vec(),
            (1 | 5, 4) => {
                let at = |i: usize| u16::from_le_bytes([input[i], input[i + 1]]);
                let tags = (0..8).fold(0, |t, i| t | u8::from(at(8) >> (2 * i) & 3 != 3) << i);
                self.load(at(0), at(4), tags, &input[28..]);
            }
            (1 | 5, 6) => {
                let mut out = Vec::with_capacity(108);
                for word in [self.control, self.status, self.long_tags()] {
                    out.extend_from_slice(&(0xffff_0000 | u32::from(word)).to_le_bytes());
                }
                // No instruction or operand pointers are kept.
                out.extend_from_slice(&[0; 12]);
                out.extend_from_slice(&0xffff_0000u32.to_le_bytes());
                if op == 5 {
                    for i in 0..8 { out.extend_from_slice(&self.registers[self.slot(i)]); }
                    *self = Self { registers: self.registers, ..Self::default() };
                } else {
                    self.control |= 63;
                    self.summarize();
                }
                return out;
            }
            _ => return self.store(op, field),
        }
        Vec::new()
    }

    fn long_tags(&self) -> u16 {
        (0..8).fold(0, |tags, i| {
            let value = number(&self.registers[i]);
            tags | match value.kind {
                _ if self.tags >> i & 1 == 0 => 3,
                Kind::Finite if !value.denormal => 0,
                Kind::Zero => 1,
                _ => 2,
            } << (2 * i)
        })
    }

    /// The stores that round the top of the stack.
    fn store(&mut self, op: u8, field: u8) -> Vec<u8> {
        let pops = field == 3 || op != 1 && field == 1 || field >= 6 || (op, field) == (3, 7);
        let real = match (op, field) {
            (1, _) => Some((F32, 4)),
            (5, 2 | 3) => Some((F64, 8)),
            (3, 7) => Some((F80, 10)),
            _ => None,
        };
        let decimal = (op, field) == (7, 6);
        let size = match (op, field) { (3, _) => 4, (5, _) | (7, 7) => 8, _ => 2 };
        let empty = !self.full(0);
        let value = if empty { INDEFINITE } else { number(&self.registers[self.top()]) };
        let mut env = Env::x87(self.control);
        let out = match real {
            // The stored form is the register itself.
            Some((_, 10)) => if empty { register(INDEFINITE) } else { self.registers[self.top()] }.to_vec(),
            Some((format, n)) => {
                env = env.shaped(format);
                if value.denormal { env.flags |= DENORMAL; }
                let value = env.convert(value);
                // A store does not report a denormal operand by itself.
                env.flags &= !DENORMAL;
                format.pack(value).to_le_bytes()[..n].to_vec()
            }
            None if decimal => {
                const LIMIT: i64 = 1_000_000_000_000_000_000;
                match env.to_integer(value, 64).filter(|n| n.unsigned_abs() < LIMIT as u64) {
                    Some(n) => {
                        let mut rest = n.unsigned_abs();
                        let mut out: Vec<u8> = (0..9).map(|_| {
                            let pair = (rest % 100) as u8;
                            rest /= 100;
                            pair / 10 << 4 | pair % 10
                        }).collect();
                        out.push(if value.sign { 0x80 } else { 0 });
                        out
                    }
                    None => {
                        env.flags = INVALID;
                        env.up = false;
                        vec![0, 0, 0, 0, 0, 0, 0, 0xc0, 0xff, 0xff]
                    }
                }
            }
            None => {
                if field == 1 { env.rounding = 3; }
                let n = env.to_integer(value, 8 * size as u32).unwrap_or(i64::MIN >> (64 - 8 * size));
                n.to_le_bytes()[..size].to_vec()
            }
        };
        let done = if empty { self.stack_fault(false) } else { self.settle(env, true) };
        if !done { return Vec::new(); }
        if pops { self.pop(); }
        out
    }

    /// Sets the condition codes. False if an unmasked exception occurred.
    fn compare(&mut self, other: Num, quiet: bool) -> bool {
        let mut env = Env::x87(self.control);
        let order = env.compare(number(&self.registers[self.top()]), other, quiet);
        self.status = self.status & !CODES | match order {
            Some(Ordering::Greater) => 0,
            Some(Ordering::Less) => C0,
            Some(Ordering::Equal) => C3,
            None => C0 | C2 | C3,
        };
        self.settle(env, false)
    }

    /// `field` is that of D8: ST(0) and `other`, into register `to`.
    fn arithmetic(&mut self, field: u8, other: Num, to: u8) -> bool {
        let mut env = Env::x87(self.control);
        let own = number(&self.registers[self.top()]);
        let (a, b) = if field & 1 != 0 && field > 3 { (other, own) } else { (own, other) };
        let op = match field {
            0 => Arithmetic::Add,
            1 => Arithmetic::Multiply,
            4 | 5 => Arithmetic::Subtract,
            _ => Arithmetic::Divide,
        };
        let value = env.arithmetic(op, a, b);
        let done = self.settle(env, false);
        if done { self.set(to, register(value)); }
        done
    }

    fn internal(&mut self, op: u8, modrm: u8, ax: &mut u64, flags: &mut u64) {
        let i = modrm & 7;
        let field = modrm >> 3 & 7;
        let both = self.full(0) && self.full(i);
        match (op, field) {
            (0 | 4 | 6, 0 | 1 | 4..=7) => {
                let to = if op == 0 { 0 } else { i };
                let done = if both {
                    let other = number(&self.registers[self.slot(i)]);
                    self.arithmetic(field, other, to)
                } else {
                    let done = self.stack_fault(false);
                    if done { self.set(to, register(INDEFINITE)); }
                    done
                };
                if op == 6 && done { self.pop(); }
            }
            // FCOM, FUCOM and their popping forms.
            (0 | 4, 2 | 3) | (5, 4 | 5) | (2, 5) | (6, 2 | 3) => {
                let done = if both {
                    self.compare(number(&self.registers[self.slot(i)]), matches!(op, 2 | 5))
                } else {
                    self.status |= C0 | C2 | C3;
                    self.stack_fault(false)
                };
                let pops = match (op, field) { (2, _) | (6, 3) => 2, (_, 3) | (5, 5) | (6, _) => 1, _ => 0 };
                if done { for _ in 0..pops { self.pop(); } }
            }
            // The same into the flags.
            (3 | 7, 5 | 6) => {
                let mut env = Env::x87(self.control);
                let order = if both {
                    env.compare(number(&self.registers[self.top()]), number(&self.registers[self.slot(i)]), field == 5)
                } else { None };
                let done = if both { self.settle(env, false) } else { self.stack_fault(false) };
                *flags = *flags & !super::ARITHMETIC | match order {
                    Some(Ordering::Greater) => 0,
                    Some(Ordering::Less) => CF,
                    Some(Ordering::Equal) => ZF,
                    None => CF | PF | ZF,
                };
                if done && op == 7 { self.pop(); }
            }
            (2 | 3, 0..=3) => {
                let on = match field {
                    0 => *flags & CF != 0,
                    1 => *flags & ZF != 0,
                    2 => *flags & (CF | ZF) != 0,
                    _ => *flags & PF != 0,
                } == (op == 2);
                if !both {
                    if self.stack_fault(false) { self.set(0, register(INDEFINITE)); }
                } else {
                    self.status &= !C1;
                    if on { self.set(0, self.registers[self.slot(i)]); }
                }
            }
            (1, 0) => {
                if self.full(i) { self.push(self.registers[self.slot(i)]); }
                else if self.stack_fault(false) {
                    self.turn(7);
                    self.set(0, register(INDEFINITE));
                }
            }
            (1 | 5 | 7, 1) => {
                let missing = !both;
                if missing && !self.stack_fault(false) { return; }
                let take = |s: &Self, i| if s.full(i) { s.registers[s.slot(i)] } else { register(INDEFINITE) };
                let (a, b) = (take(self, 0), take(self, i));
                self.set(0, b);
                self.set(i, a);
                if !missing { self.status &= !C1; }
            }
            (5 | 7, 0) => {
                self.free(i);
                if op == 7 { self.pop(); }
            }
            (1 | 7, 2 | 3) if (op, field) == (1, 2) => {}
            (1, 3) if !self.full(0) => self.pop(),
            (1, 3) | (5, 2 | 3) | (7, 2 | 3) => {
                if self.full(0) {
                    self.set(i, self.registers[self.top()]);
                    self.status &= !C1;
                } else if self.stack_fault(false) {
                    self.set(i, register(INDEFINITE));
                } else {
                    return;
                }
                if (op, field) != (5, 2) { self.pop(); }
            }
            (3, 4) => match i {
                2 => self.status &= !(63 | STACK_FAULT | SUMMARY | BUSY),
                3 => *self = Self { registers: self.registers, ..Self::default() },
                _ => {}
            },
            (7, 4) => *ax = *ax & !0xffff | u64::from(self.status),
            _ => self.function(modrm),
        }
    }

    /// D9 E0 to D9 FF.
    fn function(&mut self, modrm: u8) {
        let constant = |w: Wide| {
            let (sign, exp, mant) = w.exact();
            let mut env = Env::x87(self.control | 0x300);
            register(env.finish(sign, exp, mant))
        };
        match modrm {
            0xe8 => return self.push(register(Num::integer(1))),
            0xe9 => return self.push(constant(LOG2_10)),
            0xea => return self.push(constant(LOG2_E)),
            0xeb => return self.push(constant(PI)),
            0xec => return self.push(constant(LOG10_2)),
            0xed => return self.push(constant(LN2)),
            0xee => return self.push(register(Num::zero(false))),
            0xf6 | 0xf7 => {
                self.turn(if modrm == 0xf6 { 7 } else { 1 });
                self.status &= !C1;
                return;
            }
            0xe5 => return self.examine(),
            _ => {}
        }
        let two = matches!(modrm, 0xf1 | 0xf3 | 0xf5 | 0xf8 | 0xf9 | 0xfd);
        let pushes = matches!(modrm, 0xf2 | 0xf4 | 0xfb);
        if !self.full(0) || two && !self.full(1) {
            if modrm == 0xe4 { self.status |= C0 | C2 | C3; }
            if self.stack_fault(false) && modrm != 0xe4 {
                if matches!(modrm, 0xf1 | 0xf3 | 0xf9) { self.pop(); }
                self.set(0, register(INDEFINITE));
                if pushes {
                    self.turn(7);
                    self.set(0, register(INDEFINITE));
                }
            }
            return;
        }
        if pushes && self.full(7) {
            if self.stack_fault(true) {
                self.set(0, register(INDEFINITE));
                self.turn(7);
                self.set(0, register(INDEFINITE));
            }
            return;
        }
        let x = number(&self.registers[self.top()]);
        let y = number(&self.registers[self.slot(1)]);
        let mut env = Env::x87(self.control);
        // The functions round to the full significand.
        let mut full = Env::x87(self.control | 0x300);
        match modrm {
            0xe0 | 0xe1 => {
                let slot = self.top();
                let head = &mut self.registers[slot][9];
                *head = if modrm == 0xe0 { *head ^ 0x80 } else { *head & 0x7f };
                self.status &= !C1;
            }
            0xe4 => { self.compare(Num::zero(false), false); }
            0xfa => {
                let value = env.square_root(x);
                self.finish(env, value);
            }
            0xfc => {
                let value = env.integral(x);
                self.finish(env, value);
            }
            0xf5 | 0xf8 => self.remainder(env, x, y, modrm == 0xf5),
            0xfd => {
                let value = scale(&mut full, x, y);
                self.finish(full, value);
            }
            0xf4 => {
                if Env::special(x, x) {
                    let value = env.propagate(x, x);
                    if self.settle(env, false) {
                        self.set(0, register(value));
                        self.push(register(value));
                    }
                    return;
                }
                let exponent = match x.kind {
                    Kind::Zero => {
                        env.flags |= ZERO_DIVIDE;
                        Num::infinity(true)
                    }
                    Kind::Infinity => Num::infinity(false),
                    _ => Num::integer(i64::from(x.exp)),
                };
                if x.denormal { env.flags |= DENORMAL; }
                if self.settle(env, false) {
                    self.set(0, register(exponent));
                    let value = if x.kind == Kind::Finite { Num { exp: 0, denormal: false, ..x } } else { x };
                    self.push(register(value));
                }
            }
            0xf0 => {
                let value = if Env::special(x, x) { full.propagate(x, x) } else {
                    if x.denormal { full.flags |= DENORMAL; }
                    match x.kind {
                        Kind::Zero => x,
                        Kind::Infinity => if x.sign { Num::integer(-1) } else { x },
                        // Beyond the interval the result is undefined.
                        _ if x.exp >= 0 && !(x.exp == 0 && x.mant == 1 << 63) => x,
                        _ if x.exp == 0 => if x.sign { Num::finite(true, -1, 1 << 63) } else { x },
                        _ => wide(&mut full, transcend::exp2_m1(x)),
                    }
                };
                self.finish(full, value);
            }
            0xf1 | 0xf9 => {
                let value = logarithm(&mut full, x, y, modrm == 0xf9);
                if self.settle(full, false) {
                    self.pop();
                    self.set(0, register(value));
                }
            }
            0xf3 => {
                let value = arctangent(&mut full, y, x);
                if self.settle(full, false) {
                    self.pop();
                    self.set(0, register(value));
                }
            }
            _ => self.circular(full, x, modrm),
        }
    }

    fn finish(&mut self, env: Env, value: Num) {
        if self.settle(env, false) { self.set(0, register(value)); }
    }

    /// FSIN, FCOS, FSINCOS and FPTAN.
    fn circular(&mut self, mut env: Env, x: Num, modrm: u8) {
        self.status &= !C2;
        let pushes = matches!(modrm, 0xf2 | 0xfb);
        let (first, second) = if Env::special(x, x) || x.kind == Kind::Infinity {
            let value = if x.kind == Kind::Infinity { env.invalid() } else { env.propagate(x, x) };
            (value, value)
        } else if x.kind == Kind::Zero {
            let one = Num::integer(1);
            if modrm == 0xff { (one, one) } else { (x, one) }
        } else if x.exp >= 63 {
            self.status = self.status & !C1 | C2;
            return;
        } else {
            if x.denormal { env.flags |= DENORMAL; }
            let (sine, cosine) = transcend::sine_cosine(x);
            match modrm {
                0xf2 => (wide(&mut env, sine.div(cosine)), Num::integer(1)),
                0xff => (wide(&mut env, cosine), x),
                0xfe => (wide(&mut env, sine), x),
                _ => {
                    let sine = wide(&mut env, sine);
                    (sine, wide(&mut env, cosine))
                }
            }
        };
        if self.settle(env, false) {
            self.set(0, register(first));
            if pushes {
                let c1 = self.status & C1;
                self.push(register(second));
                self.status |= c1;
            }
        }
    }

    fn examine(&mut self) {
        let bytes = self.registers[self.top()];
        let value = number(&bytes);
        let code = match value.kind {
            _ if !self.full(0) => C3 | C0,
            Kind::Unsupported => 0,
            Kind::Nan => C0,
            Kind::Finite if value.denormal => C3 | C2,
            Kind::Finite => C2,
            Kind::Infinity => C2 | C0,
            Kind::Zero => C3,
        };
        self.status = self.status & !CODES | code | if bytes[9] & 0x80 != 0 { C1 } else { 0 };
    }

    /// FPREM truncates the quotient, FPREM1 rounds it to the nearest.
    fn remainder(&mut self, mut env: Env, x: Num, y: Num, nearest: bool) {
        let kept = self.status & (C0 | C2 | C3);
        self.status &= !kept;
        let (value, codes) = if Env::special(x, y) { (env.propagate(x, y), kept) }
            else if x.kind == Kind::Infinity || y.kind == Kind::Zero { (env.invalid(), kept) }
            else {
                if x.denormal || y.denormal { env.flags |= DENORMAL; }
                let gap = x.exp - y.exp;
                if y.kind == Kind::Infinity {
                    if self.settle(env, false) { self.set(0, register(x)); } else { self.status |= kept; }
                    return;
                }
                if x.kind == Kind::Zero || gap < -1 || gap < 0 && !nearest { (x, 0) }
                else if gap >= 64 {
                    // A partial reduction: the program runs it again.
                    let step = 32 | gap % 32;
                    let rest = shifted_remainder(x.mant, step, y.mant).1;
                    (Num::finite(x.sign, x.exp - step, rest), C2)
                } else {
                    let (mut quotient, mut rest) = if gap < 0 { (0, x.mant) } else { shifted_remainder(x.mant, gap, y.mant) };
                    let mut sign = x.sign;
                    let exp = if gap < 0 { x.exp } else { y.exp };
                    if nearest {
                        // Below, the rest counts half units of the divisor.
                        let half = if gap < 0 { u128::from(rest) } else { u128::from(rest) * 2 };
                        let whole = u128::from(y.mant);
                        if half > whole || half == whole && quotient & 1 != 0 {
                            quotient += 1;
                            sign = !sign;
                            rest = if gap < 0 { (2 * whole - u128::from(rest)) as u64 } else { (whole - u128::from(rest)) as u64 };
                        }
                    }
                    let value = if rest == 0 { Num::zero(x.sign) } else { Num::finite(sign, exp, rest) };
                    let bit = |n: u64, code| if quotient >> n & 1 != 0 { code } else { 0 };
                    (value, bit(0, C1) | bit(1, C3) | bit(2, C0))
                }
            };
        let value = if value.kind == Kind::Finite {
            let mut whole = Env::x87(self.control | 0x300);
            let value = whole.finish(value.sign, value.exp, u128::from(value.mant) << 64);
            env.flags |= whole.flags;
            value
        } else { value };
        let done = self.settle(env, false);
        if done { self.set(0, register(value)); }
        self.status |= if done { codes } else { kept };
    }
}

/// `a * 2^shift` divided by `b`: the low bits of the quotient, the rest.
fn shifted_remainder(a: u64, shift: i32, b: u64) -> (u64, u64) {
    let value = u128::from(a) << shift;
    ((value / u128::from(b)) as u64, (value % u128::from(b)) as u64)
}

fn wide(env: &mut Env, value: Wide) -> Num {
    let (sign, exp, mant) = value.parts();
    env.finish(sign, exp, mant)
}

fn scale(env: &mut Env, x: Num, y: Num) -> Num {
    if Env::special(x, y) { return env.propagate(x, y); }
    if y.kind == Kind::Infinity {
        if matches!((x.kind, y.sign), (Kind::Zero, false) | (Kind::Infinity, true)) { return env.invalid(); }
        if x.denormal { env.flags |= DENORMAL; }
        return if y.sign { Num::zero(x.sign) } else { Num::infinity(x.sign) };
    }
    if x.denormal || y.denormal { env.flags |= DENORMAL; }
    if x.kind != Kind::Finite { return x; }
    let by = if y.kind != Kind::Finite || y.exp < 0 { 0 } else if y.exp > 16 { 1 << 17 } else { (y.mant >> (63 - y.exp)) as i32 };
    let exp = x.exp + if y.sign { -by } else { by };
    let value = env.finish(x.sign, exp, u128::from(x.mant) << 64);
    // Too far even for the exponent an unmasked exception delivers.
    let value = match env.unmasked() & (OVERFLOW | UNDERFLOW) {
        OVERFLOW if exp > 16383 + 24576 => Num::infinity(x.sign),
        UNDERFLOW if exp < -16382 - 24576 => Num::zero(x.sign),
        _ => return value,
    };
    env.flags |= INEXACT;
    env.up = value.kind == Kind::Infinity;
    value
}

/// `y * log2(x)`, or `y * log2(1 + x)`.
fn logarithm(env: &mut Env, x: Num, y: Num, plus_one: bool) -> Num {
    if Env::special(x, y) { return env.propagate(x, y); }
    if plus_one {
        if x.kind == Kind::Infinity && (x.sign || y.kind == Kind::Zero) { return env.invalid(); }
        if x.kind == Kind::Zero && y.kind == Kind::Infinity { return env.invalid(); }
        if x.denormal || y.denormal { env.flags |= DENORMAL; }
        let sign = x.sign != y.sign;
        if x.kind == Kind::Infinity || y.kind == Kind::Infinity { return Num::infinity(sign); }
        if x.kind == Kind::Zero || y.kind == Kind::Zero { return Num::zero(sign); }
        // Beyond the interval the result is undefined.
        if x.exp >= 0 { return if x.sign { y } else { wide(env, transcend::log2(x).mul(Wide::new(y))) }; }
        return wide(env, transcend::log2_1p(x).mul(Wide::new(y)));
    }
    if x.kind == Kind::Zero {
        if y.kind == Kind::Zero { return env.invalid(); }
        if y.kind != Kind::Infinity { env.flags |= ZERO_DIVIDE; }
        return Num::infinity(!y.sign);
    }
    let one = x.kind == Kind::Finite && x.exp == 0 && x.mant == 1 << 63;
    if x.sign || one && y.kind == Kind::Infinity || x.kind == Kind::Infinity && y.kind == Kind::Zero {
        return env.invalid();
    }
    if x.denormal || y.denormal { env.flags |= DENORMAL; }
    let below = x.kind == Kind::Finite && x.exp < 0;
    let sign = y.sign != below;
    if x.kind == Kind::Infinity || y.kind == Kind::Infinity { return Num::infinity(sign); }
    if one { return Num::zero(y.sign); }
    if y.kind == Kind::Zero { return Num::zero(sign); }
    wide(env, transcend::log2(x).mul(Wide::new(y)))
}

fn arctangent(env: &mut Env, y: Num, x: Num) -> Num {
    if Env::special(x, y) { return env.propagate(x, y); }
    if x.denormal || y.denormal { env.flags |= DENORMAL; }
    // Eighths of a turn towards the point.
    let eighths = match (y.kind, x.kind) {
        (Kind::Zero, _) | (Kind::Finite, Kind::Infinity) => if x.sign { 4 } else { 0 },
        (Kind::Infinity, Kind::Infinity) => if x.sign { 3 } else { 1 },
        (Kind::Infinity, _) | (_, Kind::Zero) => 2,
        _ => return wide(env, transcend::angle(y, x)),
    };
    if eighths == 0 { return Num::zero(y.sign); }
    let angle = match eighths { 1 => PI.scale(-2), 2 => PI.scale(-1), 4 => PI, _ => PI.add(PI.scale(-2).negate()) };
    wide(env, if y.sign { angle.negate() } else { angle })
}

#[cfg(all(test, target_arch = "x86_64", target_os = "linux"))]
#[path = "../../../test/unit/arch/x86/x87.rs"]
mod tests;
