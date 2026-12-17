//! Owner-local memory for the admitted Linux static entry profile. This is a
//! page mapping and all-or-nothing byte interface, not an ISA executor.
use std::{collections::HashMap, num::NonZeroU8, ops::Range};

use crate::compiler::elf::{Image, Load, PAGE, USER_END};

use super::{initial_stack::{self, InitialStack, Request, StackError}, x86::State};

const PAGE_BYTES: usize = PAGE as usize;
const QWORD_BYTES: usize = 8;
const MASK_BITS: usize = u64::BITS as usize;
const _: () = assert!(PAGE % QWORD_BYTES as u64 == 0);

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

/// First denied mandatory qword in a positive-stride schedule. This is
/// metadata only; the runtime still determines whether its demand is paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeniedWord {
    pub rank: u64,
    pub fault: Fault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadRunError {
    ZeroStride,
    Wrap { rank: u64 },
}

/// Number of complete funded stores and the first denied byte, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WritePrefix {
    pub complete: u64,
    pub fault: Option<Fault>,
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

/// Covered qwords and the first zero-based rank in that prefix, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexedZero {
    pub covered: u64,
    pub first: Option<u64>,
}

pub struct Write<'a> {
    pub address: u64,
    pub bytes: &'a [u8],
}

/// The same exclusive owner is held across ordered authority, resource
/// preparation and an infallible commit. The internal iterator replays
/// immutable writes. Preparation may reserve capacity but must not publish
/// guest bytes, new pages or index changes.
#[inline]
pub(super) fn publish_owned<O, I, S, E>(
    owner: &mut O,
    writes: I,
    mut authorize: impl FnMut(&O, I::Item) -> Result<(), E>,
    prepare: impl FnOnce(&mut O, I, &mut S) -> Result<(), E>,
    commit: impl FnOnce(&mut O, I, S),
) -> Result<(), E>
where
    I: Clone + Iterator,
    S: Default,
{
    writes.clone().try_for_each(|write| authorize(owner, write))?;
    let mut ready = S::default();
    prepare(owner, writes.clone(), &mut ready)?;
    commit(owner, writes, ready);
    Ok(())
}

/// A nonempty byte period and its starting offset within that period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern<'a> {
    bytes: &'a [u8],
    phase: usize,
}

impl<'a> Pattern<'a> {
    pub fn new(bytes: &'a [u8], phase: u64) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        Some(Self { bytes, phase: (phase % bytes.len() as u64) as usize })
    }

    fn copy(self, offset: u64, into: &mut [u8]) {
        if self.bytes.len() == 1 {
            into.fill(self.bytes[0]);
            return;
        }
        let period = self.bytes.len();
        // Rust slices are at most isize::MAX bytes, so this sum fits usize.
        let phase = (self.phase + (offset % period as u64) as usize) % period;
        let seed = into.len().min(period);
        let tail = seed.min(period - phase);
        into[..tail].copy_from_slice(&self.bytes[phase..phase + tail]);
        into[tail..seed].copy_from_slice(&self.bytes[..seed - tail]);
        // Repeat the already written phase-aligned prefix, not individual
        // guest iterations. The amount of actual written data is unchanged.
        let mut done = seed;
        while done < into.len() {
            let more = done.min(into.len() - done);
            into.copy_within(..more, done);
            done += more;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Data<'a> {
    Bytes(&'a [u8]),
    Pattern { pattern: Pattern<'a>, length: u64 },
}

impl Data<'_> {
    fn len(self) -> u64 {
        match self {
            Self::Bytes(bytes) => bytes.len() as u64,
            Self::Pattern { length, .. } => length,
        }
    }

    fn copy(self, offset: u64, into: &mut [u8]) {
        match self {
            Self::Bytes(bytes) => {
                let at = offset as usize;
                into.copy_from_slice(&bytes[at..at + into.len()]);
            }
            Self::Pattern { pattern, .. } => pattern.copy(offset, into),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk<'a> {
    pub address: u64,
    pub data: Data<'a>,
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

/// Borrowed original bytes of one entirely file-backed, read-only span.
/// This carries no write authority and is never constructed from dirty RAM.
pub(super) struct ReadOnly<'a> {
    start:u64,
    bytes:&'a [u8],
}

impl ReadOnly<'_> {
    pub(super) fn word(&self,address:u64)->Option<u64> {
        let offset=usize::try_from(address.checked_sub(self.start)?).ok()?;
        let bytes=self.bytes.get(offset..)?.first_chunk::<8>()?;
        Some(u64::from_le_bytes(*bytes))
    }
}

/// The file and stack are never writable aliases of guest pages. Only a
/// written page is materialized. This instance installs no relocation.
#[derive(Debug)]
pub struct Memory<'a> {
    elf: &'a Image,
    stack: InitialStack,
    stack_zeros: StackZeros,
    extents: Vec<Extent>,
    dirty: HashMap<u64, Vec<u8>>,
    dirty_limit: usize,
}

impl<'a> Memory<'a> {
    pub fn prepare(
        elf: &'a Image, request: Request<'_>, max_dirty_pages: usize,
    ) -> Result<Self, MapError> {
        let stack = initial_stack::prepare(elf, request).map_err(MapError::Stack)?;
        let stack_zeros = StackZeros::build(&stack)?;
        let mut extents = Vec::new();
        extents.try_reserve_exact(elf.loads().len() + 1).map_err(|_| MapError::Capacity)?;
        for (index, load) in elf.loads().iter().enumerate() {
            extents.push(Extent::load(load, index, elf.file_bytes().len())?);
        }
        let addresses = stack.reservation();
        let at = extents.partition_point(|e| e.addresses.start < addresses.start);
        extents.insert(at, Extent { addresses, protection: Protection::STACK, initial: Initial::Stack });
        Ok(Self { elf, stack, stack_zeros, extents, dirty: HashMap::new(), dirty_limit: max_dirty_pages })
    }

    /// The image from which code and initial memory were admitted.
    pub fn origin(&self) -> &'a Image { self.elf }
    pub fn belongs_to(&self, image: &Image) -> bool { std::ptr::eq(self.elf, image) }
    pub fn initial_state(&self) -> State { self.stack.state() }
    pub fn dirty_pages(&self) -> usize { self.dirty.len() }

    /// Summarize a naturally aligned, unit-stride qword prefix inside
    /// the initialized RW stack suffix. No authority or data is claimed
    /// after `covered` words. None is an index miss, not an access fault.
    pub fn first_indexed_zero(&self, address: u64, limit: u64) -> Option<IndexedZero> {
        self.stack_zeros.query(address, limit)
    }

    pub fn check(&self, address: u64, length: usize, access: Access) -> Result<(), Fault> {
        self.check_span(address, length as u64, access)
    }

    pub fn check_span(&self, address: u64, length: u64, access: Access) -> Result<(), Fault> {
        let mut at = address;
        let mut left = length;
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

    /// Earliest denied qword among at most bound scheduled starts,
    /// address + rank * stride. The qword's complete byte extent must be
    /// no-wrap; a wrap after an earlier actual denial is not observed.
    /// A zero bound does not observe even the start address or stride.
    ///
    /// Only the owner's fixed permission metadata is consulted. A caller
    /// must not charge this permission frontier before funding that read.
    pub fn first_denied_qword(
        &self, address: u64, stride: u64, bound: u64,
    ) -> Result<Option<DeniedWord>, ReadRunError> {
        self.first_denied_read(address,stride,bound,NonZeroU8::new(QWORD_BYTES as u8).unwrap())
    }

    pub(crate) fn first_denied_read(
        &self,address:u64,stride:u64,bound:u64,width:NonZeroU8,
    )->Result<Option<DeniedWord>,ReadRunError> {
        if bound == 0 {
            return Ok(None);
        }
        if stride == 0 {
            return Err(ReadRunError::ZeroStride);
        }
        let width = u64::from(width.get());
        let mut rank = 0;
        let mut at = address;
        loop {
            let end = at.checked_add(width).ok_or(ReadRunError::Wrap { rank })?;
            let first = self.first_extent(at);
            let denied = || {
                let fault = self.check_span(at, width, Access::Read)
                    .expect_err("scheduled qword lacks full read authority");
                Ok(Some(DeniedWord { rank, fault }))
            };
            let Some(extent) = self.extents.get(first).filter(|extent| {
                extent.addresses.contains(&at) && extent.protection.allows(Access::Read)
            }) else {
                return denied();
            };
            let mut limit = extent.addresses.end;
            // Adjacent readable extents form one permission run, even if
            // their writable/executable bits or byte backings differ.
            for next in &self.extents[first + 1..] {
                if limit.checked_sub(end).is_some_and(|tail| tail / stride >= bound - rank - 1) {
                    return Ok(None);
                }
                if limit != next.addresses.start || !next.protection.allows(Access::Read) {
                    break;
                }
                limit = next.addresses.end;
            }
            let Some(tail) = limit.checked_sub(end) else {
                return denied();
            };
            let covered = 1 + tail / stride;
            if covered >= bound - rank {
                return Ok(None);
            }
            rank += covered;
            // Do not deny at the end of a run: the next scheduled start
            // may jump over the gap into another readable mapping.
            at = covered.checked_mul(stride).and_then(|n| at.checked_add(n))
                .ok_or(ReadRunError::Wrap { rank })?;
        }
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

    pub fn write_all(&mut self, writes: &[Write<'_>]) -> Result<(), WriteError> {
        self.publish(writes.iter().map(|w| Chunk { address: w.address, data: Data::Bytes(w.bytes) }))
    }

    pub fn write_pattern(
        &mut self, address: u64, length: u64, pattern: Pattern<'_>,
    ) -> Result<(), WriteError> {
        self.write_chunks(&[Chunk { address, data: Data::Pattern { pattern, length } }])
    }

    /// Every chunk is preflighted before any commit. Byte and periodic
    /// chunks publish in order, so later chunks win on overlaps.
    pub fn write_chunks(&mut self, chunks: &[Chunk<'_>]) -> Result<(), WriteError> {
        self.publish(chunks.iter().copied())
    }

    fn publish<'s>(
        &mut self, writes: impl Clone + Iterator<Item = Chunk<'s>>,
    ) -> Result<(), WriteError> {
        publish_owned(self, writes,
            |owner, write| {
                // No host-sized length conversion before the first denial.
                owner.check_span(write.address, write.data.len(), Access::Write).map_err(WriteError::Fault)
            },
            Self::stage_pages,
            Self::copy_ready,
        )
    }

    /// Read-only metadata for an already-authorized, funded byte prefix.
    /// The first uncovered page is not a guest permission fault. It
    /// names the first byte of this prefix without materialized backing.
    pub(super) fn first_unbacked_byte(&self,address:u64,length:u64)->(Option<u64>,u64) {
        let mut checked=0;
        let first=visit_pages(address,length,|at,_,_|{
            checked+=1;
            if self.dirty.contains_key(&page_start(at)) {Ok(())} else {Err(at)}
        }).err();
        (first,checked)
    }

    fn stage_pages<'s>(
        &mut self, writes: impl Iterator<Item = Chunk<'s>>, staging: &mut Option<HashMap<u64, Vec<u8>>>,
    ) -> Result<(), WriteError> {
        for write in writes {
            visit_pages(write.address, write.data.len(), |at, _, _| {
                let base = page_start(at);
                if self.dirty.contains_key(&base) {
                    return Ok(());
                }
                // Overwriting only existing pages needs no prepared table.
                let staging = staging.get_or_insert_with(HashMap::new);
                if staging.contains_key(&base) {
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
        if let Some(staging) = staging {
            self.dirty.try_reserve(staging.len()).map_err(|_| WriteError::Capacity)?;
        }
        Ok(())
    }

    fn copy_ready<'s>(
        &mut self, writes: impl Iterator<Item = Chunk<'s>>, staging: Option<HashMap<u64, Vec<u8>>>,
    ) {
        if let Some(staging) = staging {
            self.dirty.extend(staging);
        }
        for write in writes {
            visit_pages(write.address, write.data.len(), |at, offset, length| {
                let base = page_start(at);
                let into = (at - base) as usize;
                let page = self.dirty.get_mut(&base).expect("preflight reserved each written page");
                write.data.copy(offset, &mut page[into..into + length]);
                self.stack_zeros.store(base, at, length, page);
                Ok::<_, std::convert::Infallible>(())
            }).unwrap();
        }
    }

    /// A page-rounded load extent is disjoint from all other extents.
    /// A nonwritable one cannot become dirty under this owner; EOF
    /// padding and crossing into any other extent still use normal reads.
    pub(super) fn read_only(&self,range:Range<u64>)->Option<ReadOnly<'a>> {
        let extent=self.extents.get(self.first_extent(range.start))?;
        if range.start>=range.end || !extent.addresses.contains(&range.start)
            || range.end>extent.addresses.end || !extent.protection.r || extent.protection.w {
            return None;
        }
        let Initial::File(file)=&extent.initial else {return None;};
        let first=usize::try_from(range.start-extent.addresses.start).ok()?;
        let end=usize::try_from(range.end-extent.addresses.start).ok()?;
        let range_in_file=first..end;
        let bytes=self.elf.file_bytes().get(file.clone())?.get(range_in_file)?;
        Some(ReadOnly{start:range.start,bytes})
    }

    /// First byte in a half-open range that has owner write authority.
    /// Unmapped bytes do not have write authority; this is not a read
    /// permission test and never consumes or manufactures a guest fault.
    pub(crate) fn first_writable_byte(&self, range: Range<u64>) -> Option<u64> {
        if range.start >= range.end { return None; }
        self.extents[self.first_extent(range.start)..].iter()
            .take_while(|e| e.addresses.start < range.end)
            .find(|e| e.protection.w)
            .map(|e| e.addresses.start.max(range.start))
    }

    /// Permission-only cut for contiguous stores with low-first bytes in
    /// each slot. Reverse traversal selects the first *slot* in source
    /// order before asking the normal permission checker for its byte.
    pub(crate) fn repeated_write_prefix(
        &self, first: u64, width: NonZeroU8, count: u64, descending: bool,
    ) -> WritePrefix {
        let all = WritePrefix { complete: count, fault: None };
        if count == 0 { return all; }
        let width = u64::from(width.get());
        if let Err(fault) = self.check_span(first, width, Access::Write) {
            return WritePrefix { complete: 0, fault: Some(fault) };
        }
        if count == 1 { return all; }

        // The first slot is wholly in user space, so a later traversal
        // meets a denied user boundary before modular wrapping is possible.
        if !descending {
            let span = (u128::from(count) * u128::from(width))
                .min(u128::from(USER_END + 1 - first)) as u64;
            return match self.check_span(first, span, Access::Write) {
                Ok(()) => all,
                Err(fault) => WritePrefix {
                    complete: (fault.address - first) / width, fault: Some(fault),
                },
            };
        }

        let distance = u128::from(count - 1) * u128::from(width);
        let bottom = first - distance.min(u128::from(first - (PAGE - 1))) as u64;
        let mut cursor = first;
        let mut extent = self.first_extent(cursor - 1);
        while cursor > bottom {
            let byte = cursor - 1;
            let writable = self.extents.get(extent)
                .filter(|e| e.addresses.contains(&byte) && e.protection.w && byte >= PAGE);
            if let Some(e) = writable {
                cursor = e.addresses.start.max(bottom);
                extent = extent.checked_sub(1).unwrap_or(self.extents.len());
            } else {
                let complete = (first + width - 1 - byte) / width;
                let slot = first - complete * width;
                let fault = self.check_span(slot, width, Access::Write)
                    .expect_err("denied byte lies in the selected funded slot");
                return WritePrefix { complete, fault: Some(fault) };
            }
        }
        all
    }

    fn first_extent(&self, at: u64) -> usize {
        self.extents.partition_point(|e| e.addresses.end <= at)
    }

    fn copy_out(&self, address: u64, target: &mut [u8]) {
        let mut index = self.first_extent(address);
        visit_pages(address, target.len() as u64, |at, offset, length| {
            let offset = offset as usize;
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

/// Leaves mark exactly the zero qwords. At every higher level a bit marks
/// a nonempty child mask. The stack mapping is fixed for this owner's life.
#[derive(Debug)]
struct StackZeros {
    start: u64,
    words: usize,
    masks: Vec<Vec<u64>>,
}

impl StackZeros {
    fn build(stack: &InitialStack) -> Result<Self, MapError> {
        let start = stack.rsp();
        let bytes = stack.initialized_bytes();
        debug_assert_eq!(start % QWORD_BYTES as u64, 0);
        debug_assert_eq!(bytes.len() % QWORD_BYTES, 0);
        let words = bytes.len() / QWORD_BYTES;
        let mut leaves = Self::row(words)?;
        for (i, word) in bytes.chunks_exact(QWORD_BYTES).enumerate() {
            if word.iter().all(|&byte| byte == 0) {
                leaves[i / MASK_BITS] |= 1 << (i % MASK_BITS);
            }
        }
        let mut masks = Vec::new();
        let mut row = leaves;
        loop {
            masks.try_reserve(1).map_err(|_| MapError::Capacity)?;
            let next = if row.len() > 1 {
                let mut next = Self::row(row.len())?;
                for (i, &child) in row.iter().enumerate() {
                    if child != 0 {
                        next[i / MASK_BITS] |= 1 << (i % MASK_BITS);
                    }
                }
                Some(next)
            } else {
                None
            };
            masks.push(row);
            let Some(next) = next else { break };
            row = next;
        }
        Ok(Self { start, words, masks })
    }

    fn row(bits: usize) -> Result<Vec<u64>, MapError> {
        let size = bits.div_ceil(MASK_BITS);
        let mut row = Vec::new();
        row.try_reserve_exact(size).map_err(|_| MapError::Capacity)?;
        row.resize(size, 0);
        Ok(row)
    }

    fn query(&self, address: u64, limit: u64) -> Option<IndexedZero> {
        let bytes = address.checked_sub(self.start)?;
        if bytes % QWORD_BYTES as u64 != 0 {
            return None;
        }
        let from = usize::try_from(bytes / QWORD_BYTES as u64).ok()?;
        if from >= self.words {
            return None;
        }
        let covered = limit.min((self.words - from) as u64);
        let first = if covered == 0 {
            None
        } else {
            self.next(from).map(|i| (i - from) as u64).filter(|&at| at < covered)
        };
        Some(IndexedZero { covered, first })
    }

    fn next(&self, mut start: usize) -> Option<usize> {
        for (level, row) in self.masks.iter().enumerate() {
            let block = start / MASK_BITS;
            let right = row.get(block)? & (u64::MAX << (start % MASK_BITS));
            if right != 0 {
                let mut at = block * MASK_BITS + right.trailing_zeros() as usize;
                for smaller in self.masks[..level].iter().rev() {
                    at = at * MASK_BITS + smaller[at].trailing_zeros() as usize;
                }
                return Some(at);
            }
            // The suffix of this block had no zero. Ask the parent for
            // the first nonempty block strictly after the block we ruled out.
            start = block + 1;
        }
        None
    }

    fn store(&mut self, base: u64, start: u64, length: usize, page: &[u8]) {
        let width = QWORD_BYTES as u64;
        let first = start.max(self.start);
        let end = (start + length as u64).min(self.start + self.words as u64 * width);
        if first >= end {
            return;
        }
        // Naturally aligned qwords never straddle a page. Each committed
        // chunk refreshes the words it overlaps, including partial writes.
        let lo = (first - self.start) / width;
        let hi = (end - self.start).div_ceil(width);
        for word in lo..hi {
            let at = (self.start + word * width - base) as usize;
            let zero = page[at..at + QWORD_BYTES].iter().all(|&byte| byte == 0);
            self.set(word as usize, zero);
        }
    }

    fn set(&mut self, mut at: usize, mut present: bool) {
        for row in &mut self.masks {
            let bit = 1 << (at % MASK_BITS);
            at /= MASK_BITS;
            let block = &mut row[at];
            let nonempty = *block != 0;
            *block = if present { *block | bit } else { *block & !bit };
            present = *block != 0;
            if present == nonempty {
                break;
            }
        }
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
    address: u64, length: u64, mut take: impl FnMut(u64, u64, usize) -> Result<(), E>,
) -> Result<(), E> {
    let mut offset = 0;
    while offset < length {
        // Only used after an owner-range check; all following bytes are in
        // range and cannot overflow, regardless of the host pointer width.
        let at = address + offset;
        let size = (length - offset).min(PAGE - (at % PAGE));
        take(at, offset, size as usize)?;
        offset += size;
    }
    Ok(())
}
