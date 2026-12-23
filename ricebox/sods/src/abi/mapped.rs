//! Typed I/O table bindings preserve the standalone root's import ABI. The OS
//! owns data memory; Rust alone decodes instructions and commits CPU state.
use super::CONTEXT;
use crate::{
    memory::index::ByteSource,
    cpu::Cpu,
    memory::{EXECUTE, ExternalMemory, Fault, READ, WRITE},
    execution::runtime::{Engine, Stop},
};
struct Binding {
    fetch: u32,
    copy: u32,
    probe: u32,
    epoch: u32,
    valid: u32,
}
impl Binding {
    fn fault(address: u64, access: u8) -> Fault {
        Fault {
            address,
            access,
            present: false,
        }
    }
    fn copy(
        &self,
        address: u64,
        pointer: *const u8,
        length: usize,
        write: bool,
    ) -> Result<(), Fault> {
        if length == 0 {
            return Ok(());
        }
        let access = if write { WRITE } else { READ };
        if address.checked_add(length as u64 - 1).is_none() {
            return Err(Self::fault(address, access));
        }
        // The embedding installs these callbacks using the declared Wasm type.
        let call: extern "C" fn(u64, u32, u32, u32) -> u32 =
            unsafe { std::mem::transmute(self.copy as usize) };
        if call(address, pointer as u32, length as u32, u32::from(write)) == 1 {
            Ok(())
        } else {
            Err(Self::fault(address, access))
        }
    }
}
impl ExternalMemory for Binding {
    fn fetch(&self, address: u64) -> Result<(u8, ByteSource), Fault> {
        let call: extern "C" fn(u64, u32) -> u32 =
            unsafe { std::mem::transmute(self.fetch as usize) };
        let mut byte = 0u8;
        let id = call(address, &mut byte as *mut u8 as u32);
        let frame = id.checked_sub(1).ok_or(Self::fault(address, EXECUTE))?;
        Ok((
            byte,
            ByteSource {
                frame,
                mapping: frame,
                offset: (address & 4095) as u16,
            },
        ))
    }
    fn read(&self, address: u64, bytes: &mut [u8]) -> Result<(), Fault> {
        self.copy(address, bytes.as_mut_ptr(), bytes.len(), false)
    }
    fn write(&self, address: u64, bytes: &[u8]) -> Result<(), Fault> {
        self.copy(address, bytes.as_ptr(), bytes.len(), true)
    }
    fn permits(&self, address: u64, length: usize, access: u8) -> bool {
        let call: extern "C" fn(u64, u64, u32) -> u32 =
            unsafe { std::mem::transmute(self.probe as usize) };
        call(address, length as u64, access as u32) == 1
    }
    fn epoch(&self) -> u64 {
        let call: extern "C" fn() -> u64 = unsafe { std::mem::transmute(self.epoch as usize) };
        call()
    }
    fn authorized(&self, address: u64, source: ByteSource) -> bool {
        let call: extern "C" fn(u64, u32) -> u32 =
            unsafe { std::mem::transmute(self.valid as usize) };
        call(address, source.frame) == 1
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_mapped_new(
    entry: u64,
    stack: u64,
    fetch: u32,
    copy: u32,
    probe: u32,
    epoch: u32,
    valid: u32,
) -> u32 {
    if super::program::active() || super::acknowledged_locked() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let Some(owner) = c.owner.checked_add(1) else {
            return 0;
        };
        if entry & 0xffff_ffff == 0xffff_ffff {
            return 0;
        }
        c.owner = owner;
        c.stop = None;
        c.engine = Some(Engine::mapped(
            entry,
            stack,
            Box::new(Binding {
                fetch,
                copy,
                probe,
                epoch,
                valid,
            }),
        ));
        1
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_context_word(index: u32) -> u64 {
    CONTEXT.with_borrow(|c| {
        let Some(e) = &c.engine else {
            return 0;
        };
        match index {
            0..=15 => e.cpu.registers[index as usize],
            16 => e.cpu.pc,
            17 => e.cpu.flags,
            18 => e.cpu.fs_base,
            19 => e.cpu.mxcsr as u64,
            20..=51 => {
                let n = (index - 20) as usize;
                u64::from_le_bytes(
                    e.cpu.vectors[n / 2][n % 2 * 8..n % 2 * 8 + 8]
                        .try_into()
                        .unwrap(),
                )
            }
            _ => 0,
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_mapped_enter(owner: u64) -> u32 {
    if super::program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        if c.owner != owner
            || !matches!(
                c.stop,
                Some(Stop::Budget | Stop::Syscall | Stop::PreparationRequested { .. })
            )
            || c.input.len() != 52 * 8
        {
            return 0;
        }
        let word = |n| u64::from_le_bytes(c.input[n * 8..n * 8 + 8].try_into().unwrap());
        let mut cpu = Cpu::default();
        for (n, r) in cpu.registers.iter_mut().enumerate() {
            *r = word(n);
        }
        cpu.pc = word(16);
        cpu.flags = word(17);
        cpu.fs_base = word(18);
        if word(19) > 0xffff {
            return 0;
        }
        cpu.mxcsr = word(19) as u32;
        for n in 0..32 {
            cpu.vectors[n / 2][n % 2 * 8..n % 2 * 8 + 8]
                .copy_from_slice(&word(n + 20).to_le_bytes());
        }
        if !c.engine.as_mut().is_some_and(|e| e.enter(cpu)) {
            return 0;
        }
        c.stop = None;
        1
    })
}
