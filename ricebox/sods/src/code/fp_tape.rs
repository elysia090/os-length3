//! Run exact typed operations from the current executable version. Keep the
//! loop state local and report one last instruction and one exact budget cut.
use crate::{
    cpu::{Cpu, ZF},
    region::Plan,
    tier::fp_tape::{Shape, Step},
    x86::Alu,
};
use super::{CallFrame, fp_math};

pub(super) struct Tape {
    shape: Shape,
    steps: Box<[(u64, Step)]>,
    dec: u64,
    branch: u64,
}
struct Position {
    ordinal: usize,
    left: u32,
    count: u64,
    zf: bool,
    before_dec: Option<u64>,
    last_pc: u64,
    mxcsr: u32,
}

impl Position {
    fn laps(&self, stride: u32) -> u32 {
        let available = self.left / stride;
        if self.count == 0 { available } else { self.count.min(u64::from(available)) as u32 }
    }

    fn complete_laps(&mut self, done: u32, stride: u32, mask: u64, branch: u64) {
        self.before_dec = Some(self.count.wrapping_sub(u64::from(done) - 1) & mask);
        self.count = self.count.wrapping_sub(u64::from(done)) & mask;
        self.zf = self.count == 0;
        self.left -= done * stride;
        self.last_pc = branch;
        if self.zf { self.ordinal = stride as usize; }
    }
}

impl Tape {
    #[cold]
    #[inline(never)]
    pub(super) fn new(plan: &Plan, shape: Shape) -> Self {
        let n = plan.operations.len() - 2;
        let (body, close) = plan.operations.split_at(n);
        let steps = body.iter().map(|o| (o.pc, Step::decode(o.rule.instruction).unwrap())).collect();
        Self { shape, steps, dec: close[0].pc, branch: close[1].pc }
    }

    fn pc(&self, ordinal: usize) -> u64 {
        match ordinal.checked_sub(self.steps.len()) {
            None => self.steps[ordinal].0,
            Some(0) => self.dec,
            Some(1) => self.branch,
            _ => self.shape.exit,
        }
    }

    fn step<const FAST: bool>(state: &mut [u128;16], status: &mut u32, op: Step) -> bool {
        match op {
            Step::Float { op, dst, src } => {
                let a = state[dst as usize];
                let b = state[src as usize] as u64;
                let result = if FAST {
                    fp_math::native_nearest_interior(a as u64, b, op)
                } else {
                    let Some((result, inexact)) = fp_math::scalar_math(a as u64, b, op, *status) else {
                        return false;
                    };
                    if inexact {
                        if *status & (1 << 12) == 0 { return false; }
                        *status |= 1 << 5;
                    }
                    Some(result)
                };
                let Some(result) = result else { return false; };
                state[dst as usize] = (a & !(u64::MAX as u128)) | u128::from(result);
            }
            Step::Packed { dst, src, opcode, swap } => {
                let (a, b) = if swap { (src,dst) } else { (dst,src) };
                let (a,b) = (state[a as usize], state[b as usize]);
                let value = match opcode {
                    0x4e => a & b,
                    0x4f => a & !b,
                    0x50 => a | b,
                    0x51 => a ^ b,
                    0xae | 0xb1 => {
                        let mut out = 0u128;
                        for shift in [0, 32, 64, 96] {
                            let (a, b) = ((a >> shift) as u32, (b >> shift) as u32);
                            let v = if opcode == 0xae { a.wrapping_add(b) } else { a.wrapping_sub(b) };
                            out |= u128::from(v) << shift;
                        }
                        out
                    }
                    _ => return false,
                };
                state[dst as usize] = value;
            }
            Step::Shuffle { dst, src, control } => {
                let a = state[src as usize];
                let mut out = 0u128;
                for lane in 0..4 {
                    let from = (control >> (2 * lane)) & 3;
                    out |= u128::from((a >> (32 * from)) as u32) << (32 * lane);
                }
                state[dst as usize] = out;
            }
            Step::FromI32 { .. } => unreachable!("integer conversion uses the exact generated register body"),

        }
        true
    }

    fn full<const FAST: bool>(&self, state: &mut [u128;16], status: &mut u32, laps: u32)
        -> (u32, Option<usize>)
    {
        // A one-operation tape can prove a whole serial/constant/exact
        // prefix before entering the ordinary step loop. It still uses the
        // same grant cursor and single architectural publish as mixed code.
        if let [(_, Step::Float { op, dst, src })] = self.steps.as_ref() {
            let dst = *dst as usize;
            let src = *src as usize;
            let old = state[dst];
            let Some((value, done, inexact)) =
                fp_math::scalar_batch(old as u64, state[src] as u64, *op, dst == src, laps, *status)
            else { return (0, Some(0)); };
            if inexact { *status |= 1 << 5; }
            state[dst] = (old & !(u64::MAX as u128)) | u128::from(value);
            return (done, None);
        }
        let mut completed = 0;
        while completed < laps {
            for (i, &(_, op)) in self.steps.iter().enumerate() {
                if !Self::step::<FAST>(state, status, op) {
                    return (completed, Some(i));
                }
            }
            completed += 1;
            // Switch on the next actual lap without publishing the partial state.
            if !FAST && fp_math::nearest_sticky(*status) { break; }
        }
        (completed, None)
    }

    #[inline(never)]
    fn grant(&self, cpu: &mut Cpu, budget: u32, ordinal: usize) -> (u32, u64) {
        let body = self.steps.len();
        let width = (body + 2) as u32;
        if ordinal >= width as usize || self.pc(ordinal) != cpu.pc || cpu.flags & (1<<8) != 0 {
            return (0,0);
        }
        let counter = self.shape.counter as usize;
        let mask = self.shape.width.mask();
        let mut position = Position {
            ordinal,
            left: budget,
            count: cpu.registers[counter] & mask,
            zf: cpu.flags & ZF != 0,
            before_dec: None,
            last_pc: 0,
            mxcsr: cpu.mxcsr,
        };
        let mut prefix = None;
        if ordinal == 0 && budget >= width
            && let [(_, Step::Float { op, dst, src })] = self.steps.as_ref()
        {
            // A singleton needs only two low lanes. Do not create 16 vector
            // locals or materialize the invariant source for a whole grant.
            let dst = *dst as usize;
            let src = *src as usize;
            let read = |i: usize| u64::from_le_bytes(cpu.vectors[i][..8].try_into().unwrap());
            let Some((value, done, inexact)) = fp_math::scalar_batch(
                read(dst), read(src), *op, dst == src, position.laps(width), position.mxcsr,
            ) else { return (0,0); };
            if inexact { position.mxcsr |= 1 << 5; }
            position.complete_laps(done, width, mask, self.branch);
            if position.left == 0 || position.ordinal == width as usize {
                cpu.vectors[dst][..8].copy_from_slice(&value.to_le_bytes());
                return self.publish(cpu, budget, position);
            }
            // If the proof stops early or the grant has an incomplete lap,
            // pass the exact proven prefix into the ordinary cursor once.
            prefix = Some((dst, value));
        }
        self.grant_fields(cpu, budget, position, prefix)
    }

    #[cold]
    #[inline(never)]
    fn grant_fields(&self, cpu: &mut Cpu, budget: u32, mut p: Position, prefix: Option<(usize, u64)>)
        -> (u32, u64)
    {
        let body = self.steps.len();
        let width = (body + 2) as u32;
        let mask = self.shape.width.mask();
        let mut fields = [0u128; 16];
        for (i, value) in fields.iter_mut().enumerate() {
            if self.shape.live & (1 << i) != 0 {
                *value = u128::from_le_bytes(cpu.vectors[i]);
            }
        }
        if let Some((dst, low)) = prefix {
            fields[dst] = (fields[dst] & !(u64::MAX as u128)) | u128::from(low);
        }
        while p.left != 0 && p.ordinal < width as usize {
            if p.ordinal == 0 && p.left >= width {
                let laps = p.laps(width);
                let (done, cut) = if fp_math::nearest_sticky(p.mxcsr) {
                    self.full::<true>(&mut fields, &mut p.mxcsr, laps)
                } else {
                    self.full::<false>(&mut fields, &mut p.mxcsr, laps)
                };
                if done != 0 {
                    p.complete_laps(done, width, mask, self.branch);
                    if p.zf { break; }
                }
                if let Some(cut) = cut {
                    if cut != 0 {
                        p.last_pc = self.pc(cut - 1);
                        p.left -= cut as u32;
                    }
                    p.ordinal = cut;
                    break;
                }
                continue;
            }
            let ordinal = p.ordinal;
            p.ordinal = if ordinal < body {
                if !Self::step::<false>(&mut fields, &mut p.mxcsr, self.steps[ordinal].1) { break; }
                ordinal + 1
            } else if ordinal == body {
                p.before_dec = Some(p.count);
                p.count = p.count.wrapping_sub(1) & mask;
                p.zf = p.count == 0;
                ordinal + 1
            } else if p.zf { width as usize } else { 0 };
            p.last_pc = self.pc(ordinal);
            p.left -= 1;
        }
        if budget != p.left {
            for (i, value) in fields.into_iter().enumerate() {
                if self.shape.written & (1 << i) != 0 {
                    cpu.vectors[i] = value.to_le_bytes();
                }
            }
        }
        self.publish(cpu, budget, p)
    }

    fn publish(&self, cpu: &mut Cpu, budget: u32, p: Position) -> (u32, u64) {
        let retired = budget - p.left;
        if retired != 0 {
            // None of these instructions changes arithmetic flags except DEC;
            // its last original operand determines all defined flags but CF.
            if let Some(before) = p.before_dec {
                cpu.registers[self.shape.counter as usize] = cpu.arithmetic(Alu::Dec, self.shape.width, before, 1);
            }
            cpu.mxcsr = p.mxcsr;
            cpu.pc = self.pc(p.ordinal);
        }
        (retired,p.last_pc)
    }

}

#[cold]
#[inline(never)]
pub(super) fn execute(frame: &mut CallFrame, budget: u32) -> u32 {
    if budget == 0 { return 0; }
    let Some(tape) = frame.version.fp_tape.as_deref() else { return 0 };
    let memory = unsafe { &*frame.memory };
    if !memory.local_read_scope() { return 0; }
    let cpu = unsafe { &mut *frame.cpu };
    let (retired, last) = tape.grant(cpu, budget, frame.scratch as u32 as usize);
    frame.last_pc = last;
    retired
}

/// Publish a generated span once, then finish the real residual grant, if
/// any, through the same typed tape. Refusal does not consume its FP step.
#[cold]
#[inline(never)]
pub(super) fn complete(frame: &mut CallFrame, packed: u64, reason: u64) -> u32 {
    let Some(tape) = frame.version.fp_tape.as_deref() else { return 0 };
    let cpu = unsafe { &mut *frame.cpu };
    let budget = (packed >> 32) as u32;
    let done = packed as u32;
    let width = tape.steps.len() as u32 + 2;
    let cut = if reason == 1 { None } else {
        let Some(cut) = reason.checked_sub(2).and_then(|x| usize::try_from(x).ok()) else {
            return 0;
        };
        if cut >= tape.steps.len() { return 0; }
        Some(cut)
    };
    let Some(mut used) = done.checked_mul(width).and_then(|n| n.checked_add(cut.unwrap_or(0) as u32))
        .filter(|&n| n <= budget) else { return 0 };
    let counter = tape.shape.counter as usize;
    let mask = tape.shape.width.mask();
    let count = cpu.registers[counter] & mask;
    if cpu.pc != tape.pc(0) || !fp_math::nearest_sticky(cpu.mxcsr) || cpu.flags & (1<<8) != 0
        || (count != 0 && (u64::from(done) > count || (u64::from(done)==count && cut.is_some())))
    {
        return 0;
    }
    let mut last = 0;
    let mut end = false;
    if done != 0 {
        let before = count.wrapping_sub(u64::from(done) - 1) & mask;
        cpu.registers[counter] = cpu.arithmetic(Alu::Dec, tape.shape.width, before, 1);
        last = tape.branch;
        end = cpu.registers[counter] == 0;
    }
    if let Some(cut) = cut {
        if cut != 0 { last = tape.pc(cut - 1); }
        cpu.pc = tape.pc(cut);
    } else if end {
        cpu.pc = tape.shape.exit;
    } else if used < budget {
        let (suffix, at) = tape.grant(cpu,budget-used,0);
        if suffix != 0 { last = at; }
        used += suffix;
    }
    frame.last_pc = last;
    used
}
