//! Boot is an input contract. Execution uses sods_run and the normal
//! context and accounting exports, including zero-budget observations.
use super::{CONTEXT, Engine};

#[unsafe(no_mangle)]
pub extern "C" fn sods_linux(kernel: u32, ramdisk: u32, ram: u32) -> u32 {
    sods_linux_boot(kernel, ramdisk, ram, 0, 0, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_linux_boot(
    kernel: u32, ramdisk: u32, ram: u32, size: u32, kind: u32, seed_len: u32,
) -> u32 {
    use crate::system::pc::MemoryImage;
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
        let Some((initrd, rest)) = rest.split_at_checked(ramdisk as usize) else { return 0 };
        let Some((extra, rest)) = rest.split_at_checked(size as usize) else { return 0 };
        let Some((seed, cmd)) = rest.split_at_checked(seed_len as usize) else { return 0 };
        let seed = match seed.try_into() {
            Ok(bytes) => Some(bytes),
            Err(_) if seed.is_empty() => None,
            Err(_) => return 0,
        };
        let memory = match kind {
            0 if size == 0 => None,
            2 => Some(MemoryImage::Reserved(extra)),
            12 => Some(MemoryImage::Persistent(extra)),
            3 => Some(MemoryImage::Batch(extra)),
            _ => return 0,
        };
        let Ok(engine) = Engine::linux_boot(image, initrd, cmd, ram as usize, memory, seed) else { return 0 };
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

#[unsafe(no_mangle)]
pub extern "C" fn sods_batch(arg_len: u32) -> i32 { submit(arg_len, false) }

/// Run up to the program's first look at its input.
#[unsafe(no_mangle)]
pub extern "C" fn sods_batch_prepare(arg_len: u32) -> i32 { submit(arg_len, true) }

fn submit(arg_len: u32, prepare: bool) -> i32 {
    if super::program::active() || super::acknowledged_locked() { return -1; }
    CONTEXT.with_borrow_mut(|c| {
        let data = std::mem::take(&mut c.input);
        let Some((seed, rest)) = data.split_at_checked(32) else { return -1 };
        let Some((args, input)) = rest.split_at_checked(arg_len as usize) else { return -1 };
        let Some(e) = c.engine.as_mut() else { return -1 };
        let Some(n) = e.submit_batch(args, (!prepare).then_some(input), seed.try_into().unwrap()) else { return -1 };
        c.stop = None;
        n as i32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_batch_output() -> u32 {
    if super::program::active() || super::acknowledged_locked() { return 0; }
    CONTEXT.with_borrow_mut(|c| {
        let Some((status, out, err)) = c.engine.as_ref().and_then(Engine::batch_output) else { return 0 };
        c.input.clear();
        c.input.push(status);
        c.input.extend_from_slice(&(out.len() as u16).to_le_bytes());
        c.input.extend_from_slice(&(err.len() as u16).to_le_bytes());
        c.input.extend_from_slice(&out);
        c.input.extend_from_slice(&err);
        c.input.as_ptr() as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_batch_ready() -> u32 {
    CONTEXT.with_borrow(|c| u32::from(c.engine.as_ref().is_some_and(Engine::batch_ready)))
}

/// Drop the evidence for translations that are not worth it so far.
#[unsafe(no_mangle)]
pub extern "C" fn sods_batch_forget() {
    if super::program::active() || super::acknowledged_locked() { return; }
    CONTEXT.with_borrow_mut(|c| {
        if let Some(engine) = &mut c.engine { engine.forget_evidence(); }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_abandon_batch() {
    if super::program::active() || super::acknowledged_locked() { return; }
    CONTEXT.with_borrow_mut(|c| {
        if let Some(engine) = &mut c.engine { engine.abandon_batch(); }
    });
}
