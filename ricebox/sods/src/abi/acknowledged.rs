//! Private opt-in Wasm boundary. Peers are bound by the wrapper's actual one
//! receiver handle; numeric realm words in the transcript alone are not auth.

use super::{CONTEXT, program};
use crate::execution::runtime::acknowledged::Output;

pub(super) fn engine_has_output() -> bool {
    CONTEXT.with_borrow(|c| c.engine.as_ref().is_some_and(|e| e.acknowledged.is_some()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_ack_enable(owner: u64, realm_lo: u64, realm_hi: u64) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        u32::from(
            c.owner == owner
                && c.engine
                    .as_mut()
                    .is_some_and(|e| e.acknowledged_enable(owner, [realm_lo, realm_hi])),
        )
    })
}

fn apply(owner: u64, f: impl FnOnce(&mut Output) -> bool) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        u32::from(
            c.owner == owner
                && c.engine
                    .as_mut()
                    .and_then(|e| e.acknowledged.as_mut())
                    .is_some_and(f),
        )
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_ack_word(owner: u64, word: u32) -> u64 {
    CONTEXT.with_borrow(|c| {
        if c.owner != owner {
            return 0;
        }
        c.engine
            .as_ref()
            .and_then(|e| e.acknowledged.as_ref())
            .map_or(0, |out| out.word(word))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_ack_abort(owner: u64, local: u64) -> u32 {
    apply(owner, |out| out.abort(local))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_ack_issue(owner: u64, local: u64) -> u32 {
    apply(owner, |out| out.issue(local))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_ack_wire(owner: u64, local: u64) -> u64 {
    CONTEXT.with_borrow(|c| {
        if c.owner != owner {
            return 0;
        }
        c.engine
            .as_ref()
            .and_then(|e| e.acknowledged.as_ref())
            .and_then(|o| o.wire(local))
            .map_or(0, |wire| {
                ((wire.len() as u64) << 32) | u64::from(wire.as_ptr() as u32)
            })
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_ack_accept(owner: u64, local: u64) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        if c.owner != owner {
            return 0;
        }
        let Some(out) = c.engine.as_mut().and_then(|e| e.acknowledged.as_mut()) else {
            return 0;
        };
        u32::from(out.accept(local, &std::mem::take(&mut c.input)))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_ack_publish(owner: u64, local: u64) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        if c.owner != owner
            || !c
                .engine
                .as_mut()
                .is_some_and(|e| e.acknowledged_publish(local))
        {
            return 0;
        }
        c.stop = None;
        1
    })
}
