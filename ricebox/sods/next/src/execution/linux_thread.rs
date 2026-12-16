//! Two ordinary Linux thread services, independent of instruction execution.
//! An adapter may prepare a service from a checked SYSCALL, publish the
//! canonical reply, then acknowledge the service. No host syscall is made.
use crate::compiler::elf::USER_END;

pub const ARCH_PRCTL: i32 = 158;
pub const ARCH_SET_FS: i32 = 0x1002;
pub const SET_TID_ADDRESS: i32 = 218;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    SetFsBase { base: u64 },
    SetTidAddress { address: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outside {
    Syscall(i32),
    ArchOperation(i32),
}

impl Call {
    /// The x86-64 Linux syscall number and the C `int` arch_prctl operation
    /// use the low 32 bits. Addresses remain full words.
    pub fn from_registers(rax: u64, rdi: u64, rsi: u64) -> Result<Self, Outside> {
        match rax as i32 {
            ARCH_PRCTL => match rdi as i32 {
                ARCH_SET_FS => Ok(Self::SetFsBase { base: rsi }),
                other => Err(Outside::ArchOperation(other)),
            },
            SET_TID_ADDRESS => Ok(Self::SetTidAddress { address: rdi }),
            other => Err(Outside::Syscall(other)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tid(u32);

impl Tid {
    pub fn new(value: u32) -> Option<Self> {
        (value != 0 && value <= i32::MAX as u32).then_some(Self(value))
    }

    pub fn get(self) -> u32 { self.0 }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadState {
    pub fs_base: u64,
    pub clear_child_tid: u64,
}

/// The containing process gives each service instance its own virtual identity.
#[derive(Debug)]
pub struct Thread {
    tid: Tid,
    state: ThreadState,
}

impl Thread {
    pub fn new(tid: Tid) -> Self {
        Self { tid, state: ThreadState::default() }
    }

    pub fn state(&self) -> ThreadState { self.state }

    /// Preparing is side-effect free. The borrow ties the tentative update
    /// to this owner and forbids parallel tentative updates on the same one.
    pub fn prepare(&mut self, call: Call) -> Prepared<'_> {
        let mut next = self.state;
        let reply = match call {
            Call::SetFsBase { base } if base < USER_END => {
                next.fs_base = base;
                0
            }
            Call::SetFsBase { .. } => -1, // EPERM in the declared LA48 user window
            Call::SetTidAddress { address } => {
                // Registration does not read, write or validate this pointer.
                // The later clear/wake on thread exit is a separate service.
                next.clear_child_tid = address;
                i64::from(self.tid.get())
            }
        };
        Prepared { owner: self, call, next, reply }
    }
}

/// A tentative result for exactly one owner. Dropping it does nothing.
#[must_use = "unacknowledged operations do not change the owner"]
pub struct Prepared<'owner> {
    owner: &'owner mut Thread,
    call: Call,
    next: ThreadState,
    reply: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acknowledged {
    pub call: Call,
    pub value: i64,
    pub state: ThreadState,
}

impl Prepared<'_> {
    pub fn value(&self) -> i64 { self.reply }

    /// This consumes the unique tentative effect. It has no second execution
    /// ticket, scheduler, memory transfer, or callback.
    pub fn acknowledge(self) -> Acknowledged {
        self.owner.state = self.next;
        Acknowledged { call: self.call, value: self.reply, state: self.next }
    }
}
