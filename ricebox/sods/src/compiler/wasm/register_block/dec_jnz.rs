//! A register recurrence followed by DEC and JNZ. Count complete laps only
//! when the body leaves the counter intact. Reads need its per-lap value.
use super::*;
mod newton;

pub(in crate::compiler::wasm) struct DecLatch<'a> {
    body: &'a [Operation],
    producer: RegisterArithmetic,
    width: Width,
    counter: u32,
    independent: bool,
    lap_cost: i32,
}

fn gpr(operand: Operand) -> Option<u32> {
    match operand {
        Operand::Register(r) if !r.high && r.index < 16 => Some(REGS + u32::from(r.index)),
        _ => None,
    }
}

// A Qword ADD/SUB lap is affine over Z/(2^64). Keep one literal column
// and stage every output before updating the register tuple.
const MAX_REGS: usize = 4;
type Matrix = [[u64; MAX_REGS + 1]; MAX_REGS];

struct AffineLap {
    regs: [u32; MAX_REGS],
    len: usize,
    map: Matrix,
}

impl AffineLap {
    #[inline(never)]
    fn from_lap(latch: &DecLatch<'_>) -> Option<Self> {
        let mut lap = Self { regs: [0; MAX_REGS], len: 0, map: [[0; MAX_REGS + 1]; MAX_REGS] };
        let ops = || latch.arithmetic().chain([latch.producer]);
        for op in ops() {
            for operand in [op.dst, op.src] {
                let Operand::Register(_) = operand else { continue };
                let reg = gpr(operand)?;
                if !lap.regs[..lap.len].contains(&reg) {
                    *lap.regs.get_mut(lap.len)? = reg;
                    lap.map[lap.len][lap.len] = 1;
                    lap.len += 1;
                }
            }
        }
        for op in ops() {
            let index = |v| lap.regs[..lap.len].iter().position(|&r| Some(r) == gpr(v));
            let dst = index(op.dst)?;
            let (row, literal) = match op.src {
                Operand::Immediate(v) => ([0; MAX_REGS + 1], v),
                src => (lap.map[index(src)?], 0),
            };
            let dst = &mut lap.map[dst];
            let apply = if op.op != Alu::Sub { u64::wrapping_add } else { u64::wrapping_sub };
            for (dst, src) in dst.iter_mut().zip(row) {
                *dst = apply(*dst, src);
            }
            dst[MAX_REGS] = apply(dst[MAX_REGS], literal);
        }
        Some(lap)
    }

    #[inline(never)]
    fn square(&mut self) {
        let old = self.map;
        for row in 0..self.len {
            for col in 0..=MAX_REGS {
                let base = if col == MAX_REGS { old[row][col] } else { 0 };
                self.map[row][col] = (0..self.len).fold(base, |v, k| {
                    v.wrapping_add(old[row][k].wrapping_mul(old[k][col]))
                });
            }
        }
    }

    #[inline(never)]
    fn emit_power(&self, b: &mut Bytes) {
        const TEMPS: [u32; MAX_REGS] = [A, B, RESULT, CARRY];
        for (row, &temp) in self.map[..self.len].iter().zip(&TEMPS) {
            let c = row[MAX_REGS];
            let mut has_value = c != 0;
            if has_value {
                b.i64(c);
            }
            for (&reg, &coefficient) in self.regs[..self.len].iter().zip(row) {
                if coefficient == 0 {
                    continue;
                }
                b.local(reg);
                if coefficient != 1 {
                    b.i64(coefficient);
                    b.op(0x7e); // i64.mul
                }
                if has_value {
                    b.op(0x7c);
                }
                has_value = true;
            }
            if !has_value {
                b.i64(0);
            }
            b.set(temp);
        }
        for (&temp, &reg) in TEMPS.iter().zip(&self.regs[..self.len]) {
            b.local(temp);
            b.set(reg);
        }
    }

    fn power_policy(&self, cost: i32, payload_ops: usize) -> (u32, u32) {
        let bits = u32::BITS - (u32::MAX / cost as u32).leading_zeros();
        // Charge the dense worst case for every power against the direct
        // payload. The final lap is always executed to recover exact flags.
        let threshold = (bits as usize * (4 * self.len * self.len + 4 * self.len + 6))
            .div_ceil(payload_ops) as u32;
        (bits, threshold)
    }

    #[inline(never)]
    fn emit(mut self, b: &mut Bytes, trips: u32, cost: i32, payload_ops: usize) {
        let (bits, threshold) = self.power_policy(cost, payload_ops);
        b.local(trips);
        b.op(0xa7);
        b.i32(threshold as i32);
        b.op(0x4b); // i32.gt_u
        b.op(0x04);
        b.byte(0x40);
        for bit in 0..bits {
            b.local(trips);
            b.i64(1);
            b.op(0x7d);
            b.i64(1 << bit);
            b.op(0x83);
            b.op(0x50);
            b.op(0x45);
            b.op(0x04);
            b.byte(0x40);
            self.emit_power(b);
            b.op(0x0b);
            self.square();
        }
        b.op(0x05); // else: the same short, exact payload
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HandoffCountdown {
    register: u8,
    width: Width,
    compile_threshold: u32,
    // x86 CMP r32/r64 encodes at most a sign-extended imm32.
    exit_compare: Option<i32>,
}

#[cfg(any(test, target_arch = "wasm32"))]
impl HandoffCountdown {
    pub(super) fn guarded(register: u8, width: Width, exit_compare: Option<i32>) -> Self {
        // Even the shortest returning lap consumes DEC and JNZ. Use
        // the resident promotion floor, not a new branch-specific policy.
        Self { register, width, exit_compare, compile_threshold: (crate::execution::loop_observation::COLD_WORK / 2) as u32 }
    }

    pub(crate) fn should_compile(self, registers: &[u64; 16]) -> bool {
        let remaining = registers[self.register as usize] & self.width.mask();
        let floor = u64::from(self.compile_threshold);
        // Zero wraps on DEC, but a comparison before DEC can exit immediately.
        // Compare the unsigned distance to equality at guest width; the
        // natural stop wins if the decrement reaches zero before the guard.
        if let Some(imm) = self.exit_compare {
            let distance = remaining.wrapping_sub(imm as u64) & self.width.mask();
            if distance <= floor {
                return false;
            }
        }
        remaining == 0 || remaining > floor
    }
}

impl<'a> DecLatch<'a> {
    pub(super) fn recognize(loop_: &RegisterLoop<'a>) -> Option<Self> {
        let (last, body) = loop_.operations.split_last()?;
        // Transparent steps between the last producer and DEC preserve CF.
        let producer_at = body.iter().rposition(|op| {
            !preserves_registers_and_flags(op.rule.instruction)
        })?;
        let producer = &body[producer_at];
        let earlier = &body[..producer_at];
        let Instruction::Alu(
            Alu::Dec,
            width @ (Width::Qword | Width::Dword),
            dst,
            Operand::Immediate(1),
        ) = last.rule.instruction else {
            return None;
        };
        if loop_.condition != 5 {
            return None;
        }
        let counter = gpr(dst)?;
        let mut independent = true;
        for op in body {
            // The lap cost still includes every original retirement.
            if preserves_registers_and_flags(op.rule.instruction) {
                continue;
            }
            let op = RegisterArithmetic::from(op);
            // An isolated INC preserves incoming carry; mixing it with
            // ADD/SUB would require a separate preceding carry producer.
            let increment = body.len() == 1 && op.op == Alu::Inc
                && matches!(op.src, Operand::Immediate(1)) && gpr(op.dst)? != counter;
            if !increment && !matches!(op.op, Alu::Add | Alu::Sub) {
                return None;
            }
            independent &= gpr(op.dst)? != counter;
            if !matches!(op.src, Operand::Immediate(_)) {
                independent &= gpr(op.src)? != counter;
            }
        }
        Some(Self {
            body: earlier,
            producer: RegisterArithmetic::from(producer),
            width,
            counter,
            independent,
            lap_cost: (loop_.operations.len() + 1) as i32,
        })
    }

    // A 32-bit register write zeroes the high half even when the payload
    // has just written the same GPR. Never narrow before the guest DEC.
    fn truncate(&self, b: &mut Bytes) {
        if self.width == Width::Dword {
            b.op(0xa7); // i32.wrap_i64
            b.op(0xad); // i64.extend_i32_u
        }
    }

    pub(in crate::compiler::wasm) fn for_entry(ops: &'a [Operation]) -> Option<Self> {
        let chain = RegisterLoop::from_operations(ops.first()?.pc, ops)?;
        Self::recognize(&chain)
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub(super) fn handoff_minimum(&self) -> Option<HandoffCountdown> {
        // Keep the old admission floor for existing linked plans. Only a
        // certified polynomial may extend this to a new register shape.
        let compile_threshold = if self.independent
            && let Some(affine) = AffineLap::from_lap(self)
        {
            affine.power_policy(self.cost(), self.arithmetic().count() + 1).1
        } else {
            newton::handoff_floor(self)?
        };
        Some(HandoffCountdown {
            register: (self.counter - REGS) as u8,
            width: self.width,
            compile_threshold,
            exit_compare: None,
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn demand(&self) -> Option<CountdownDemand> {
        self.independent.then_some(CountdownDemand {
            counter: (self.counter - REGS) as u8,
            width: self.width,
            lap_work: self.lap_cost as u64,
        })
    }

    fn cost(&self) -> i32 {
        self.lap_cost
    }

    pub(in crate::compiler::wasm) fn eligible(&self, b: &mut Bytes, grant: u32) {
        let n = self.cost();
        // Traced instructions and a short grant need exact observation points.
        b.local(FLAGS);
        b.i64(1 << 8);
        b.op(0x83);
        b.op(0x50);
        b.local(grant);
        b.i32(n);
        b.op(0x4f); // i32.ge_u
        b.op(0x71);
    }

    fn arithmetic(&self) -> impl Iterator<Item = RegisterArithmetic> + '_ {
        self.body.iter().filter_map(|op| {
            (!preserves_registers_and_flags(op.rule.instruction))
                .then(|| RegisterArithmetic::from(op))
        })
    }

    fn payload(&self, b: &mut Bytes, last: bool) {
        let direct = |b: &mut Bytes, op: RegisterArithmetic| {
            b.value(op.dst, Width::Qword);
            b.value(op.src, Width::Qword);
            b.op(if op.op == Alu::Sub { 0x7d } else { 0x7c });
            b.set(gpr(op.dst).expect("verified register destination"));
        };
        for op in self.body {
            if !preserves_registers_and_flags(op.rule.instruction) {
                direct(b, RegisterArithmetic::from(op));
            }
        }
        if last {
            self.producer.emit(b, 0);
        } else {
            direct(b, self.producer);
        }
    }

    // The stack supplies the number of groups; zero runs no payload.
    fn repeat(&self, b: &mut Bytes, group: usize) {
        const REMAINING: u32 = SCRATCH;
        b.op(0x22);
        b.u(REMAINING.into());
        b.op(0x04);
        b.byte(0x40);
        b.op(0x03);
        b.byte(0x40);
        for _ in 0..group {
            self.payload(b, false);
            if !self.independent {
                self.decrement(b);
            }
        }
        b.local(REMAINING);
        b.i32(1);
        b.op(0x6b);
        b.op(0x22);
        b.u(REMAINING.into());
        b.op(0x0d);
        b.u(0);
        b.op(0x0b);
        b.op(0x0b);
    }

    fn independent_laps(&self, b: &mut Bytes, hot: bool) {
        let n = self.cost();
        let trips = countdown_trips(b, self.counter, self.width, n);
        // An isolated constant step advances directly to the last lap
        // even for a maximum grant. The guest producer then supplies CF
        // (or leaves it intact for INC) at the exact stopping point.
        if self.body.is_empty() && let Operand::Immediate(step) = self.producer.src {
            let x = gpr(self.producer.dst).expect("verified accumulator");
            b.local(x);
            b.local(trips);
            b.i64(1);
            b.op(0x7d);
            b.i64(step);
            b.op(0x7e);
            b.op(if self.producer.op == Alu::Sub { 0x7d } else { 0x7c });
            b.set(x);
        } else {
            let affine = if hot { AffineLap::from_lap(self) } else { None };
            let has_affine = affine.is_some();
            if let Some(affine) = affine {
                affine.emit(b, trips, n, self.arithmetic().count() + 1);
            }
            b.local(trips);
            b.op(0xa7);
            b.i32(1);
            b.op(0x6b);
            self.repeat(b, 1);
            if has_affine {
                b.op(0x0b);
            }
        }

        self.finish_counted(b, trips);
    }

    fn decrement(&self, b: &mut Bytes) {
        b.local(self.counter);
        b.i64(1);
        b.op(0x7d);
        self.truncate(b);
        b.set(self.counter);
    }

    fn finish_counted(&self, b: &mut Bytes, trips: u32) {
        let n = self.cost();
        // Exactly one real producer survives to supply CF. Its temporaries
        // stay live through both debits, even on a one-lap grant.
        self.payload(b, true);
        if self.independent {
            b.local(self.counter);
            b.local(trips);
            b.op(0x7d);
            self.truncate(b);
            b.set(self.counter);
        } else {
            // Both prefix paths have already advanced the observed counter.
            self.decrement(b);
        }
        b.local(LEFT);
        b.local(trips);
        b.op(0xa7);
        b.i32(n);
        b.op(0x6c); // trips * n <= original LEFT
        b.op(0x6b);
        b.set(LEFT);
    }

    /// A reusable page bias proves ordinary RAM, with no outstanding
    /// watch on a store. Reserve a real final lap on both the counter
    /// and the grant. A short suffix can then observe its exact prefix.
    pub(in crate::compiler::wasm) fn middle(&self, b: &mut Bytes, bias: u32, period: Option<u32>) {
        if !self.independent { return; }
        let n = self.cost();
        b.0.extend([0x02, 0x40]);
        b.local(bias);
        b.op(0x45);
        b.reject();
        self.eligible(b, LEFT);
        b.op(0x45);
        b.reject();
        let trips = countdown_trips(b, self.counter, self.width, n);
        b.local(trips);
        b.op(0xa7);
        b.i32(1);
        b.op(0x6b);
        if let Some(p) = period {
            b.local(p);
            b.op(0x6e);
            b.local(p);
            b.op(0x6c);
        }
        b.i32(n);
        b.op(0x6c);
        b.op(0x22);
        b.u(INDEX.into());
        b.op(0x45);
        b.reject();
        // Keep the original scratch pointer and unpaid suffix on the
        // operand stack while the existing register solver uses its locals.
        b.local(SCRATCH);
        b.local(LEFT);
        b.local(INDEX);
        b.op(0x6b);
        b.local(INDEX);
        b.set(LEFT);
        self.emit_laps(b, true);
        self.publish(b);
        b.set(LEFT);
        b.set(SCRATCH);
        b.op(0x0b);
    }

    pub(in crate::compiler::wasm) fn laps(&self, b: &mut Bytes) {
        self.emit_laps(b, false);
    }

    // Dynamic regions have already earned a Hot request. Entry objects
    // use the same exact laps without eagerly emitting powers.
    fn emit_laps(&self, b: &mut Bytes, hot: bool) {
        let immediate = self.independent && self.body.is_empty()
            && matches!(self.producer.src, Operand::Immediate(_));
        if hot && !immediate && let Some(trips) = newton::emit(self, b) {
            self.finish_counted(b, trips);
            return;
        }
        if self.independent {
            self.independent_laps(b, hot);
            return;
        }
        let n = self.cost();
        b.op(0x03);
        b.byte(0x40);
        // A/B/RESULT keep the final ADD/SUB operands and result, even
        // when its destination or either input aliases the DEC register.
        self.payload(b, true);
        self.decrement(b);
        debit(b, n);
        b.local(self.counter);
        b.op(0x50);
        b.op(0x45); // JNZ
        b.local(LEFT);
        b.i32(n);
        b.op(0x4f);
        b.op(0x71);
        b.op(0x0d);
        b.u(0); // another whole lap
        b.op(0x0b);
    }

    pub(in crate::compiler::wasm) fn publish(&self, b: &mut Bytes) {
        self.producer.publish(b, CF);
        // Reconstruct the DEC input at its own width without a second DEC.
        b.local(self.counter);
        b.set(RESULT);
        b.local(self.counter);
        b.i64(1);
        b.op(0x7c);
        self.truncate(b);
        b.set(A);
        b.i64(1);
        b.set(B);
        publish_arithmetic(b, Alu::Dec, self.width, ARITHMETIC & !CF);
    }

    pub(super) fn emit(&self, b: &mut Bytes, loop_: &RegisterLoop<'_>, cursor: bool) {
        self.eligible(b, LEFT);
        if cursor {
            // An interior resume must complete the exact suffix before
            // the original taken edge can rejoin this fast header.
            b.local(INDEX);
            b.op(0x45);
            b.op(0x71);
        }
        b.op(0x04);
        b.byte(0x40);
        self.emit_laps(b, true);

        // Only a taken edge with a nonempty short grant can drop through.
        // A cut after a neutral first step still sees the prior DEC flags.
        let exposes_flags = preserves_registers_and_flags(loop_.operations[0].rule.instruction);
        if exposes_flags {
            self.publish(b);
        }
        b.local(self.counter);
        b.op(0x50);
        b.local(LEFT);
        b.op(0x45);
        b.op(0x72);
        b.op(0x04);
        b.byte(0x40);
        if !exposes_flags {
            self.publish(b);
        }
        b.location(loop_.branch_pc, loop_.begin);
        b.set(LAST);
        b.location(loop_.fallthrough, loop_.begin);
        b.local(START);
        b.local(self.counter);
        b.op(0x50);
        b.op(0x1b);
        b.set(PC);
        b.op(0x0c);
        b.u(2); // shared architectural exit, preserving any surplus grant
        b.op(0x0b);
        b.op(0x0b);
    }
}


#[cfg(test)]
mod handoff_tests {
    use super::*;

    #[test]
    fn countdown_admission_respects_the_guest_counter_width() {
        let dword = HandoffCountdown { register: 1, width: Width::Dword, compile_threshold: 624, exit_compare: None };
        let qword = HandoffCountdown { width: Width::Qword, ..dword };
        let mut regs = [0; 16];
        for counter in [0, 1, 624, 625, 0x1_0000_0001, 0x1_0000_0270, u64::MAX] {
            regs[1] = counter;
            assert_eq!(dword.should_compile(&regs), counter as u32 == 0 || counter as u32 > 624);
            assert_eq!(qword.should_compile(&regs), counter == 0 || counter > 624);
        }
    }

    #[test]
    fn an_early_comparison_limits_both_first_admission_and_retries() {
        for width in [Width::Dword, Width::Qword] {
            let mask = width.mask();
            for immediate in [0, 3, 10000, -1, i32::MIN, i32::MAX] {
                let countdown = HandoffCountdown::guarded(1, width, Some(immediate));
                let floor = u64::from(countdown.compile_threshold);
                let stop = immediate as u64 & mask;
                for counter in [
                    0, 1, floor, floor + 1, stop, stop.wrapping_add(floor),
                    stop.wrapping_add(floor + 1), 0x1_0000_0003, u64::MAX,
                ] {
                    let mut regs = [0; 16];
                    regs[1] = counter;
                    let mut c = counter & mask;
                    let enough = (0..=floor).all(|lap| {
                        let continues = (lap == 0 || c != 0) && c != stop;
                        c = c.wrapping_sub(1) & mask;
                        continues
                    });
                    assert_eq!(countdown.should_compile(&regs), enough);
                }
            }
        }
    }
}
