//! Optional stdout bridge. The owned guest is suspended at SYSCALL until a
//! terminal receipt for the exact captured offer arrives. No host pointer or
//! guest mutation crosses the waiting boundary. No mapped/external-OS memory.

use super::{Engine, Stop};
use crate::{abi::output_receipt, arch::x86::Cpu, jit::region::NodeId};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Prepared,
    Unknown,
    Confirmed(u32),
}
struct Checkpoint {
    cpu: Cpu,
    units: u64,
    retired: u64,
    next: u64,
    node: NodeId,
}
struct Offer {
    reservation: u64,
    sequence: u64,
    wire: Vec<u8>,
    checkpoint: Checkpoint,
    phase: Phase,
}
pub(crate) struct Output {
    realm: [u64; 2],
    owner: u64,
    local: u64,
    issued: u64,
    pending: Option<Offer>,
}
impl Output {
    pub(crate) fn phase(&self) -> u32 {
        match self.pending.as_ref().map(|p| p.phase) {
            None => 0,
            Some(Phase::Prepared) => 1,
            Some(Phase::Unknown) => 2,
            Some(Phase::Confirmed(_)) => 3,
        }
    }
    pub(crate) fn word(&self, index: u32) -> u64 {
        match index {
            0 => u64::from(self.phase()),
            1 => self.pending.as_ref().map_or(0, |p| p.reservation),
            2 => self.pending.as_ref().map_or(0, |p| p.sequence),
            3 => self.issued,
            _ => 0,
        }
    }
    pub(crate) fn abort(&mut self, local: u64) -> bool {
        if !self
            .pending
            .as_ref()
            .is_some_and(|p| p.reservation == local && p.phase == Phase::Prepared)
        {
            return false;
        }
        self.pending = None;
        true
    }
    // Even a transport exception or a lost response cannot unspend this number.
    pub(crate) fn issue(&mut self, local: u64) -> bool {
        let Some(p) = self.pending.as_mut().filter(|p| p.reservation == local) else {
            return false;
        };
        match p.phase {
            Phase::Prepared if self.issued.checked_add(1) == Some(p.sequence) => {
                self.issued = p.sequence;
                p.phase = Phase::Unknown;
                true
            }
            Phase::Unknown => true, // exact offer may be sent again to this peer
            _ => false,
        }
    }
    pub(crate) fn wire(&self, local: u64) -> Option<&[u8]> {
        self.pending
            .as_ref()
            .filter(|p| p.reservation == local && p.phase == Phase::Unknown)
            .map(|p| p.wire.as_slice())
    }
    pub(crate) fn accept(&mut self, local: u64, reply: &[u8]) -> bool {
        let Some(p) = self
            .pending
            .as_mut()
            .filter(|p| p.reservation == local && p.phase == Phase::Unknown)
        else {
            return false;
        };
        let Some(count) = output_receipt::accepted(&p.wire, reply) else {
            return false;
        };
        p.phase = Phase::Confirmed(count);
        true
    }
}

impl Engine {
    pub(super) fn acknowledged_enabled(&self) -> bool {
        self.acknowledged.is_some()
    }

    pub(super) fn acknowledged_waiting(&self) -> bool {
        self.acknowledged
            .as_ref()
            .is_some_and(|out| out.phase() != 0)
    }

    pub(super) fn acknowledged_checkpoint(
        &mut self,
        instruction: crate::arch::x86::decode::Instruction,
        next: u64,
        node: NodeId,
    ) -> Option<Stop> {
        if !matches!(instruction, crate::arch::x86::decode::Instruction::Syscall) {
            return None;
        }
        match self.acknowledged_prepare(next, node) {
            Ok(true) => Some(Stop::Syscall),
            Ok(false) => None,
            Err(stop) => Some(stop),
        }
    }

    pub(crate) fn acknowledged_enable(&mut self, owner: u64, realm: [u64; 2]) -> bool {
        if owner == 0
            || realm == [0, 0]
            || self.acknowledged.is_some()
            || !self.environment.local()
            || self.call_pending
            || self.memory.is_external()
            || self.cpu.registers[4] == 0
            || self.work.units != 0
        {
            return false;
        }
        self.acknowledged = Some(Output {
            realm,
            owner,
            local: 0,
            issued: 0,
            pending: None,
        });
        true
    }

    fn acknowledged_prepare(&mut self, next: u64, node: NodeId) -> Result<bool, Stop> {
        let Some(output) = &mut self.acknowledged else {
            return Ok(false);
        };
        let [call, fd, cursor, requested] = [0, 7, 6, 2].map(|i| self.cpu.registers[i]);
        match call as u32 {
            20 | 40 => return Err(Stop::Unsupported), // writev/sendfile are not this seam.
            1 => (),
            _ => return Ok(false),
        }
        // This is a deliberately narrow positive-length Linux write(1) profile,
        // not a claim to support other ports, post-redirection fds or REP OUTS.
        let fd = u64::from(fd as u32);
        if fd != 1
            || !self.process.has_acknowledged_stdout(fd)
            || requested == 0
            || requested > output_receipt::LIMIT as u64
            || !crate::system::linux::syscalls::byte_write_range(cursor, requested)
        {
            return Err(Stop::Unsupported);
        }
        let local = output.local.checked_add(1).ok_or(Stop::Capacity)?;
        let sequence = output.issued.checked_add(1).ok_or(Stop::Capacity)?;
        if self.work.units == u64::MAX || self.work.retired == u64::MAX {
            return Err(Stop::Capacity);
        }
        let bytes = self
            .memory
            .bytes(cursor, requested as usize)
            .map_err(Stop::Fault)?;
        output.pending = Some(Offer {
            reservation: local,
            sequence,
            wire: output_receipt::offer(output.realm, output.owner, sequence, &bytes),
            phase: Phase::Prepared,
            checkpoint: Checkpoint {
                cpu: self.cpu.clone(),
                units: self.work.units,
                retired: self.work.retired,
                next,
                node,
            },
        });
        output.local = local;
        Ok(true)
    }

    pub(crate) fn acknowledged_publish(&mut self, local: u64) -> bool {
        let Some(output) = &mut self.acknowledged else {
            return false;
        };
        let Some(p) = output.pending.as_ref() else {
            return false;
        };
        let Phase::Confirmed(count) = p.phase else {
            return false;
        };
        let point = &p.checkpoint;
        if p.reservation != local
            || point.cpu != self.cpu
            || point.units != self.work.units
            || point.retired != self.work.retired
        {
            return false;
        }
        let next = point.next;
        let node = point.node;
        // A Linux short write completes THIS syscall with a count; unlike REP,
        // further bytes must come via a new guest request. All mutations happen
        // here, once, even for a terminal count of zero.
        self.cpu.registers[0] = u64::from(count);
        self.cpu.registers[1] = next;
        self.cpu.registers[11] = self.cpu.flags;
        self.cpu.pc = next;
        self.hot.leave();
        self.work.units += 1;
        self.work.retired += 1;
        self.window.graph.retired(node, next);
        output.pending = None;
        true
    }
}
