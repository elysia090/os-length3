//! The fresh physical owner for the checked 32-bit boot handoff.
//! The CPU path binds only checked intervals; devices are not implemented.

use crate::verifieder::boot::{self, PAGE, Plan, ProtectedEntry, X87Control};
use super::memory::{Write, publish_owned};
use std::{collections::BTreeMap,ops::Range};

pub use crate::compiler::x86::protected::KnownWord;
use crate::compiler::x86::{RegisterWrite, protected::Known};

const PAGE_BYTES: usize = PAGE as usize;
type Page = [u8; PAGE_BYTES];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    OutsideRam,
}

mod exception;
pub use exception::{DeliveryError, DeliveryRange};
pub use boot::exception::InterruptReturnError;
mod far;
mod interval;
mod paged_effect;
pub use far::{PagedReturnError,ReturnAccess};
pub use paged_effect::{PagedDescriptorError, PagedOperandError};
pub use interval::{Cut, Stop};

/// Fresh sparse RAM: checked immutable boot bytes, implicit zeros, and
/// owner-private pages materialized only when a validated write touches them.
pub struct ProtectedOwner<'a> {
    boot: Plan<'a>,
    state: ProtectedEntry,
    retired: u64,
    long:Option<WideRegisters>,
    x87:Option<X87Control>,
    private: BTreeMap<u32, Box<Page>>,
}

struct WideRegisters { known:Known, words:[u64;16] }

impl WideRegisters {
    fn projected(known:Known,word:&[u64])->Self {
        let words=std::array::from_fn(|i|known.read(word,i).value);
        Self {known,words}
    }

    fn loaded(&mut self,write:RegisterWrite,value:u64)->u64 {
        let lane=&mut self.words[write.register.index()];
        *lane=write.merge(*lane,value);
        self.known.written(write);
        *lane
    }

    fn handoff(gpr:[u32;8])->Self {
        let mut words=[0;16];
        for (word,low) in words.iter_mut().zip(gpr) { *word=u64::from(low); }
        Self {known:Known::handoff(),words}
    }
}

impl<'a> ProtectedOwner<'a> {
    pub fn attach(boot: Plan<'a>) -> Self {
        Self {
            state: boot.entry(),
            retired: 0,
            long:None,
            x87:None,
            boot,
            private: BTreeMap::new(),
        }
    }

    /// Inspect the installed semantic obligations without executing a guest instruction.
    pub fn capability_evidence(&self) -> boot::capability::Evidence {
        boot::capability::Evidence::from_bound_protected32(&self.boot)
    }

    pub fn entry(&self) -> ProtectedEntry {
        self.boot.entry()
    }

    pub fn state(&self) -> ProtectedEntry {
        self.state
    }

    /// The disclosed low view of each long-mode GPR, in encoding order.
    /// Unavailable high bits are not architectural zeros.
    pub fn long_registers(&self)->Option<[KnownWord;16]> {
        let wide=self.long.as_ref()?;
        Some(std::array::from_fn(|i|wide.known.read(&wide.words,i)))
    }

    /// Only the bound control projection, not an invented x87 data bank.
    pub fn x87_control(&self)->Option<X87Control> { self.x87 }

    pub fn private_pages(&self) -> usize {
        self.private.len()
    }

    pub fn read(&self, address: u32, output: &mut [u8]) -> Result<(), Fault> {
        if output.is_empty() {
            return Ok(());
        }
        let checked = boot::claim(address, output.len()).map_err(|_| Fault::OutsideRam)?;
        self.read_claimed(checked,output);
        Ok(())
    }

    fn read_claimed(&self,checked:Range<u32>,output:&mut [u8]) {
        if self.private.is_empty() {
            seed(&self.boot, checked.start, output);
            return;
        }
        let mut done = 0;
        for (base, offset, length) in windows(checked.start, checked.end) {
            let chunk = &mut output[done..done + length];
            if let Some(page) = self.private.get(&base) {
                chunk.copy_from_slice(&page[offset..offset + length]);
            } else {
                seed(&self.boot, base + offset as u32, chunk);
            }
            done += length;
        }
    }

    pub fn write(&mut self, address: u32, input: &[u8]) -> Result<(), Fault> {
        self.write_all(&[Write { address: u64::from(address), bytes: input }])
    }

    fn write_all(&mut self, writes: &[Write<'_>]) -> Result<(), Fault> {
        // Only actual writes are offered; no re-write of an omitted byte.
        let writes = writes.iter().filter(|write| !write.bytes.is_empty());
        publish_owned(self, writes,
            |_, write| {
                let at = u32::try_from(write.address).map_err(|_| Fault::OutsideRam)?;
                boot::claim(at, write.bytes.len()).map(drop).map_err(|_| Fault::OutsideRam)
            },
            // The physical store has no recoverable allocation error.
            |_, _, _| Ok(()),
            |owner, writes, ()| {
                for write in writes {
                    // Preflight bounded both the start and the exclusive end.
                    let start = write.address as u32;
                    owner.write_claimed(start..start + write.bytes.len() as u32, write.bytes);
                }
            },
        )
    }

    /// One checked full span in private writable RAM. A private CPU effect
    /// computes its update under the exclusive owner borrow, without an
    /// external call. The full value is written even if it did not change.
    fn modify_ram<const N:usize,T>(&mut self,address:u32,compute:impl FnOnce([u8;N])->([u8;N],T))
        -> Result<T,Fault>
    {
        let checked=boot::claim(address,N).map_err(|_| Fault::OutsideRam)?;
        let mut old=[0;N];
        self.read_claimed(checked.clone(),&mut old);
        let (next,result)=compute(old);
        self.write_claimed(checked,&next);
        Ok(result)
    }

    fn write_claimed(&mut self,checked:Range<u32>,input:&[u8]) {
        let mut done = 0;
        for (base, offset, length) in windows(checked.start, checked.end) {
            let page = self.private.entry(base).or_insert_with(|| {
                let mut bytes = Box::new([0; PAGE_BYTES]);
                seed(&self.boot, base, bytes.as_mut());
                bytes
            });
            page[offset..offset + length].copy_from_slice(&input[done..done + length]);
            done += length;
        }
    }
}

fn windows(mut address: u32, end: u32) -> impl Iterator<Item = (u32, usize, usize)> {
    std::iter::from_fn(move || {
        if address >= end {
            return None;
        }
        let offset = address % PAGE;
        let length = (end - address).min(PAGE - offset);
        let base = address - offset;
        address += length;
        Some((base, offset as usize, length as usize))
    })
}

// The caller checks the RAM interval. Copy provenance is sealed in Plan.
fn seed(boot: &Plan<'_>, address: u32, output: &mut [u8]) {
    output.fill(0);
    let end = address + output.len() as u32;
    for (source, bytes) in boot.copies() {
        let low = address.max(source);
        let high = end.min(source + bytes.len() as u32);
        if low < high {
            output[(low - address) as usize..(high - address) as usize]
                .copy_from_slice(&bytes[(low - source) as usize..(high - source) as usize]);
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod control_tests;

#[cfg(test)]
mod paging_tests;

#[cfg(test)]
mod cpuid_tests;

#[cfg(test)]
mod exception_tests;

#[cfg(test)]
mod branch_tests;

#[cfg(test)]
mod x87_tests;
