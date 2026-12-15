//! Prepare a replacement for a closed lap without transferring execution authority.
use super::{Code, Cpu, Memory, SpanIndex};

impl Code {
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
        let Some(joined) = crate::tier::join_handoff_lap(header_pc, closing_branch_pc, |pc| self.plan(pc)) else {
            return false;
        };
        if let Some(cpu) = cpu {
            let remaining = cpu.registers[joined.counter_register] as u32;
            // Zero wraps on the first DEC and represents a full counter cycle.
            if remaining != 0 && remaining <= joined.compile_threshold {
                #[cfg(target_arch = "wasm32")]
                if let Some(v) = closing_entry_id.and_then(|id| self.entries[id as usize].version.as_mut()) {
                    v.join_minimum_remaining = Some((joined.counter_register, joined.compile_threshold));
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
