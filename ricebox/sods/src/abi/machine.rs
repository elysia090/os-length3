//! Boot is an input contract. Execution uses sods_run and the normal
//! context and accounting exports, including zero-budget observations.
use super::{CONTEXT, Engine};

#[unsafe(no_mangle)]
pub extern "C" fn sods_linux(kernel: u32, ramdisk: u32, ram: u32) -> u32 {
    if super::program::active() || super::acknowledged_locked() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let Some(owner) = c.owner.checked_add(1) else { return 0 };
        c.owner = owner;
        c.engine = None;
        c.stop = None;
        let bytes = std::mem::take(&mut c.input);
        let Some((image, rest)) = bytes.split_at_checked(kernel as usize) else { return 0 };
        let Some((initrd, cmd)) = rest.split_at_checked(ramdisk as usize) else { return 0 };
        let Ok(engine) = Engine::linux(image, initrd, cmd, ram as usize) else { return 0 };
        c.engine = Some(engine);
        1
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_physical(address: u64) -> i32 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().and_then(|e| e.physical(address)).map_or(-1, i32::from))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_mode() -> u32 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().map_or(0, Engine::mode_bits))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_transmit() -> i32 {
    CONTEXT.with_borrow_mut(|c| c.engine.as_mut().and_then(Engine::transmit).map_or(-1, i32::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_receive(byte: u32) -> u32 {
    let Ok(byte) = u8::try_from(byte) else { return 0 };
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(|e| e.receive(byte))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_instruction_byte(offset: u32) -> i32 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().and_then(|e| e.instruction_byte(offset)).map_or(-1, i32::from))
}
