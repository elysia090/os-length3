//! Walk an authorized page at a time without returning to the dispatcher.
//! Full laps publish their exact final flags. A split word or short grant
//! follows the identical instruction order until the next complete lap.
use super::{CallFrame, Cpu, Memory};
use crate::{memory::Fault, compiler::wasm::word_fold::{Step, WordFold}, cpu::decode::{Alu, Width}};

struct Run<'a> {
    cpu: &'a mut Cpu,
    shape: WordFold,
    entry: u64,
    left: u32,
    phase: usize,
    last: u64,
}

impl Run<'_> {
    fn pc(&self, phase: usize) -> u64 {
        self.entry.wrapping_add(u64::from(self.shape.offsets[phase]))
    }

    fn retire(&mut self, next: usize) {
        self.left -= 1;
        self.last = self.pc(self.phase);
        self.phase = next;
        self.cpu.pc = self.pc(next);
    }

    fn full_laps(&mut self, memory: &Memory) -> Result<bool, Fault> {
        let pointer = self.shape.pointer as usize;
        let counter = self.shape.counter as usize;
        let start = self.cpu.registers[pointer];
        let count = self.cpu.registers[counter] & self.shape.width.mask();
        let grant_laps = self.left / 5;
        let laps = if count == 0 { grant_laps } else { u64::from(grant_laps).min(count) as u32 };
        let Some((accumulated, last_word, words)) = memory.fold_readable_words(start, laps)? else {
            return Ok(false);
        };
        self.cpu.registers[self.shape.loaded as usize] = last_word;
        let acc = self.shape.sum as usize;
        let sum = self.cpu.registers[acc];
        let before_last = start.wrapping_add((u64::from(words) - 1) * 8);
        // DEC preserves carry. The last writer is the pointer ADD only
        // when it follows the sum; LEA never replaces the sum's flags.
        if matches!(self.shape.steps[1], Step::Advance { writes_flags: true }) {
            self.cpu.registers[acc] = sum.wrapping_add(accumulated);
            self.cpu.registers[pointer] = self.cpu.arithmetic(Alu::Add, Width::Qword, before_last, 8);
        } else {
            self.cpu.registers[pointer] = before_last.wrapping_add(8);
            let prior = sum.wrapping_add(accumulated.wrapping_sub(last_word));
            self.cpu.registers[acc] = self.cpu.arithmetic(Alu::Add, Width::Qword, prior, last_word);
        }
        let before_dec = count.wrapping_sub(u64::from(words) - 1);
        self.cpu.registers[counter] = self.cpu.arithmetic(Alu::Dec, self.shape.width, before_dec, 1);
        self.left -= 5 * words;
        self.last = self.pc(4);
        self.phase = if self.cpu.registers[counter] == 0 { 5 } else { 0 };
        self.cpu.pc = self.pc(self.phase);
        Ok(true)
    }

    fn run(&mut self, memory: &Memory) -> Result<(), Fault> {
        let pointer = self.shape.pointer as usize;
        let loaded = self.shape.loaded as usize;
        let acc = self.shape.sum as usize;
        let counter = self.shape.counter as usize;
        while self.left != 0 && self.phase < 5 {
            if self.phase == 0 && self.left >= 5 && self.full_laps(memory)? {
                continue;
            }
            let next = match self.phase {
                0 => {
                    self.cpu.registers[loaded] = memory.read(self.cpu.registers[pointer], 8)?;
                    1
                }
                1 | 2 => {
                    match self.shape.steps[self.phase - 1] {
                        Step::Accumulate => {
                            let [a, b] = [self.cpu.registers[acc], self.cpu.registers[loaded]];
                            self.cpu.registers[acc] = self.cpu.arithmetic(Alu::Add, Width::Qword, a, b);
                        }
                        Step::Advance { writes_flags } => {
                            let before = self.cpu.registers[pointer];
                            self.cpu.registers[pointer] = if writes_flags {
                                self.cpu.arithmetic(Alu::Add, Width::Qword, before, 8)
                            } else {
                                before.wrapping_add(8)
                            };
                        }
                    }
                    self.phase + 1
                }
                3 => {
                    self.cpu.registers[counter] =
                        self.cpu.arithmetic(Alu::Dec, self.shape.width, self.cpu.registers[counter], 1);
                    4
                }
                _ => if self.cpu.registers[counter] == 0 { 5 } else { 0 },
            };
            self.retire(next);
        }
        Ok(())
    }
}

pub(super) fn execute(frame: &mut CallFrame, budget: u32, shape: WordFold) -> u32 {
    if budget == 0 {
        return 0;
    }
    let memory = unsafe { &*frame.memory };
    let cpu = unsafe { &mut *frame.cpu };
    let phase = frame.scratch as u32 as usize;
    if phase >= 5 || !memory.local_read_scope() || cpu.flags & (1 << 8) != 0 {
        return 0;
    }
    let entry = cpu.pc.wrapping_sub(u64::from(shape.offsets[phase]));
    let mut run = Run { cpu, shape, entry, left: budget, phase, last: 0 };
    frame.fault = run.run(memory).err().map(crate::execution::runtime::Stop::Fault);
    frame.last_pc = run.last;
    budget - run.left
}
