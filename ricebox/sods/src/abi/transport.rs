//! Host I/O for a single synchronous run. Returning from a sink is the
//! checkpoint boundary; a guest frame is lent only to an installed snapshot sink.
use crate::exec::Io;
use std::cell::Cell;

thread_local! {static CLOCK: Cell<Option<u32>> = const { Cell::new(None) };}
#[unsafe(no_mangle)]
pub extern "C" fn sods_clock(slot: u32) {
    CLOCK.set(Some(slot));
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "io")]
unsafe extern "C" {
    #[link_name = "write"]
    fn host_write(fd: u32, address: u32, length: u32) -> i32;
}
/// Only the WebAssembly embedding provides an output stream.
#[cfg(not(target_arch = "wasm32"))]
unsafe fn host_write(_: u32, _: u32, _: u32) -> i32 {
    -9
}
#[derive(Default)]
pub(super) struct Transport {
    cooperative: bool,
    checkpoint: bool,
    snapshot: Option<extern "C" fn(u32, u32, u32) -> i32>,
}
impl Transport {
    pub(super) fn new(cooperative: bool, snapshot: Option<extern "C" fn(u32, u32, u32) -> i32>) -> Self {
        Self { cooperative, checkpoint: false, snapshot }
    }

    fn copied_write(&mut self, fd: u32, bytes: &[u8]) -> i64 {
        // Distinct, explicitly installed sink: the raw io.write import must
        // never receive a pointer into a guest frame.
        let result = self.snapshot.unwrap()(fd, bytes.as_ptr() as u32, bytes.len() as u32);
        self.checkpoint |= self.cooperative;
        i64::from(result)
    }
}
impl Io for Transport {
    fn snapshot_sink(&self) -> Option<fn(&mut Self, u32, &[u8]) -> i64> {
        self.snapshot.map(|_| Self::copied_write as fn(&mut Self, u32, &[u8]) -> i64)
    }
    fn clock(&mut self, kind: u32) -> Option<crate::exec::TimeSample> {
        CLOCK.with(|slot| {
            let slot = slot.get()?;
            // Only the embedding installs a function with this exact Wasm type.
            let sample: extern "C" fn(u32) -> i64 = unsafe { std::mem::transmute(slot as usize) };
            let milliseconds = sample(kind);
            Some(crate::exec::TimeSample {
                seconds: milliseconds.div_euclid(1000),
                nanoseconds: (milliseconds.rem_euclid(1000) * 1_000_000) as u32,
            })
        })
    }
    fn write(&mut self, fd: u32, bytes: &[u8]) -> i64 {
        let result = unsafe { host_write(fd, bytes.as_ptr() as u32, bytes.len() as u32) as i64 };
        // No callback or guest state is retained. A normal returned result is
        // committed by the syscall before the scheduler sees this checkpoint.
        self.checkpoint |= self.cooperative;
        result
    }
    fn take_checkpoint(&mut self) -> bool {
        std::mem::take(&mut self.checkpoint)
    }
}
