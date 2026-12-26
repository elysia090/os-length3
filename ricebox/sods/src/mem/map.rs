//! Frames and mappings: allocation, load extents, stacks, anonymous regions,
//! map, unmap and protect.
use super::*;

impl Memory {
    /// Resolve each unchanged run once. A caller needing actual pages
    /// still observes every identity and every watch in guest order.
    pub(super) fn visit_runs(
        &self, address: u64, length: usize, access: u8,
        mut visit: impl FnMut(ByteSource, usize, usize),
    ) -> Result<(), (usize, Fault)> {
        let mut done = 0;
        while done < length {
            let at = address.checked_add(done as u64)
                .ok_or((done, Fault { address, access, present: false }))?;
            let remaining = length - done;
            let (source, n) = if remaining <= PAGE - (at as usize & (PAGE - 1)) {
                (self.source(at, access).map_err(|e| (done, e))?, remaining)
            } else {
                let maps = self.maps.borrow();
                let (m, through) = maps.run(at >> 12, access)
                    .ok_or((done, Fault { address: at, access, present: false }))?;
                if m.permissions & access != access {
                    return Err((done, Fault { address: at, access, present: true }));
                }
                let source = ByteSource { frame: m.frame.slot, mapping: m.id, offset: (at & 4095) as u16 };
                (source, run_bytes(at, through, remaining))
            };
            visit(source, done, n);
            done += n;
        }
        Ok(())
    }

    pub(super) fn run_slice(&self, source: ByteSource, n: usize) -> &[u8] {
        let frame = &self.frames[source.frame as usize];
        let start = frame.offset + usize::from(source.offset);
        let end = start + n;
        &self.allocations[frame.allocation].read(end.next_multiple_of(PAGE))[start..end]
    }

    pub(super) fn frame_bytes(&self, slot: u32) -> &[u8] {
        let frame = &self.frames[slot as usize];
        &self.allocations[frame.allocation].read(frame.offset + PAGE)[frame.offset..]
    }
    #[inline]
    pub(super) fn frame_bytes_mut(&mut self, slot: u32) -> &mut [u8] {
        let frame = &self.frames[slot as usize];
        &mut self.allocations[frame.allocation].write(frame.offset + PAGE)[frame.offset..]
    }
    /// Reuse a fully unreferenced run, indexed by size, or allocate only the
    /// requested mapped pages. A growable heap reservation is never in this pool.
    pub(super) fn allocation(&mut self, bytes: usize) -> usize {
        self.lookups.set(None);
        let size = self
            .free_allocations
            .range(bytes..)
            .next()
            .or_else(|| self.free_allocations.last_key_value())
            .map(|(&n, _)| n);
        if let Some(size) = size {
            let pool = self.free_allocations.get_mut(&size).unwrap();
            let id = pool.pop().unwrap();
            if pool.is_empty() {
                self.free_allocations.remove(&size);
            }
            let allocation = &mut self.allocations[id];
            debug_assert_eq!(allocation.live_frames, 0);
            debug_assert!(!allocation.reserved);
            let previous = allocation.len();
            allocation.reuse(bytes);
            self.frame_work.allocated_zeroed += bytes.saturating_sub(previous) as u64;
            self.frame_work.cleared += bytes.min(previous) as u64;
            return id;
        }
        self.fresh_allocation(bytes, false)
    }

    pub(super) fn fresh_allocation(&mut self, bytes: usize, deferred: bool) -> usize {
        self.frame_work.allocated_zeroed += bytes as u64;
        let id = self.allocations.len();
        self.allocations.push(Allocation::new(bytes, deferred));
        id
    }

    /// Reserve all contiguous storage before the first frame becomes visible.
    /// A final zero-fill segment need not touch its unobserved suffix.
    pub(crate) fn new_load_run(&mut self, count: usize, deferred: bool) -> Vec<FrameHandle> {
        let bytes = count.checked_mul(PAGE).expect("load capacity");
        let allocation = if self.free_allocations.is_empty() {
            self.fresh_allocation(bytes, deferred)
        } else {
            debug_assert!(!deferred);
            self.allocation(bytes)
        };
        self.frames.reserve(count.saturating_sub(self.free.len()));
        (0..count).map(|page| self.frame(allocation, page * PAGE)).collect()
    }
    pub(super) fn frame(&mut self, allocation: usize, offset: usize) -> FrameHandle {
        let slot = if let Some(slot) = self.free.pop() {
            let old = &self.frames[slot as usize];
            debug_assert!(!old.live && old.aliases == 0 && old.generation < u32::MAX);
            let generation = old.generation + 1;
            self.frames[slot as usize] = Frame {
                allocation,
                offset,
                generation,
                aliases: 0,
                live: true,
            };
            slot
        } else {
            let slot = u32::try_from(self.frames.len()).expect("frame capacity");
            self.frames.push(Frame {
                allocation,
                offset,
                generation: 1,
                aliases: 0,
                live: true,
            });
            slot
        };
        self.allocations[allocation].live_frames += 1;
        FrameHandle {
            slot,
            generation: self.frames[slot as usize].generation,
        }
    }
    /// Consecutive mapped pages have genuinely contiguous ownership. Individual
    /// frame identities remain separate for aliases, leases and invalidation.
    pub(crate) fn new_frame_run(&mut self, pages: &[&[u8]]) -> Vec<FrameHandle> {
        assert!(pages.iter().all(|p| p.len() <= PAGE));
        if pages.is_empty() {
            return Vec::new();
        }
        let count = u32::try_from(pages.len()).expect("frame capacity");
        u32::try_from(self.frames.len())
            .ok()
            .and_then(|first| first.checked_add(count.saturating_sub(self.free.len() as u32)))
            .expect("frame capacity");
        let bytes = pages.len().checked_mul(PAGE).expect("frame capacity");
        let allocation = self.allocation(bytes);
        let mut result = Vec::with_capacity(pages.len());
        for (i, data) in pages.iter().enumerate() {
            let frame = self.frame(allocation, i * PAGE);
            self.frame_bytes_mut(frame.slot)[..data.len()].copy_from_slice(data);
            self.frame_work.copied += data.len() as u64;
            result.push(frame);
        }
        result
    }
    #[inline(never)]
    pub(crate) fn install_stack(
        &mut self,
        base: u64,
        pages: u32,
        index: &mut SpanIndex,
        initialize: Option<&dyn Fn(&mut [u8])>,
    ) -> Result<(), &'static str> {
        let pages = pages as usize;
        if pages == 0 {
            return Ok(());
        }
        let length = pages.checked_mul(PAGE).ok_or("frame capacity")?;
        u32::try_from(self.frames.len()).ok()
            .and_then(|n| n.checked_add((pages as u32).saturating_sub(self.free.len() as u32)))
            .ok_or("frame capacity")?;
        // Reserve and initialize the final backing before minting a frame.
        // Mint all the new frames before any old mapping can be replaced.
        let end = base.checked_add(length as u64).ok_or("invalid mapping")?;
        if base & (PAGE as u64 - 1) != 0 {
            return Err("invalid mapping");
        }
        let pristine = self.free.is_empty()
            && self.free_allocations.is_empty()
            && self.maps.borrow().can_install(base >> 12, end >> 12);
        let allocation = if pristine {
            self.fresh_allocation(length, false)
        } else {
            self.allocation(length)
        };
        if let Some(initialize) = initialize {
            initialize(self.allocations[allocation].write(length));
        }
        let frames: Vec<_> = (0..pages).map(|i| self.frame(allocation, i * PAGE)).collect();
        let range = self.logical_range(base, end);
        self.install_load_extent(base >> 12, &frames, READ | WRITE, &[range], index, pristine)
    }
    pub(crate) fn logical_range(&mut self, base: u64, end: u64) -> Rc<LogicalRange> {
        let id = self.next_range;
        self.next_range = self
            .next_range
            .checked_add(1)
            .expect("logical mapping capacity");
        Rc::new(LogicalRange {
            id,
            start: base,
            end: Cell::new(end),
        })
    }
    #[cfg(test)]
    pub(crate) fn address_range(&mut self, base: u64, length: u64) {
        if let Some(end) = base.checked_add(length) {
            if length == 0 {
                return;
            }
            let range = self.logical_range(base, end);
            self.maps.borrow_mut().register_range(base, end, range);
            self.lookups.set(None);
        }
    }
    pub fn new_frame(&mut self, data: &[u8]) -> FrameHandle {
        self.new_frame_run(&[data])[0]
    }
    pub(super) fn mapping_capacity(&self, base: u64, length: u64) -> bool {
        if base & 4095 != 0
            || length == 0
            || length & 4095 != 0
            || base.checked_add(length).is_none()
        {
            return false;
        }
        let pages = length / PAGE as u64;
        let extra_frames = pages.saturating_sub(self.free.len() as u64);
        pages <= u32::MAX as u64
            && (self.frames.len() as u64)
                .checked_add(extra_frames)
                .is_some_and(|n| n <= u32::MAX as u64)
            && (self.next_mapping as u64)
                .checked_add(pages)
                .is_some_and(|n| n <= u32::MAX as u64)
            && self.next_range != u64::MAX
            && usize::try_from(length).is_ok()
    }
    /// Install one new anonymous reservation. Replacing an old page removes its
    /// old logical membership as well as its execute subscriptions.
    pub(crate) fn anonymous(
        &mut self,
        base: u64,
        length: u64,
        permissions: u8,
        growable: bool,
        index: &mut SpanIndex,
    ) -> Result<AnonymousRegion, ()> {
        if permissions & !7 != 0 || !self.mapping_capacity(base, length) {
            return Err(());
        }
        let range = self.logical_range(base, base + length);
        let pages = (length / PAGE as u64) as usize;
        let lo = base >> 12;
        let affine = pages > 1 && self.free.is_empty()
            && self.maps.borrow().can_install(lo, lo + pages as u64);
        let single;
        let many;
        let frames: &[FrameHandle] = if pages == 1 {
            let allocation = self.allocation(PAGE);
            single = [self.frame(allocation, 0)];
            &single
        } else {
            many = self.new_load_run(pages, false);
            &many
        };
        let allocation = self.frames[frames[0].slot as usize].allocation;
        self.allocations[allocation].reserved = growable;
        self.install_load_extent(lo, frames, permissions, std::slice::from_ref(&range), index, affine)
            .map_err(|_| ())?;
        Ok(AnonymousRegion {
            range,
            allocation,
            length,
        })
    }
    /// Change only the heap's admitted end. Vec growth is amortized; relocating
    /// backing updates one shared base cell, not every page or compiled region.
    /// No raw backing address is retained by generated code: its memory imports
    /// resolve each operand through this same map. Outstanding lookup receipts
    /// are revoked before any storage change.
    pub(crate) fn resize_anonymous(
        &mut self,
        region: &mut AnonymousRegion,
        length: u64,
        index: &mut SpanIndex,
    ) -> Result<(), ()> {
        let base = region.range.start;
        if length & 4095 != 0 || base.checked_add(length).is_none() {
            return Err(());
        }
        if length > region.length {
            let growth = length - region.length;
            let start = base + region.length;
            if !self.mapping_capacity(start, growth)
                || self
                    .maps
                    .borrow()
                    .overlaps(start >> 12,(base + length) >> 12)
            {
                return Err(());
            }
            let new_length = usize::try_from(length).map_err(|_| ())?;
            self.lookups.set(None);
            let allocation = &mut self.allocations[region.allocation];
            debug_assert!(allocation.reserved);
            let old_storage = allocation.len();
            if new_length > old_storage {
                // Invalidate the published base before reallocating, then
                // publish its successor only after new bytes are initialized.
                allocation.grow(new_length);
                self.frame_work.allocated_zeroed += (new_length - old_storage) as u64;
            }
            let cleared_end = new_length.min(old_storage);
            allocation.write(cleared_end)[region.length as usize..].fill(0);
            self.frame_work.cleared += (cleared_end - region.length as usize) as u64;
            for offset in (region.length..length).step_by(PAGE) {
                let frame = self.frame(region.allocation, offset as usize);
                let address = base + offset;
                self.map_ranges(address, frame, READ | WRITE, std::slice::from_ref(&region.range), index)
                    .map_err(|_| ())?;
            }
        } else {
            self.unmap_range(base + length, base + region.length, index);
        }
        region.length = length;
        region.range.end.set(base + length);
        self.lookups.set(None);
        Ok(())
    }
    /// Loader-only initialization of newly installed frames. No execute
    /// placement exists yet; readonly ELF pages do not require guest W access.
    /// Initialize one admitted file payload in its still-owned contiguous run.
    /// The image loader creates and maps the whole run before publishing it;
    /// there are no executable subscriptions or outstanding address receipts yet.
    /// The original frame lease identifies its allocation, never a host pointer.
    #[inline(never)]
    pub(crate) fn initialize_payload(
        &mut self,
        first: FrameHandle,
        offset: usize,
        bytes: &[u8],
    ) -> Result<(), ()> {
        let frame = self.frames.get(first.slot as usize).ok_or(())?;
        if !frame.live || frame.generation != first.generation {
            return Err(());
        }
        let begin = frame.offset.checked_add(offset).ok_or(())?;
        let end = begin.checked_add(bytes.len()).ok_or(())?;
        let allocation = &mut self.allocations[frame.allocation];
        if end > allocation.len() {
            return Err(());
        }
        let target = &mut allocation.write(end)[begin..];
        target.copy_from_slice(bytes);
        self.frame_work.copied += bytes.len() as u64;
        Ok(())
    }

    pub(super) fn release(&mut self, handle: FrameHandle) {
        let f = &mut self.frames[handle.slot as usize];
        f.aliases -= 1;
        if f.aliases == 0 {
            f.live = false;
            if f.generation < u32::MAX {
                self.free.push(handle.slot);
            }
            let allocation = &mut self.allocations[f.allocation];
            allocation.live_frames -= 1;
            if allocation.live_frames == 0 && !allocation.reserved {
                self.free_allocations
                    .entry(allocation.len())
                    .or_default()
                    .push(f.allocation);
            }
        }
    }
    pub(crate) fn pristine_elf(&self) -> bool {
        self.frames.is_empty()
            && self.next_mapping == 0
            && self.next_range == 0
            && self.external.is_none()
            && self.lookup_slot.is_none()
            && self.lookups.get().is_none()
    }

    /// Initial, disjoint mappings are affine runs in the ordinary page table.
    /// Each page keeps its real frame generation and mapping identity. Only a
    /// later mutation of an existing mapping takes an explicit replacement.
    pub(crate) fn install_load_extent(
        &mut self,
        lo: u64,
        frames: &[FrameHandle],
        permissions: u8,
        ranges: &[Rc<LogicalRange>],
        index: &mut SpanIndex,
        initial: bool,
    ) -> Result<(), &'static str> {
        if !initial {
            return self.replace_load_extent(lo, frames, permissions, ranges, index);
        }
        let first = frames[0];
        let hi = lo + frames.len() as u64;
        self.note_rights(lo, hi, permissions);
        let backing = &mut self.frames[first.slot as usize..first.slot as usize + frames.len()];
        let allocation = backing[0].allocation;
        let offset = backing[0].offset;
        let mapping = self.next_mapping;
        self.next_mapping = mapping.checked_add(frames.len() as u32).ok_or("mapping capacity")?;
        for (i, frame) in backing.iter_mut().enumerate() {
            debug_assert!(frame.live && frame.generation == first.generation && frame.aliases == 0
                && frames[i].slot == first.slot + i as u32 && frame.allocation == allocation
                && frame.offset == offset + i * PAGE);
            frame.aliases = 1;
        }
        self.translations = Default::default();
        self.grants.get_mut().revoke();
        self.lookups.set(None);
        self.maps.borrow_mut().install_initial_extent(InitialExtent {
            lo, hi, first, mapping, offset, allocation,
            base: self.allocations[allocation].base.clone(),
            ranges: ranges.to_vec(), retired: RetiredPages::new(lo, frames.len()),
        }, permissions);
        Ok(())
    }

    #[cold]
    #[inline(never)]
    pub(super) fn replace_load_extent(
        &mut self,
        lo: u64,
        frames: &[FrameHandle],
        permissions: u8,
        ranges: &[Rc<LogicalRange>],
        index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        for (delta, &frame) in frames.iter().enumerate() {
            let page = lo + delta as u64;
            self.map_ranges(page << 12, frame, permissions, ranges, index)?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn register_load_tail(
        &mut self,
        lo: u64,
        frames: &[FrameHandle],
        permissions: u8,
        _source_lo: u64,
        _source_hi: u64,
    ) {
        self.install_load_extent(lo, frames, permissions, &[], &mut SpanIndex::new(crate::exec::Engine::SPAN_CAPACITY), true)
            .expect("test layout");
    }

    pub fn map(
        &mut self,
        address: u64,
        frame: FrameHandle,
        permissions: u8,
        index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        self.map_ranges(address, frame, permissions, &[], index)
    }

    pub(super) fn map_ranges(
        &mut self, address: u64, frame: FrameHandle, permissions: u8,
        ranges: &[Rc<LogicalRange>], index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        if address & 4095 != 0 || permissions & !7 != 0 {
            return Err("invalid mapping");
        }
        let f = self
            .frames
            .get(frame.slot as usize)
            .ok_or("unknown frame")?;
        if !f.live || f.generation != frame.generation {
            return Err("obsolete frame");
        }
        let page = address >> 12;
        self.note_rights(page, page + 1, permissions);
        self.translations = Default::default();
        self.grants.get_mut().revoke();
        let old = self.maps.borrow().view(page).map(|m| (m.id, m.frame));
        self.lookups.set(None);
        let id = if let Some(ref old) = old {
            index.remap(old.0);
            old.0
        } else {
            let id = self.next_mapping;
            self.next_mapping = self.next_mapping.checked_add(1).ok_or("mapping capacity")?;
            id
        };
        if old.as_ref().is_none_or(|m| m.1 != frame) {
            self.frames[frame.slot as usize].aliases = self.frames[frame.slot as usize]
                .aliases
                .checked_add(1)
                .ok_or("alias capacity")?;
            if let Some(old) = old {
                self.release(old.1);
            }
        }
        self.maps.borrow_mut().insert(
            page,
            Mapping {
                frame,
                id,
                base: self.allocations[self.frames[frame.slot as usize].allocation]
                    .base
                    .clone(),
                offset: self.frames[frame.slot as usize].offset,
                allocation: self.frames[frame.slot as usize].allocation,
                ranges: ranges.to_vec(),
            },
            permissions,
        );
        Ok(())
    }
    pub fn unmap(&mut self, address: u64, index: &mut SpanIndex) {
        self.note_rights(address >> 12, (address >> 12) + 1, 0);
        self.translations = Default::default();
        self.grants.get_mut().revoke();
        self.lookups.set(None);
        let mapping = self.maps.borrow_mut().remove(&(address >> 12));
        if let Some((id, frame)) = mapping {
            index.remap(id);
            self.release(frame);
        }
    }
    pub(crate) fn overlaps(&self, start: u64, end: u64) -> bool {
        self.maps.borrow().overlaps(start >> 12, end >> 12)
    }

    #[cfg(test)]
    pub(crate) fn covers(&self, start: u64, end: u64) -> bool {
        self.maps.borrow().covers(start >> 12, end >> 12)
    }

    pub(crate) fn vacant(&self, start: u64, length: u64, limit: u64) -> Option<u64> {
        self.maps.borrow().vacant(start >> 12, length >> 12, limit >> 12).map(|p| p << 12)
    }

    pub(crate) fn unmap_range(&mut self, start: u64, end: u64, index: &mut SpanIndex) {
        let mut page = start >> 12;
        while page < end >> 12 {
            let Some((lo, hi)) = self.maps.borrow().next_mapped(page) else { break };
            if lo >= end >> 12 { break; }
            for p in lo..hi.min(end >> 12) { self.unmap(p << 12, index); }
            page = hi;
        }
    }

    /// The rights of a covered interval, if all its pages have the same.
    pub(crate) fn uniform_rights(&self, start: u64, end: u64) -> Option<u8> {
        let (lo, hi) = (start >> 12, end >> 12);
        let maps = self.maps.borrow();
        if !maps.covers(lo, hi) { return None; }
        let mut rights = 0;
        for bit in [READ, WRITE, EXECUTE] {
            if maps.permitted_end(lo, bit) >= hi { rights |= bit; }
            else if maps.grants(lo, hi, bit, 0) { return None; }
        }
        Some(rights)
    }

    /// Copy covered pages to pages the program can write, whatever rights
    /// it has on the source. The two do not overlap.
    pub(crate) fn copy_pages(&mut self, from: u64, to: u64, length: u64, index: &mut SpanIndex) {
        let mut runs = Vec::new();
        self.visit_runs(from, length as usize, 0, |source, done, n| runs.push((source, done, n)))
            .expect("covered pages");
        for (source, done, n) in runs {
            let bytes = self.run_slice(source, n).to_vec();
            let written = self.write_file_prefix(to + done as u64, &bytes, index);
            debug_assert_eq!(written, n);
        }
    }

    pub fn mapped(&self, address: u64) -> bool {
        self.maps.borrow().contains_key(&(address >> 12))
    }
    pub fn protect(
        &mut self,
        address: u64,
        permissions: u8,
        index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        if address & 4095 != 0 || permissions & !7 != 0 {
            return Err("invalid mapping");
        }
        self.protect_pages(address >> 12, (address >> 12) + 1, permissions, index)
    }

    /// Change the rights of an entire covered interval atomically. A
    /// successful call revokes leases even when the mask is unchanged.
    pub(crate) fn protect_pages(
        &mut self, lo: u64, hi: u64, permissions: u8, index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        if lo >= hi || permissions & !7 != 0 { return Err("invalid mapping"); }
        self.note_rights(lo, hi, permissions);
        if permissions & WRITE != 0 { self.own_pages(lo, hi); }
        let mut maps = self.maps.borrow_mut();
        if !maps.covers(lo, hi) { return Err("unmapped page"); }
        self.lookups.set(None);
        self.translations = Default::default();
        self.grants.get_mut().revoke();
        let mut page = lo;
        while page < hi && index.has_mapping_watches() {
            let (id, end) = maps.mapping_run(page);
            let next = end.min(hi);
            index.remap_run(id, (next - page) as u32);
            page = next;
        }
        index.advance_unobserved_writes(hi - page);
        maps.set_rights(lo, hi, permissions);
        Ok(())
    }

    pub(crate) fn frame_work(&self) -> FrameWork {
        self.frame_work
    }
    pub fn resident_frames(&self) -> usize {
        self.frames.len()
    }
}
