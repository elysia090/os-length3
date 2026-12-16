//! Initial protected32 flag intervals, using the same checked word evaluator.
//! No instruction execution takes place while discovering the typed effects.

use super::{Fault, ProtectedOwner};
use crate::{
    compiler,
    compiler::x86::protected::{flag_mask, Outside, IF},
    execution::{Execution, Stop as CoreStop},
    model::{Algebra, Cell, Cursor, Phase, Source},
    verifieder,
    verifieder::boot::{ProtectedEntry, PAGE},
};

const EXTERNAL_BOUNDARY_FLAGS: u32 = IF | (1 << 8) | (1 << 14) | (1 << 16) | (1 << 17);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Budget,
    PageBoundary,
    OutsideMode,
    OutsideOpcode { byte: u8 },
    OutsidePrivilege,
    Fetch(Fault),
    CheckedCut,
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
    /// Publish one authorized flag interval. A page frontier is a cut, not an
    /// alternate interpreter. Unmodeled operations stop before their effects.
    pub fn run(&mut self, budget: u32) -> Cut {
        if budget == 0 {
            return self.result(0, Stop::Budget, 0);
        }
        let before = self.state;
        if !in_scope(&before) {
            return self.result(0, Stop::OutsideMode, 0);
        }

        let room = PAGE - before.eip % PAGE;
        let extent = budget.min(room);
        let mut cells = Vec::new();
        let stop = self.capture(before, extent, &mut cells)
            .unwrap_or(if budget <= room { Stop::Budget } else { Stop::PageBoundary });
        if cells.is_empty() {
            return self.result(0, stop, 0);
        }

        let Some((post_flags, retired, calls)) = funded(cells, before.rflags, budget) else {
            return self.result(0, Stop::CheckedCut, 0);
        };
        let Some(eip) = before.eip.checked_add(retired) else {
            return self.result(0, Stop::CheckedCut, 0);
        };
        let Some(total_retired) = self.retired.checked_add(u64::from(retired)) else {
            return self.result(0, Stop::CheckedCut, 0);
        };
        // No host calls or device events between the checked fetch and this
        // commit. The owner cannot be aliased for write across run(&mut self).
        self.state = ProtectedEntry { eip, rflags: post_flags, ..before };
        self.retired = total_retired;
        self.result(retired, stop, calls)
    }

    fn capture(&self, state: ProtectedEntry, extent: u32, out: &mut Vec<Cell>) -> Option<Stop> {
        for offset in 0..extent {
            let Some(linear) = state.eip.checked_add(offset) else {
                return Some(Stop::OutsideMode);
            };
            let mut code = [0];
            if let Err(fault) = self.read(linear, &mut code) {
                return Some(Stop::Fetch(fault));
            }
            let keep = match flag_mask(code[0], state.cs, state.rflags) {
                Ok(keep) => keep,
                Err(Outside::Opcode(byte)) => return Some(Stop::OutsideOpcode { byte }),
                Err(Outside::Privilege) => return Some(Stop::OutsidePrivilege),
            };
            out.push(Cell::Write { dst: 0, row: vec![u64::from(keep), 0] });
        }
        None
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
    // Cached CS from the checked fresh handoff: flat, present, D=1, L=0,
    // selector RPL=0, with A20 enabled. No IRQ/NMI or debug source exists in
    // this shell of a board. Do not admit any already-enabled interrupt bit.
    state.cs == 0x10 && state.cr0 == 0x11 && state.cr3 == 0
        && state.cr4 == 0 && state.efer == 0 && state.rflags & EXTERNAL_BOUNDARY_FLAGS == 0
}

fn funded(cells: Vec<Cell>, flags: u32, budget: u32) -> Option<(u32, u32, u128)> {
    let count = u32::try_from(cells.len()).ok()?;
    let source = Source {
        words: 1,
        algebra: Algebra::BitLinear,
        phases: vec![Phase { next: None, cells }],
    };
    let candidate = compiler::compile(&source).ok()?;
    let plan = verifieder::verify(&source, &candidate).ok()?;
    let start = Cursor { phase: 0, at: 0 };
    let mut execute = Execution::new(plan, &[u64::from(flags)], start).ok()?;
    let cut = execute.grant(u64::from(budget));
    if cut.stop != CoreStop::Exit || cut.pc != (Cursor { phase: 0, at: count as usize })
        || cut.used != u64::from(count) || cut.retired != u64::from(count)
    {
        return None;
    }
    let [output] = cut.words.as_slice() else { return None; };
    Some((u32::try_from(*output).ok()?, count, cut.work.wasm_calls))
}

#[cfg(test)]
#[path = "flags_tests.rs"]
mod tests;
