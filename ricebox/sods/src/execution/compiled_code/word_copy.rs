//! Execute one authorized physical span at a time. A cut, refusal or split
//! operand uses the original instruction order with the same memory authority.
use super::{Cpu, Memory, SpanIndex};
use crate::{cpu::ZF, memory::{CommittedWrite, Fault}, compiler::wasm::word_copy::{Transfer, WordCopy}, cpu::decode::{Alu, Width}};

struct Run<'a> {
    cpu: &'a mut Cpu,
    shape: WordCopy,
    entry: u64,
    left: u32,
    phase: usize,
    last: u64,
}

impl Run<'_> {
    fn pc(&self, phase: usize) -> u64 {
        self.entry.wrapping_add(u64::from(self.shape.offsets[phase]))
    }

    fn commit(&mut self, last: usize, next: usize, cost: u32) {
        self.left -= cost;
        self.last = self.pc(last);
        self.phase = next;
        self.cpu.pc = self.pc(next);
    }

    fn advance(&mut self, register: u8, writes_flags: bool, prior: u64) {
        let r = usize::from(register);
        let before = self.cpu.registers[r].wrapping_add(8 * prior);
        self.cpu.registers[r] = if writes_flags {
            self.cpu.arithmetic(Alu::Add, Width::Qword, before, 8)
        } else {
            before.wrapping_add(8)
        };
    }

    fn full_laps(&mut self, memory: &mut Memory, index: &mut SpanIndex) -> bool {
        let s = self.shape;
        let src = self.cpu.registers[s.source as usize];
        let dst = self.cpu.registers[s.destination as usize];
        let count = self.cpu.registers[s.counter as usize] & s.width.mask();
        // A zero counter takes at least 2^32 laps to stop, more than the
        // current grant can cover. Each proof stops at both page edges.
        let grant = self.left / 6;
        let limit = if count == 0 { grant } else { count.min(u64::from(grant)) as u32 };
        let Some((laps, last)) = memory.copy_words(src, dst, limit, index) else {
            return false;
        };
        self.cpu.registers[s.scratch as usize] = last;
        let prior = u64::from(laps) - 1;
        // All stores have succeeded. Recreate the final lap's pointer
        // updates in order: DEC preserves CF from the last ADD, or the
        // incoming CF when both advances are LEA.
        for step in s.transfer {
            if let Transfer::Advance { register, writes_flags } = step {
                self.advance(register, writes_flags, prior);
            }
        }
        let remaining = self.cpu.arithmetic(Alu::Dec, s.width, count.wrapping_sub(prior), 1);
        self.cpu.registers[s.counter as usize] = remaining;
        self.commit(5, if remaining == 0 { 6 } else { 0 }, laps * 6);
        true
    }

    fn run(&mut self, memory: &mut Memory, index: &mut SpanIndex) -> Result<(), Fault> {
        let s = self.shape;
        while self.left != 0 && self.phase < 6 {
            if self.phase == 0 && self.left >= 12 && self.full_laps(memory, index) {
                continue;
            }
            let next = match self.phase {
                0 => {
                    let src = self.cpu.registers[s.source as usize];
                    self.cpu.registers[s.scratch as usize] = memory.read(src, 8)?;
                    1
                }
                1..=3 => {
                    match s.transfer[self.phase - 1] {
                        Transfer::Store => {
                            let dst = self.cpu.registers[s.destination as usize];
                            let word = self.cpu.registers[s.scratch as usize];
                            let committed = memory.write_with_disposition(dst, 8, word, index)?;
                            if matches!(committed, CommittedWrite::RevokedDependencies) {
                                // This store revoked dependencies. Resume at its actual successor.
                                self.commit(self.phase, self.phase + 1, 1);
                                break;
                            }
                        }
                        Transfer::Advance { register, writes_flags } =>
                            self.advance(register, writes_flags, 0),
                    }
                    self.phase + 1
                }
                4 => {
                    let r = s.counter as usize;
                    self.cpu.registers[r] = self.cpu.arithmetic(Alu::Dec, s.width, self.cpu.registers[r], 1);
                    5
                }
                _ => if self.cpu.flags & ZF != 0 { 6 } else { 0 },
            };
            self.commit(self.phase, next, 1);
        }
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) fn execute(frame: &mut super::CallFrame, budget: u32, shape: WordCopy) -> u32 {
    let phase = frame.scratch as u32 as usize;
    if budget == 0 || phase >= 6 || !frame.single_mapping {
        return 0;
    }
    let memory = unsafe { &mut *frame.memory };
    let cpu = unsafe { &mut *frame.cpu };
    if !memory.local_read_scope() || cpu.flags & ((1 << 8) | (1 << 18)) != 0 {
        return 0;
    }
    let entry = cpu.pc.wrapping_sub(u64::from(shape.offsets[phase]));
    let mut run = Run { cpu, shape, entry, left: budget, phase, last: 0 };
    frame.fault = run.run(memory, unsafe { &mut *frame.index }).err().map(crate::execution::runtime::Stop::Fault);
    frame.last_pc = run.last;
    budget - run.left
}

#[cfg(test)]
#[path = "../../../test/unit/execution/compiled_code/word_copy.rs"]
mod tests;
