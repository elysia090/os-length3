//! Fund and publish one protected32 interval through the common core.

use super::{Fault, ProtectedOwner};
use crate::{
    compiler::{self, x86::protected::{self, Outside, DF, DF_SLOT, IF, IF_SLOT, WORDS}},
    execution::{Execution, Stop as CoreStop},
    model::{Algebra, Cell, Cursor, Phase, Source},
    verifieder::{self, boot::{ProtectedEntry, PAGE}},
};

const EXTERNAL_BOUNDARY_FLAGS: u32 = IF | (1 << 8) | (1 << 14) | (1 << 16) | (1 << 17);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Budget,
    PageBoundary,
    OutsideInstructionWindow,
    OutsideEncoding,
    OutsideMode,
    OutsideOpcode { byte: u8 },
    OutsidePrivilege,
    Fetch(Fault),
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
    pub retired: u32,
    pub total_retired: u64,
    pub stop: Stop,
    pub kernel_calls: u128,
}

impl ProtectedOwner<'_> {
    pub fn run(&mut self, budget: u32) -> Cut {
        if budget == 0 {
            return self.result(0, Stop::Budget, 0);
        }
        let before = self.state;
        if !in_scope(&before) {
            return self.result(0, Stop::OutsideMode, 0);
        }

        let mut cells = Vec::new();
        let (eip, stop) = self.capture(before, budget, &mut cells);
        if cells.is_empty() {
            return self.result(0, stop, 0);
        }
        let Some((state, retired, calls)) = funded(cells, before, eip, budget) else {
            return self.result(0, Stop::CheckedCut, 0);
        };
        let Some(total_retired) = self.retired.checked_add(u64::from(retired)) else {
            return self.result(0, Stop::CheckedCut, 0);
        };
        // No host/device action or aliased write between checked fetch
        // and the single architectural publication.
        self.state = state;
        self.retired = total_retired;
        self.result(retired, stop, calls)
    }

    fn capture(&self, state: ProtectedEntry, budget: u32, out: &mut Vec<Cell>) -> (u32, Stop) {
        let mut cursor = state.eip;
        let Some(end) = cursor.checked_add(PAGE - cursor % PAGE) else {
            return (cursor, Stop::OutsideMode);
        };
        for _ in 0..budget {
            if cursor == end {
                return (cursor, Stop::PageBoundary);
            }
            match self.fetch(state, cursor, end) {
                Ok((cell, next)) => {
                    debug_assert!(cursor < next && next <= end);
                    out.push(cell);
                    cursor = next;
                }
                Err(stop) => return (cursor, stop),
            }
        }
        (cursor, Stop::Budget)
    }

    fn fetch(&self, state: ProtectedEntry, cursor: u32, page_end: u32) -> Result<(Cell, u32), Stop> {
        let mut code = [0; 15];
        self.read(cursor, &mut code[..1]).map_err(Stop::Fetch)?;
        let size = protected::window(code[0]).min((page_end - cursor) as usize);
        if size > 1 {
            self.read(cursor + 1, &mut code[1..size]).map_err(Stop::Fetch)?;
        }
        protected::lower(&code[..size], cursor, state.cs, state.rflags).map_err(Into::into)
    }

    fn result(&self, retired: u32, stop: Stop, kernel_calls: u128) -> Cut {
        Cut {
            eip: self.state.eip,
            flags: self.state.rflags,
            retired,
            total_retired: self.retired,
            stop,
            kernel_calls,
        }
    }
}

fn in_scope(state: &ProtectedEntry) -> bool {
    // Cached CS from the checked handoff: flat, present, D=1, L=0,
    // selector RPL=0, with A20 enabled. No IRQ/NMI or debug source.
    state.cs == 0x10 && state.cr0 == 0x11 && state.cr3 == 0
        && state.cr4 == 0 && state.efer == 0 && state.rflags & EXTERNAL_BOUNDARY_FLAGS == 0
}

fn funded(cells: Vec<Cell>, mut state: ProtectedEntry, eip: u32, budget: u32)
    -> Option<(ProtectedEntry, u32, u128)>
{
    let count = u32::try_from(cells.len()).ok()?;
    let source = Source {
        words: WORDS,
        algebra: Algebra::Affine,
        phases: vec![Phase { next: None, cells }],
    };
    let candidate = compiler::compile(&source).ok()?;
    let plan = verifieder::verify(&source, &candidate).ok()?;
    let mut words = [0; WORDS];
    for (word, register) in words.iter_mut().zip(state.gpr) {
        *word = u64::from(register);
    }
    words[DF_SLOT] = u64::from(state.rflags & DF != 0);
    words[IF_SLOT] = u64::from(state.rflags & IF != 0);
    let mut execute = Execution::new(plan, &words, Cursor { phase: 0, at: 0 }).ok()?;
    let cut = execute.grant(u64::from(budget));
    if cut.stop != CoreStop::Exit || cut.pc != (Cursor { phase: 0, at: count as usize })
        || cut.used != u64::from(count) || cut.retired != u64::from(count)
    {
        return None;
    }
    let output: [u64; WORDS] = cut.words.try_into().ok()?;
    let (df, interrupt) = (output[DF_SLOT], output[IF_SLOT]);
    if df > 1 || interrupt > 1 { return None; }
    for (register, wide) in state.gpr.iter_mut().zip(output) {
        *register = wide as u32; // exact residue modulo 2^32
    }
    state.rflags = (state.rflags & !(DF | IF)) | ((df as u32)*DF) | ((interrupt as u32)*IF);
    state.eip = eip;
    Some((state, count, cut.work.wasm_calls))
}

#[cfg(test)]
#[path = "interval_tests.rs"]
mod tests;
