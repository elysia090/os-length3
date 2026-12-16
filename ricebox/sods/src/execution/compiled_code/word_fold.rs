//! Walk an authorized page at a time without returning to the dispatcher.
//! Full laps publish their exact final flags. A split word or short grant
//! follows the identical instruction order until the next complete lap.
use super::{CallFrame, Cpu, Memory};
use crate::{memory::Fault, tier::word_fold::WordFold, x86::{Alu, Width}};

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
        let sum = &mut self.cpu.registers[self.shape.sum as usize];
        *sum = sum.wrapping_add(accumulated);
        // ADD pointer overwrites the accumulator flags. DEC then keeps its CF.
        let before_last = start.wrapping_add((u64::from(words) - 1) * 8);
        self.cpu.registers[pointer] = self.cpu.arithmetic(Alu::Add, Width::Qword, before_last, 8);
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
                1 => {
                    let [a, b] = [self.cpu.registers[acc], self.cpu.registers[loaded]];
                    self.cpu.registers[acc] = self.cpu.arithmetic(Alu::Add, Width::Qword, a, b);
                    2
                }
                2 => {
                    self.cpu.registers[pointer] =
                        self.cpu.arithmetic(Alu::Add, Width::Qword, self.cpu.registers[pointer], 8);
                    3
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
    frame.fault = run.run(memory).err();
    frame.last_pc = run.last;
    budget - run.left
}
