//! Prepare a replacement for a closed lap without transferring execution authority.
use super::{Code, Cpu, Memory, SpanIndex};

/// Proof that a particular bound fragment completed its returning edge.
/// This owns no execution authority; the two live versions are checked
/// again before the next grant can request a joined lap.
#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Clone, Copy)]
pub(crate) struct CompletedReturn {
    pub(crate) entry: u32,
    pub(crate) generation: u64,
    pub(crate) backedge: u64,
    pub(crate) header: u64,
    header_version: (u64, u64),
}

impl Code {
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn completed_return(
        &self, entry: u32, generation: u64, backedge: u64, header: u64,
    ) -> Option<CompletedReturn> {
        let header_version = self.entry(header)?;
        Some(CompletedReturn { entry, generation, backedge, header, header_version })
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn revalidate_return(
        &mut self, edge: CompletedReturn, index: &SpanIndex, memory: &Memory,
    ) -> bool {
        self.entry(edge.header) == Some(edge.header_version)
            && self.entries.get(edge.entry as usize).is_some_and(|e| e.generation == edge.generation)
            && self.validate(edge.entry, index, memory)
            && self.ready(edge.header, index, memory)
    }

    // This request keeps the exact source versions through publication.
    // A compiled object by itself grants nothing.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn prepare_joined_lap(
        &mut self,
        header_pc: u64,
        closing_branch_pc: Option<u64>,
        index: &SpanIndex,
        memory: &Memory,
        cpu: Option<&Cpu>,
        closing_entry_id: Option<u32>,
    ) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = closing_entry_id;
        if self.pending.is_some() || memory.is_external() {
            return false;
        }
        let Some(joined) = crate::compiler::wasm::join_handoff_lap(header_pc, closing_branch_pc, |pc| self.plan(pc)) else {
            return false;
        };
        if let Some(cpu) = cpu {
            if !joined.countdown.should_compile(&cpu.registers) {
                #[cfg(target_arch = "wasm32")]
                if let Some(v) = closing_entry_id.and_then(|id| self.entries[id as usize].version.as_mut()) {
                    v.join_minimum_remaining = Some(joined.countdown);
                }
                return false;
            }
        }
        let mut sources = Vec::with_capacity(joined.source_entries.len());
        for pc in joined.source_entries {
            if !self.ready(pc, index, memory) {
                return false;
            }
            sources.push((pc, self.entry(pc).unwrap()));
        }
        let Some(bytes) = joined.plan.compile_with_loops(true, true) else {
            return false;
        };
        if !self.request_build(joined.plan, bytes, None) {
            return false;
        }
        self.pending.as_mut().unwrap().joined_sources = sources;
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn begin_join_attempt(&mut self, id: u32, generation: u64) -> bool {
        let Some(e) = self.entries.get_mut(id as usize) else { return false };
        if e.generation != generation { return false; }
        let Some(v) = e.version.as_mut() else { return false };
        v.join_checked_epoch = self.work.bindings;
        v.join_minimum_remaining = None;
        true
    }
}
