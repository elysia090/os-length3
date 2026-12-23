//! The owner may replace a closed lap only at the return to its header.
//! Preparation, publication, and resumption are separate events.
use super::{Engine, Stop};

use crate::execution::compiled_code::CompletedReturn;

#[derive(Clone, Copy)]
pub(super) enum Handoff {
    Completed { edge: CompletedReturn, units: u64 },
    Preparing { request: u64, units: u64, header: u64 },
}

impl Engine {
    #[inline(never)]
    pub(super) fn prepare_joined_lap_at_exit(
        &mut self,
        entry: u32,
        generation: u64,
        backedge: u64,
    ) -> Option<Stop> {
        if self.linked.is_none()
            || self.entry_code.as_ref().is_some_and(|entry| entry.has_checked_cut(self.cpu.pc))
            || self.catalog.request().is_some()
            || !self.environment.local()
            || self.acknowledged_enabled()
        {
            return None;
        }
        let header = self.cpu.pc;
        if !self.code.begin_join_attempt(entry, generation)
            || !self.code.prepare_joined_lap(
                header,
                Some(backedge),
                &self.index,
                &self.memory,
                Some(&self.cpu),
                Some(entry),
            )
        {
            return None;
        }
        self.cold_entry = None;
        self.handoff_lap = Some(Handoff::Preparing {
            request: self.code.request(), units: self.work.units, header,
        });
        Some(Stop::PreparationRequested { header, backedge })
    }

    #[cold]
    #[inline(never)]
    pub(super) fn retain_handoff(&mut self, entry: u32, generation: u64, backedge: u64) {
        // The branch was already charged and its result is frozen. Retain
        // only the evidence, never ask for preparation on a zero remainder.
        if self.linked.is_some()
            && let Some(edge) = self.code.completed_return(entry, generation, backedge, self.cpu.pc)
        {
            self.handoff_lap = Some(Handoff::Completed { edge, units: self.work.units });
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn resume_handoff(&mut self) -> Option<Stop> {
        match self.handoff_lap.take()? {
            Handoff::Preparing { request, .. } => {
                self.code.decline(request);
                None
            }
            Handoff::Completed { edge, units } => {
                // No restart may invent a returning edge. Both source
                // versions still need live placement and byte authority.
                if self.work.units != units || self.cpu.pc != edge.header
                    || !self.code.revalidate_return(edge, &self.index, &self.memory)
                {
                    return None;
                }
                self.prepare_joined_lap_at_exit(edge.entry, edge.generation, edge.backedge)
            }
        }
    }

    pub(super) fn decline_handoff(&mut self, request: u64) -> Option<bool> {
        let Some(Handoff::Preparing { request: expected, .. }) = self.handoff_lap else { return None };
        if expected != request {
            return None;
        }
        self.handoff_lap = None;
        Some(self.code.decline(request))
    }

    // A compiled module does not permit the host to replace an owner that
    // has moved on. Code::bind separately validates the source versions.
    pub(super) fn validate_handoff_reply(&mut self, request: u64) -> bool {
        let Some(Handoff::Preparing { request: expected, units, header }) = self.handoff_lap else { return true };
        if expected != request {
            return true;
        }
        self.handoff_lap = None;
        if self.work.units != units
            || self.cpu.pc != header
            || self.catalog.request().is_some()
            || !self.environment.local()
            || self.acknowledged_enabled()
        {
            self.code.decline(request);
            return false;
        }
        true
    }
}
