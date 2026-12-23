//! Materialize exact architectural prefixes at each exit. Runs synchronously
//! with private RAM authority borrowed for this invocation, never retained.
#[cfg(target_arch = "wasm32")]
use super::CallFrame;
use crate::{
    cpu::Cpu,
    memory::{
        Fault,
        byte_stream::{ByteStreams, Miss, Transfer},
    },
    compiler::wasm::byte_copy::ByteCopy,
    cpu::decode::{Alu, Width},
};
struct Run<'a> {
    cpu: &'a mut Cpu,
    shape: ByteCopy,
    entry: u64,
    left: u32,
    last: u64,
}
impl Run<'_> {
    fn pc(&self, phase: usize) -> u64 {
        self.entry
            .wrapping_add(u64::from(self.shape.offsets[phase]))
    }
    fn retire(&mut self, phase: usize, next: usize) {
        self.left -= 1;
        self.last = self.pc(phase);
        self.cpu.pc = self.pc(next);
    }
    fn advance(&mut self, r: u8) {
        let v = self.cpu.registers[r as usize];
        self.cpu.registers[r as usize] = self.cpu.arithmetic(Alu::Add, Width::Qword, v, 1);
    }
    fn run(&mut self, window: &mut ByteStreams<'_>) -> Option<Fault> {
        let (sr, dr, t) = (
            self.shape.source,
            self.shape.destination,
            self.shape.byte as usize,
        );
        self.advance(sr);
        self.retire(0, 1);
        if self.left == 0 {
            return None;
        }
        self.advance(dr);
        self.retire(1, 2);
        while self.left > 0 {
            let (s, d) = (
                self.cpu.registers[sr as usize],
                self.cpu.registers[dr as usize],
            );
            let (n, v) = match window.transfer(s, d, self.left) {
                Transfer::BeforeLoad(m) => return exact_fault(m),
                Transfer::Loaded(v, m) => {
                    self.cpu.registers[t] = u64::from(v);
                    self.retire(2, 3);
                    return m.and_then(exact_fault);
                }
                Transfer::Written { count, last } => (count, last),
            };
            // n-1 full nonzero iterations have already copied their bytes. The
            // final ADD to the destination defines every arithmetic flag: no
            // earlier flag producer is observable at the next completed load.
            let prior = n - 1;
            if prior > 0 {
                let p = u64::from(prior);
                self.cpu.registers[sr as usize] = s.wrapping_add(p);
                self.cpu.registers[dr as usize] = d.wrapping_add(p - 1);
                self.advance(dr);
                self.left -= 6 * prior;
            }
            self.cpu.registers[t] = u64::from(v);
            self.retire(2, 3);
            self.retire(3, 4);
            if self.left == 0 {
                break;
            }
            self.cpu
                .arithmetic(Alu::Test, Width::Byte, u64::from(v), u64::from(v));
            self.retire(4, 5);
            if self.left == 0 {
                break;
            }
            if v == 0 {
                self.retire(5, 6);
                break;
            }
            self.retire(5, 0);
            if self.left == 0 {
                break;
            }
            self.advance(sr);
            self.retire(0, 1);
            if self.left == 0 {
                break;
            }
            self.advance(dr);
            self.retire(1, 2);
        }
        None
    }
}
fn exact_fault(m: Miss) -> Option<Fault> {
    match m {
        Miss::Exact => None,
        Miss::Fault(f) => Some(f),
    }
}
/// A region may be entered under a different storage policy on the next call.
/// No guest state or backing is touched for a zero grant or delegated memory.
#[cfg(target_arch = "wasm32")]
pub(super) fn execute(f: &mut CallFrame, budget: u32, shape: ByteCopy) -> u32 {
    if budget == 0 {
        return 0;
    }
    let memory = unsafe { &mut *f.memory };
    let index = unsafe { &*f.index };
    let Some(mut window) = memory.byte_streams(index, f.single_mapping) else {
        return 0;
    };
    let cpu = unsafe { &mut *f.cpu };
    let entry = cpu.pc;
    let mut run = Run {
        cpu,
        shape,
        entry,
        left: budget,
        last: 0,
    };
    f.fault = run.run(&mut window).map(crate::execution::runtime::Stop::Fault);
    f.last_pc = run.last;
    budget - run.left
}
#[cfg(test)]
#[path = "../../../test/unit/execution/compiled_code/byte_copy.rs"]
mod tests;
