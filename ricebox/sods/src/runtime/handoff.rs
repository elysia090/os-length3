//! The owner may replace a closed lap only at the return to its header.
//! Preparation, publication, and resumption are separate events.
use super::{Engine, Stop};
use crate::code::Executed;

#[derive(Clone, Copy)]
pub(super) struct HandoffTicket {
    request: u64,
    work_at_request: u64,
    header_pc: u64,
}

impl Engine {
    pub(super) fn prepare_joined_lap_at_exit(&mut self, exit: &Executed) -> Option<Stop> {
        let (entry, generation) = exit.closing_handoff?;
        if self.linked.is_none()
            || self.catalog.request().is_some()
            || self.external_calls
            || self.acknowledged_enabled()
            || cfg!(feature = "fusion-observation")
        {
            return None;
        }
        let header = self.cpu.pc;
        if !self.code.begin_join_attempt(entry, generation)
            || !self.code.prepare_joined_lap(
                header,
                Some(exit.last_pc),
                &self.index,
                &self.memory,
                Some(&self.cpu),
                Some(entry),
            )
        {
            return None;
        }
        self.cold_entry = None;
        self.handoff_lap_ticket = Some(HandoffTicket {
            request: self.code.request(),
            work_at_request: self.work.units,
            header_pc: header,
        });
        Some(Stop::Hot { header, backedge: exit.last_pc })
    }

    pub(super) fn abandon_handoff(&mut self) {
        if let Some(ticket) = self.handoff_lap_ticket.take() {
            self.code.decline(ticket.request);
        }
    }

    pub(super) fn decline_handoff(&mut self, request: u64) -> Option<bool> {
        self.handoff_lap_ticket.filter(|ticket| ticket.request == request)?;
        self.handoff_lap_ticket = None;
        Some(self.code.decline(request))
    }

    // A compiled module does not permit the host to replace an owner that
    // has moved on. Code::bind separately validates the source versions.
    pub(super) fn validate_handoff_reply(&mut self, request: u64) -> bool {
        let Some(ticket) = self.handoff_lap_ticket.filter(|ticket| ticket.request == request) else {
            return true;
        };
        self.handoff_lap_ticket = None;
        if self.work.units != ticket.work_at_request
            || self.cpu.pc != ticket.header_pc
            || self.catalog.request().is_some()
            || self.external_calls
            || self.acknowledged_enabled()
        {
            self.code.decline(request);
            return false;
        }
        true
    }
}
