//! Fund and publish one protected32 interval through the common core.

use super::{Fault, ProtectedOwner};
use crate::{
    compiler::{self, x86::protected::{self, After, Outside, DF, DF_SLOT, IF, IF_SLOT,
        STORE_ADDRESS, STORE_VALUE, WORDS}},
    execution::{Execution, Stop as CoreStop},
    model::{Algebra, Cell, Cursor, Phase, Source},
    verifieder::{self, boot::{ProtectedEntry, PAGE}},
};

const EXTERNAL_BOUNDARY_FLAGS: u32 = IF | (1 << 8) | (1 << 14) | (1 << 16) | (1 << 17);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Budget,
    PageBoundary,
    Control,
    OutsideInstructionWindow,
    OutsideEncoding,
    OutsideMode,
    OutsideOpcode { byte: u8 },
    OutsidePrivilege,
    Fetch(Fault),
    Stack(Fault),
    OutsideStackSegment,
    CheckedCut,
}
impl From<Outside> for Stop {
    fn from(outside: Outside) -> Self {
        match outside {
            Outside::InstructionWindow => Self::OutsideInstructionWindow,
            Outside::Encoding => Self::OutsideEncoding,
            Outside::Opcode(byte) => Self::OutsideOpcode { byte },
            Outside::Privilege => Self::OutsidePrivilege,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    pub eip: u32,
    pub flags: u32,
    pub used: u32,
    pub retired: u32,
    pub total_retired: u64,
    pub stop: Stop,
    pub kernel_calls: u128,
    pub written: u8,
}

enum Frontier {
    Boundary(Stop),
    StackWrite { target: u32 },
}

struct Attempt {
    word: [u64; WORDS],
    instructions: u32,
    calls: u128,
}

impl ProtectedOwner<'_> {
    pub fn run(&mut self, budget: u32) -> Cut {
        if budget == 0 { return self.result(0, 0, Stop::Budget, 0, 0); }
        let mut state = self.state;
        if !in_scope(&state) { return self.result(0, 0, Stop::OutsideMode, 0, 0); }

        let mut cells = Vec::new();
        let (eip, end) = self.capture(state, budget, &mut cells);
        if cells.is_empty() {
            let Frontier::Boundary(stop) = end else { unreachable!("frontier has its own cell") };
            return self.result(0, 0, stop, 0, 0);
        }
        let Some(Attempt { word, instructions, calls }) = funded(cells, state, budget) else {
            return self.result(0, 0, Stop::CheckedCut, 0, 0);
        };
        let df = word[DF_SLOT];
        let interrupt = word[IF_SLOT];
        if df > 1 || interrupt > 1 || self.retired.checked_add(u64::from(instructions)).is_none() {
            return self.result(0, 0, Stop::CheckedCut, 0, 0);
        }
        for (register, wide) in state.gpr.iter_mut().zip(word) {
            *register = wide as u32; // exact residue modulo 2^32
        }
        state.rflags = (state.rflags & !(DF | IF)) | ((df as u32) * DF) | ((interrupt as u32) * IF);
        state.eip = eip;

        let (retired, stop, written) = match end {
            Frontier::Boundary(stop) => (instructions, stop, 0),
            Frontier::StackWrite { target } => {
                let address = word[STORE_ADDRESS] as u32;
                let value = (word[STORE_VALUE] as u32).to_le_bytes();
                // The cached SS is flat, writable, expand-up and D/B=1;
                // its offset addition wraps at 32 bits, but a store extent
                // may not straddle the 4 GiB limit. Faults retain the prior
                // quiet prefix with the old stack pointer and CALL EIP.
                if address.checked_add(3).is_none() {
                    (instructions - 1, Stop::OutsideStackSegment, 0)
                } else if let Err(fault) = self.write(address, &value) {
                    (instructions - 1, Stop::Stack(fault), 0)
                } else {
                    state.gpr[4] = address;
                    state.eip = target;
                    let stop = if instructions == budget { Stop::Budget } else { Stop::Control };
                    (instructions, stop, 4)
                }
            }
        };

        // No host/device action or aliased write between the store and the
        // architectural publication. The earlier width/rank check covers it.
        self.state = state;
        self.retired += u64::from(retired);
        self.result(instructions, retired, stop, calls, written)
    }

    fn capture(&self, state: ProtectedEntry, budget: u32, out: &mut Vec<Cell>) -> (u32, Frontier) {
        let mut cursor = state.eip;
        let Some(end) = cursor.checked_add(PAGE - cursor % PAGE) else {
            return (cursor, Frontier::Boundary(Stop::OutsideMode));
        };
        for _ in 0..budget {
            if cursor == end {
                return (cursor, Frontier::Boundary(Stop::PageBoundary));
            }
            match self.fetch(state, cursor, end) {
                Ok((cell, After::Next(next))) => {
                    debug_assert!(cursor < next && next <= end);
                    out.push(cell);
                    cursor = next;
                }
                Ok((cell, After::NearStackWrite { target })) => {
                    out.push(cell);
                    return (cursor, Frontier::StackWrite { target });
                }
                Err(stop) => return (cursor, Frontier::Boundary(stop)),
            }
        }
        (cursor, Frontier::Boundary(Stop::Budget))
    }

    fn fetch(&self, state: ProtectedEntry, cursor: u32, page_end: u32) -> Result<(Cell, After), Stop> {
        let mut code = [0; 15];
        self.read(cursor, &mut code[..1]).map_err(Stop::Fetch)?;
        let size = protected::window(code[0]).min((page_end - cursor) as usize);
        if size > 1 {
            self.read(cursor + 1, &mut code[1..size]).map_err(Stop::Fetch)?;
        }
        protected::lower(&code[..size], cursor, state.cs, state.rflags).map_err(Into::into)
    }

    fn result(&self, used: u32, retired: u32, stop: Stop, kernel_calls: u128, written: u8) -> Cut {
        Cut {
            eip: self.state.eip,
            flags: self.state.rflags,
            used,
            retired,
            total_retired: self.retired,
            stop,
            kernel_calls,
            written,
        }
    }
}

fn in_scope(state: &ProtectedEntry) -> bool {
    // Cached CS/SS from the checked handoff: flat and present, with A20
    // enabled. No IRQ/NMI/debug source, task gate or virtual interrupt.
    state.cs == 0x10 && state.ds_es_ss == 0x18 && state.cr0 == 0x11 && state.cr3 == 0
        && state.cr4 == 0 && state.efer == 0 && state.rflags & EXTERNAL_BOUNDARY_FLAGS == 0
}

fn funded(cells: Vec<Cell>, state: ProtectedEntry, budget: u32) -> Option<Attempt> {
    let count = u32::try_from(cells.len()).ok()?;
    let source = Source {
        words: WORDS,
        algebra: Algebra::Affine,
        phases: vec![Phase { next: None, cells }],
    };
    let candidate = compiler::compile(&source).ok()?;
    let plan = verifieder::verify(&source, &candidate).ok()?;
    let mut input = [0; WORDS];
    for (word, register) in input.iter_mut().zip(state.gpr) {
        *word = u64::from(register);
    }
    input[DF_SLOT] = u64::from(state.rflags & DF != 0);
    input[IF_SLOT] = u64::from(state.rflags & IF != 0);
    let mut execute = Execution::new(plan, &input, Cursor { phase: 0, at: 0 }).ok()?;
    let cut = execute.grant(u64::from(budget));
    if cut.stop != CoreStop::Exit || cut.pc != (Cursor { phase: 0, at: count as usize })
        || cut.used != u64::from(count) || cut.retired != u64::from(count)
    {
        return None;
    }
    Some(Attempt { word: cut.words.try_into().ok()?, instructions: count, calls: cut.work.wasm_calls })
}

#[cfg(test)]
#[path = "interval_tests.rs"]
mod tests;
