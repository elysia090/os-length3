//! A suspended syscall is a one-shot owner-bound capability. The external OS
//! receives registers and checked byte copies, never the engine's native pointers.
use super::CONTEXT;
use crate::memory::{READ, WRITE};
use crate::execution::runtime::{Engine, Stop};
fn current(engine: &Engine, ticket: u64) -> bool {
    engine.call_ticket() == Some(ticket)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_external_calls() -> u32 {
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(Engine::external_calls)))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_owner() -> u64 {
    CONTEXT.with_borrow(|c| c.owner)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_call_ticket() -> u64 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().and_then(Engine::call_ticket).unwrap_or(0))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_call_check(owner: u64, ticket: u64) -> u32 {
    CONTEXT.with_borrow(|c| {
        u32::from(c.owner == owner && c.engine.as_ref().is_some_and(|e| current(e, ticket)))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_fs_base() -> u64 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().map_or(0, |e| e.cpu.fs_base))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_call_resume(
    owner: u64,
    ticket: u64,
    value: u64,
    has_fs: u32,
    fs: u64,
) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        if c.owner != owner || has_fs > 1 {
            return 0;
        }
        let ok = c
            .engine
            .as_mut()
            .is_some_and(|e| e.resume_call(ticket, value, (has_fs == 1).then_some(fs)));
        if ok {
            c.stop = None;
        }
        u32::from(ok)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_call_exit(owner: u64, ticket: u64, status: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        if c.owner != owner || status > 255 {
            return 0;
        }
        let ok = c
            .engine
            .as_mut()
            .is_some_and(|e| e.exit_call(ticket, status as u8));
        if ok {
            c.stop = Some(Stop::Exit(status as u8));
        }
        u32::from(ok)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_call_prefix(
    owner: u64,
    ticket: u64,
    address: u64,
    length: u32,
    access: u32,
) -> i64 {
    CONTEXT.with_borrow(|c| {
        let Some(e) = &c.engine else {
            return -1;
        };
        if c.owner != owner || !current(e, ticket) || !matches!(access, 1 | 2) {
            return -1;
        }
        e.memory.ticket_prefix(address, length as usize, access as u8) as i64
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_call_copy_in(owner: u64, ticket: u64, address: u64, length: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let Some(e) = &c.engine else {
            return 0;
        };
        if c.owner != owner
            || !current(e, ticket)
            || length > 64 * 1024 * 1024
            || !e.memory.ticket_allows_copy(address, length as usize, READ)
        {
            return 0;
        }
        let Ok(bytes) = e.memory.bytes(address, length as usize) else {
            return 0;
        };
        c.input = bytes;
        1
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_input_pointer() -> u32 {
    CONTEXT.with_borrow(|c| c.input.as_ptr() as u32)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_call_copy_out(owner: u64, ticket: u64, address: u64) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let Some(e) = &mut c.engine else {
            return 0;
        };
        if c.owner != owner
            || !current(e, ticket)
            || !e.memory.ticket_allows_copy(address, c.input.len(), WRITE)
        {
            return 0;
        }
        u32::from(
            e.memory
                .write_bytes(address, &c.input, &mut e.index)
                .is_ok(),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_call_field(index: u32) -> u64 {
    CONTEXT.with_borrow(|c| {
        let Some(e) = &c.engine else {
            return 0;
        };
        if !e.call_pending {
            return 0;
        }
        match index {
            0 => e.cpu.registers[0],
            1..=6 => e.cpu.registers[[7, 6, 2, 10, 8, 9][index as usize - 1]],
            7 => e.cpu.pc,
            8 => e.cpu.fs_base,
            _ => 0,
        }
    })
}
