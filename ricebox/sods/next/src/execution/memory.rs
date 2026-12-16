//! Owner-local memory for the admitted Linux static entry profile. This is a
//! page mapping and all-or-nothing byte interface, not an ISA executor.
use std::{collections::HashMap, ops::Range};

use crate::compiler::elf::{Image, Load, PAGE, USER_END};

use super::{initial_stack::{self, InitialStack, Request, StackError}, x86::State};

const PAGE_BYTES: usize = PAGE as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access { Read, Write, Execute }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultCause { OutsideUser, Unmapped, Permission }

/// First byte which does not have the requested owner-local authority. The
/// CPU still classifies architectural exceptions and their precedence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub address: u64,
    pub access: Access,
    pub cause: FaultCause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteError {
    Fault(Fault),
    Capacity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    Stack(StackError),
    Address { index: usize },
    Protection { index: usize },
    ReadOnlyBss { index: usize },
    Capacity,
}

pub struct Write<'a> {
    pub address: u64,
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Protection {
    r: bool,
    w: bool,
    x: bool,
}

impl Protection {
    const STACK: Self = Self { r: true, w: true, x: false };

    fn allows(self, access: Access) -> bool {
        match access {
            Access::Read => self.r,
            Access::Write => self.w,
            Access::Execute => self.x,
        }
    }
}

#[derive(Debug)]
enum Initial {
    File(Range<usize>),
    Stack,
}

#[derive(Debug)]
struct Extent {
    addresses: Range<u64>,
    protection: Protection,
    initial: Initial,
}

/// The file and stack are never writable aliases of guest pages. Only a
/// written page is materialized. This instance installs no relocation.
#[derive(Debug)]
pub struct Memory<'a> {
    elf: &'a Image,
    stack: InitialStack,
    extents: Vec<Extent>,
    dirty: HashMap<u64, Vec<u8>>,
    dirty_limit: usize,
}

impl<'a> Memory<'a> {
    pub fn prepare(
        elf: &'a Image, request: Request<'_>, max_dirty_pages: usize,
    ) -> Result<Self, MapError> {
        let stack = initial_stack::prepare(elf, request).map_err(MapError::Stack)?;
        let mut extents = Vec::new();
        extents.try_reserve_exact(elf.loads().len() + 1).map_err(|_| MapError::Capacity)?;
        for (index, load) in elf.loads().iter().enumerate() {
            extents.push(Extent::load(load, index, elf.file_bytes().len())?);
        }
        let addresses = stack.reservation();
        let at = extents.partition_point(|e| e.addresses.start < addresses.start);
        extents.insert(at, Extent { addresses, protection: Protection::STACK, initial: Initial::Stack });
        Ok(Self { elf, stack, extents, dirty: HashMap::new(), dirty_limit: max_dirty_pages })
    }

    /// The image from which code and initial memory were admitted.
    pub fn origin(&self) -> &'a Image { self.elf }
    pub fn belongs_to(&self, image: &Image) -> bool { std::ptr::eq(self.elf, image) }
    pub fn initial_state(&self) -> State { self.stack.state() }
    pub fn dirty_pages(&self) -> usize { self.dirty.len() }

    pub fn check(&self, address: u64, length: usize, access: Access) -> Result<(), Fault> {
        let mut at = address;
        let mut left = length as u64;
        let mut slot = self.first_extent(at);
        while left != 0 {
            let error = |cause| Fault { address: at, access, cause };
            if !(PAGE..USER_END).contains(&at) {
                return Err(error(FaultCause::OutsideUser));
            }
            let extent = self.extents.get(slot).filter(|e| e.addresses.contains(&at))
                .ok_or_else(|| error(FaultCause::Unmapped))?;
            if !extent.protection.allows(access) {
                return Err(error(FaultCause::Permission));
            }
            let n = left.min(extent.addresses.end - at);
            at += n;
            left -= n;
            slot += 1;
        }
        Ok(())
    }

    pub fn read<const N: usize>(&self, address: u64) -> Result<[u8; N], Fault> {
        let mut data = [0; N];
        self.read_into(address, &mut data)?;
        Ok(data)
    }

    pub fn read_into(&self, address: u64, target: &mut [u8]) -> Result<(), Fault> {
        self.check(address, target.len(), Access::Read)?;
        self.copy_out(address, target);
        Ok(())
    }

    pub fn fetch<const N: usize>(&self, address: u64) -> Result<[u8; N], Fault> {
        self.check(address, N, Access::Execute)?;
        let mut data = [0; N];
        self.copy_out(address, &mut data);
        Ok(data)
    }

    pub fn write_exact(&mut self, address: u64, bytes: &[u8]) -> Result<(), WriteError> {
        self.write_all(&[Write { address, bytes }])
    }

    /// Verify all permissions and reserve all new storage before the first
    /// mutation. On success, overlapping writes publish in the given order.
    pub fn write_all(&mut self, writes: &[Write<'_>]) -> Result<(), WriteError> {
        for write in writes {
            self.check(write.address, write.bytes.len(), Access::Write).map_err(WriteError::Fault)?;
        }
        let mut staging = HashMap::new();
        for write in writes {
            visit_pages(write.address, write.bytes.len(), |at, _, _| {
                let base = page_start(at);
                if self.dirty.contains_key(&base) || staging.contains_key(&base) {
                    return Ok(());
                }
                if staging.len() >= self.dirty_limit - self.dirty.len() {
                    return Err(WriteError::Capacity);
                }
                staging.try_reserve(1).map_err(|_| WriteError::Capacity)?;
                let mut bytes = Vec::new();
                bytes.try_reserve_exact(PAGE_BYTES).map_err(|_| WriteError::Capacity)?;
                bytes.resize(PAGE_BYTES, 0);
                let extent = &self.extents[self.first_extent(base)];
                self.copy_initial(extent, base, &mut bytes);
                staging.insert(base, bytes);
                Ok(())
            })?;
        }
        self.dirty.try_reserve(staging.len()).map_err(|_| WriteError::Capacity)?;
        self.dirty.extend(staging);
        for write in writes {
            visit_pages(write.address, write.bytes.len(), |at, offset, length| {
                let base = page_start(at);
                let into = (at - base) as usize;
                let page = self.dirty.get_mut(&base).expect("preflight reserved each written page");
                page[into..into + length].copy_from_slice(&write.bytes[offset..offset + length]);
                Ok::<_, std::convert::Infallible>(())
            }).unwrap();
        }
        Ok(())
    }

    fn first_extent(&self, at: u64) -> usize {
        self.extents.partition_point(|e| e.addresses.end <= at)
    }

    fn copy_out(&self, address: u64, target: &mut [u8]) {
        let mut index = self.first_extent(address);
        visit_pages(address, target.len(), |at, offset, length| {
            let base = page_start(at);
            if at >= self.extents[index].addresses.end {
                index += 1;
            }
            let target = &mut target[offset..offset + length];
            if let Some(page) = self.dirty.get(&base) {
                let from = (at - base) as usize;
                target.copy_from_slice(&page[from..from + length]);
            } else {
                self.copy_initial(&self.extents[index], at, target);
            }
            Ok::<_, std::convert::Infallible>(())
        }).unwrap();
    }

    fn copy_initial(&self, extent: &Extent, at: u64, target: &mut [u8]) {
        let (start, bytes) = match &extent.initial {
            Initial::File(range) => (extent.addresses.start, &self.elf.file_bytes()[range.clone()]),
            Initial::Stack => (self.stack.rsp(), self.stack.initialized_bytes()),
        };
        let first = at.max(start);
        let end = (at + target.len() as u64).min(start + bytes.len() as u64);
        if end <= first {
            target.fill(0);
            return;
        }
        let offset = (first - at) as usize;
        let copied = (end - first) as usize;
        let from = (first - start) as usize;
        target[..offset].fill(0);
        target[offset..offset + copied].copy_from_slice(&bytes[from..from + copied]);
        target[offset + copied..].fill(0);
    }
}

impl Extent {
    fn load(load: &Load, index: usize, file_length: usize) -> Result<Self, MapError> {
        let front = page_start(load.addresses.start);
        let end = (load.addresses.end + PAGE - 1) & !(PAGE - 1);
        if front < PAGE || end > USER_END {
            return Err(MapError::Address { index });
        }
        let protection = Protection {
            r: load.permissions.read(), w: load.permissions.write(), x: load.permissions.execute(),
        };
        // Scope excludes protection-key and inferred read/execute behavior.
        if !protection.r && (protection.w || protection.x) {
            return Err(MapError::Protection { index });
        }
        let bss = (load.file.len() as u64) < load.addresses.end - load.addresses.start;
        // The kernel may be unable to padzero a nonwritable partial page.
        // Do not invent file or zero bytes for that out-of-scope form.
        if bss && !protection.w {
            return Err(MapError::ReadOnlyBss { index });
        }
        let file = if load.file.is_empty() {
            0..0
        } else {
            let start = load.file.start & !(PAGE_BYTES - 1);
            let limit = if bss {
                load.file.end
            } else {
                // Full file pages are visible, with EOF padding where needed.
                start + ((end - front).min((file_length - start) as u64) as usize)
            };
            start..limit
        };
        Ok(Self { addresses: front..end, protection, initial: Initial::File(file) })
    }
}

fn page_start(at: u64) -> u64 { at & !(PAGE - 1) }

fn visit_pages<E>(
    address: u64, length: usize, mut take: impl FnMut(u64, usize, usize) -> Result<(), E>,
) -> Result<(), E> {
    let mut offset = 0;
    while offset < length {
        // Only used after an owner-range check; all following bytes are in
        // range and cannot overflow, regardless of the host pointer width.
        let at = address + offset as u64;
        let size = (length - offset).min((PAGE - (at % PAGE)) as usize);
        take(at, offset, size)?;
        offset += size;
    }
    Ok(())
}
