//! Boot is an input contract. Execution uses sods_run and the normal
//! context and accounting exports, including zero-budget observations.
use super::{CONTEXT, Engine};

/// Bytes from or for the host, erased after use: a saved machine is its whole
/// memory, including what has been released.
struct Input(Vec<u8>);
impl std::ops::Deref for Input {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}
impl Drop for Input {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&mut self.0);
    }
}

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
        let bytes = Input(std::mem::take(&mut c.input));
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
pub extern "C" fn sods_transmit(line: u32) -> i32 {
    CONTEXT.with_borrow_mut(|c| c.engine.as_mut().and_then(|e| e.transmit(line as usize)).map_or(-1, i32::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_receive(byte: u32, line: u32) -> u32 {
    let Ok(byte) = u8::try_from(byte) else { return 0 };
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(|e| e.receive(line as usize, byte))))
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
        let data = Input(std::mem::take(&mut c.input));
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
        let (out, err) = (Input(out), Input(err));
        drop(Input(std::mem::take(&mut c.input)));
        c.input.reserve_exact(5 + out.len() + err.len());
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

/// The machine is the original of copies: translate sooner what repeats.
#[unsafe(no_mangle)]
pub extern "C" fn sods_batch_copies() {
    if super::program::active() || super::acknowledged_locked() { return; }
    CONTEXT.with_borrow_mut(|c| if let Some(engine) = &mut c.engine { engine.expect_copies(); });
}

/// Get ready to be copied. The last request's memory is rolled back now
/// instead of by the next one, and the evidence for translations that are
/// not worth it so far is dropped.
#[unsafe(no_mangle)]
pub extern "C" fn sods_batch_settle() {
    if super::program::active() || super::acknowledged_locked() { return; }
    CONTEXT.with_borrow_mut(|c| {
        drop(Input(std::mem::take(&mut c.input)));
        if let Some(engine) = &mut c.engine {
            engine.settle_batch();
            engine.forget_evidence();
        }
    });
    #[cfg(target_arch = "wasm32")]
    erase_free_memory();
}

/// Take every free block of at least half a page, largest first, and erase
/// it. All memory after the last word in use or ever used is zero already,
/// so a block that reaches there says that none of its size is left. It goes
/// back at once and serves the smaller sizes too. Saving again finds it
/// free, and the memory does not grow with each save.
#[cfg(target_arch = "wasm32")]
fn erase_free_memory() {
    use std::alloc::{Layout, alloc, dealloc};
    // The allocator marks the end of its memory and of each block.
    const MARKS: usize = 128;
    let mut end = core::arch::wasm32::memory_size::<0>() * 65536 - MARKS;
    // SAFETY: every address read is in linear memory.
    while unsafe { (end as *const u64).sub(1).read_volatile() } == 0 { end -= 8; }
    // Each held block names the one before it, so holding needs no memory.
    let mut held: *mut u8 = core::ptr::null_mut();
    let mut size = 1 << 20;
    while size >= 2048 {
        let layout = Layout::from_size_align(size, 8).unwrap();
        loop {
            // SAFETY: a block is written and released only while it is held.
            unsafe {
                let block = alloc(layout);
                if block.is_null() { break; }
                if block as usize + size + MARKS > end { dealloc(block, layout); break; }
                block.write_bytes(0, size);
                block.cast::<(*mut u8, usize)>().write((held, size));
                held = block;
            }
        }
        size /= 2;
    }
    while !held.is_null() {
        // SAFETY: `held` was allocated above with the size it names.
        unsafe {
            let (next, size) = held.cast::<(*mut u8, usize)>().replace((core::ptr::null_mut(), 0));
            dealloc(held, Layout::from_size_align(size, 8).unwrap());
            held = next;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_abandon_batch() {
    if super::program::active() || super::acknowledged_locked() { return; }
    CONTEXT.with_borrow_mut(|c| {
        if let Some(engine) = &mut c.engine { engine.abandon_batch(); }
    });
}

/// Attach a device before the first run. The input holds its kind, its
/// features, the number of its queues, the size of each, then its
/// configuration bytes. All numbers are 32 bits.
#[unsafe(no_mangle)]
pub extern "C" fn sods_device_attach() -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let input = Input(std::mem::take(&mut c.input));
        let word = |i: usize| Some(u32::from_le_bytes(input.get(4 * i..4 * i + 4)?.try_into().ok()?));
        let device = (|| {
            let queues = word(2)? as usize;
            if queues > 8 { return None; }
            let sizes = (0..queues).map(|i| u16::try_from(word(3 + i)?).ok()).collect::<Option<Vec<_>>>()?;
            crate::system::pc::Device::new(word(0)?, word(1)?, &sizes, input.get(4 * (3 + queues)..)?)
        })();
        let Some((device, e)) = device.zip(c.engine.as_mut()) else { return 0 };
        u32::from(e.attach_device(device))
    })
}

/// The next announced request, or 0: the device, the queue, the token, the
/// number of bytes, the room for an answer, then the bytes.
#[unsafe(no_mangle)]
pub extern "C" fn sods_device_next() -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let Some(r) = c.engine.as_mut().and_then(Engine::device_request) else { return 0 };
        c.input.clear();
        for n in [r.device, r.queue, r.token, r.bytes.len() as u32, r.room] {
            c.input.extend_from_slice(&n.to_le_bytes());
        }
        c.input.extend_from_slice(&r.bytes);
        c.input.as_ptr() as u32
    })
}

/// Answer a request with the input.
#[unsafe(no_mangle)]
pub extern "C" fn sods_device_reply(device: u32, queue: u32, token: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let bytes = std::mem::take(&mut c.input);
        u32::from(c.engine.as_mut().is_some_and(|e| e.device_reply(device, queue, token, &bytes)))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_device_config(device: u32, at: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let bytes = std::mem::take(&mut c.input);
        u32::from(c.engine.as_mut().is_some_and(|e| e.device_config(device, at, &bytes)))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_device_restart() {
    CONTEXT.with_borrow_mut(|c| if let Some(e) = &mut c.engine { e.device_restart(); });
}

/// Follow a real clock from this wall time, in seconds since 2000.
/// Returns the units in one second, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn sods_live(epoch: u64) -> u64 {
    CONTEXT.with_borrow_mut(|c| match &mut c.engine {
        Some(e) => if e.follow_clock(epoch) { crate::system::pc::TICKS_PER_SECOND << e.cpu.clock } else { 0 },
        None => 0,
    })
}

/// Units until a live machine wakes by itself, -1 for never, -2 if it is
/// not idle.
#[unsafe(no_mangle)]
pub extern "C" fn sods_idle() -> i64 {
    CONTEXT.with_borrow_mut(|c| match c.engine.as_mut().and_then(Engine::idle) {
        Some(units) => i64::try_from(units).unwrap_or(-1),
        None => -2,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_elapse(units: u64) {
    CONTEXT.with_borrow_mut(|c| if let Some(e) = &mut c.engine { e.elapse(units); });
}
