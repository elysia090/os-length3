//! Guest accesses: translation, fetches, reads and writes, and the spans
//! that compiled code and system calls borrow.
use super::*;

impl Memory {
    #[inline]
    pub(super) fn source(&self, address: u64, access: u8) -> Result<ByteSource, Fault> {
        let page = address >> 12;
        let slot = &self.translations[page as usize % TRANSLATIONS];
        let t = match slot.get() {
            Some(t) if t.page == page => t,
            _ => self.translate(address, access, slot)?,
        };
        if t.permissions & access != access {
            return Err(Fault { address, access, present: true });
        }
        Ok(ByteSource { frame: t.frame, mapping: t.mapping, offset: (address & 4095) as u16 })
    }

    #[inline(never)]
    pub(super) fn translate(
        &self, address: u64, access: u8, slot: &Cell<Option<Translation>>,
    ) -> Result<Translation, Fault> {
        let page = address >> 12;
        let maps = self.maps.borrow();
        let m = maps.view(page).ok_or(Fault { address, access, present: false })?;
        let t = Translation { page, frame: m.frame.slot, mapping: m.id, permissions: m.permissions };
        slot.set(Some(t));
        self.grant(t, READ, 0);
        Ok(t)
    }

    /// Lend generated code the whole page of a completed access. Both this
    /// cache and the grants end with any change of a mapping, so a grant
    /// never outlives its translation. A write grant also needs a frame
    /// that no placement watches. Storage of a load extent that is still
    /// implicit is written only up to `fresh` bytes ahead for a grant.
    fn grant(&self, t: Translation, access: u8, fresh: usize) {
        if t.permissions & (READ | access) != READ | access || !self.local_read_scope() { return; }
        let frame = &self.frames[t.frame as usize];
        let backing = &self.allocations[frame.allocation].base;
        let end = frame.offset + PAGE;
        if end > backing.initialized().saturating_add(fresh) { return; }
        if backing.initialized() != usize::MAX { backing.materialize(end); }
        self.grants.borrow_mut().fill(t.page, backing.address() + frame.offset, access);
    }

    /// After a store through the owner: the next one may need no owner.
    #[inline]
    fn grant_store(&self, address: u64, source: ByteSource, index: &SpanIndex) {
        if self.grants.borrow().stores(address >> 12) || index.watches_frame(source.frame) { return; }
        if let Some(t) = self.translations[(address >> 12) as usize % TRANSLATIONS].get()
            && t.page == address >> 12 {
            // An earlier view may still hold grants from before a new watch.
            self.grants.borrow_mut().view(index.watch_epoch());
            // The store materialized this page.
            self.grant(t, READ, 0);
            self.grant(t, WRITE, 0);
        }
    }

    /// Generated code asked for a word it holds no grant for.
    pub(crate) fn grant_load(&self, address: u64) {
        if self.grants.borrow().loads(address >> 12) { return; }
        if let Some(t) = self.translations[(address >> 12) as usize % TRANSLATIONS].get()
            && t.page == address >> 12 { self.grant(t, READ, 16 * PAGE); }
    }

    /// The direct view shares the authoritative page map, not CPU state. It is
    /// weak: dropping the owner also revokes every previously exported view.
    pub(crate) fn address_view(&self) -> AddressView {
        AddressView {
            maps: Rc::downgrade(&self.maps),
            lookups: self.lookups.clone(),
        }
    }
    pub(crate) fn address_hook(&mut self, slot: Option<u32>) {
        self.lookup_slot = slot;
        self.lookups.set(None);
    }
    pub(super) fn host_span(
        &self,
        address: u64,
        length: usize,
        access: u8,
    ) -> Result<Option<ResolvedSpan>, Fault> {
        let Some(slot) = self.lookup_slot else {
            return Ok(None);
        };
        let request = LookupRequest {
            address,
            length,
            access,
            resolved: None,
        };
        self.lookups.set(Some(request));
        let permission = ((access & READ) << 2) | (access & WRITE) | ((access & EXECUTE) >> 2);
        // The host bridge has this exact type. It may resolve this one requested
        // operand through the owner's public address function, not execute it.
        let lookup: extern "C" fn(u64, u64, u32) -> i32 =
            unsafe { std::mem::transmute(slot as usize) };
        let pointer = lookup(address, length as u64, permission as u32);
        let resolved = self.lookups.take().and_then(|r| r.resolved);
        match resolved {
            Some(span) if span.pointer as u32 == pointer as u32 && pointer != -1 => Ok(Some(span)),
            _ => Err(Fault {
                address,
                access,
                present: false,
            }),
        }
    }
    pub(super) fn read_span(&self, source: ByteSource, length: usize) -> u64 {
        let frame = &self.frames[source.frame as usize];
        let first = frame.offset + source.offset as usize;
        let allocation = &self.allocations[frame.allocation];
        // A scalar read of a deferred zero suffix needs no materialization.
        if first >= allocation.base.initialized() {
            return 0;
        }
        load_word(&allocation.read(first + length)[first..])
    }
    pub(super) fn write_span(&mut self, span: ResolvedSpan, length: usize, value: u64, index: &mut SpanIndex) {
        let first_length = length.min(PAGE - span.source.offset as usize);
        index.write(span.source.frame, span.source.offset, first_length);
        if let Some(last) = span.last {
            index.write(last.frame, 0, length - first_length);
        }
        let frame = &self.frames[span.source.frame as usize];
        let first = frame.offset + span.source.offset as usize;
        store_word(&mut self.allocations[frame.allocation].write(first + length)[first..], value);
    }
    pub(super) fn word_span(&self, address: u64, access: u8) -> Result<ResolvedSpan, Fault> {
        if let Some(span) = self.host_span(address, 8, access)? {
            return Ok(span);
        }
        self.address_view().span(address, 8, access).ok_or(Fault {
            address,
            access,
            present: self.mapped(address),
        })
    }
    /// One source snapshot, then one full destination check and write. The
    /// static process profile keeps each word inside a single logical mapping;
    /// the core and externally owned OS retain their broader page contracts.
    pub(crate) fn stack_word(
        &mut self,
        source: u64,
        destination: u64,
        single_mapping: bool,
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if single_mapping && self.external.is_none() {
            let span = self.word_span(source, READ)?;
            let value = self.read_span(span.source, 8);
            let destination = self.word_span(destination, WRITE)?;
            self.write_span(destination, 8, value, index);
            Ok(())
        } else {
            let value = self.read(source, 8)?;
            self.write(destination, 8, value, index)
        }
    }
    /// Resolve the complete small operand before its first effect. Kept as a
    /// cold syscall boundary; ordinary CPU loads and stores do not call it.
    #[inline(never)]
    pub(super) fn syscall_span(&self, address: u64, length: usize, access: u8) -> Result<SyscallSpan, Fault> {
        assert!((1..=9).contains(&length));
        address.checked_add(length as u64 - 1).ok_or(Fault {
            address,
            access,
            present: false,
        })?;
        let first = self.source(address, access)?;
        let first_length = length.min(PAGE - first.offset as usize);
        let last = if first_length < length {
            self.source(address + first_length as u64, access)?
        } else {
            first
        };
        Ok(SyscallSpan {
            sources: [first, last],
            first_length,
            length,
        })
    }
    /// Resolve the allowed prefix of one small syscall output. Unlike a CPU
    /// operand, completed bytes remain visible if a later page is denied.
    /// The returned receipt is consumed under this same exclusive Memory borrow.
    #[inline(never)]
    pub(super) fn timespec_span(&self, address: u64) -> Result<(SyscallSpan, Option<Fault>), Fault> {
        let length = 16;
        let first = self.source(address, WRITE)?;
        let first_length = length.min(PAGE - first.offset as usize);
        let mut span = SyscallSpan {
            sources: [first, first],
            first_length,
            length: first_length,
        };
        if first_length == length {
            return Ok((span, None));
        }
        let next = address.checked_add(first_length as u64).ok_or(Fault {
            address,
            access: WRITE,
            present: false,
        });
        match next.and_then(|at| self.source(at, WRITE)) {
            Ok(last) => {
                span.sources[1] = last;
                span.length = length;
                Ok((span, None))
            }
            Err(fault) => Ok((span, Some(fault))),
        }
    }
    pub(super) fn commit_syscall_span(&mut self, span: SyscallSpan, bytes: &[u8], index: &mut SpanIndex) {
        debug_assert_eq!(span.length, bytes.len());
        let mut done = 0;
        for (source, length) in [
            (span.sources[0], span.first_length),
            (span.sources[1], span.length - span.first_length),
        ] {
            if length == 0 {
                continue;
            }
            index.write(source.frame, source.offset, length);
            let start = source.offset as usize;
            self.frame_bytes_mut(source.frame)[start..start + length]
                .copy_from_slice(&bytes[done..done + length]);
            done += length;
        }
    }
    /// The declared Linux realtime copy-out commits the writable byte prefix,
    /// not two atomic words. A normal in-page timespec has one permission lookup
    /// and one slice copy. Cross-page receipts retain each page's own authority.
    pub(crate) fn write_time(
        &mut self,
        address: u64,
        bytes: &[u8; 16],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(memory) = &self.external {
            // External OS instances normally handle syscalls themselves. If
            // used directly, their own per-operation authority remains final.
            for (i, byte) in bytes.iter().enumerate() {
                let at = address.checked_add(i as u64).ok_or(Fault {
                    address,
                    access: WRITE,
                    present: false,
                })?;
                memory.write(at, std::slice::from_ref(byte))?;
            }
            return Ok(());
        }
        let (span, fault) = self.timespec_span(address)?;
        let length = span.length;
        self.commit_syscall_span(span, &bytes[..length], index);
        fault.map_or(Ok(()), Err)
    }
    /// Linux saved IDs commit each full word in argument order. Distinct words
    /// may alias; a later denied word leaves earlier completed words visible.
    pub(crate) fn write_id(
        &mut self,
        address: u64,
        id: u32,
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(m) = &self.external {
            return m.write(address, &id.to_le_bytes());
        }
        let span = self.syscall_span(address, 4, WRITE)?;
        self.commit_syscall_span(span, &id.to_le_bytes(), index);
        Ok(())
    }
    /// The fixed controlling-terminal name including its terminator is nine
    /// bytes. Resolve that ordinary case once. At a page seam, consume only the
    /// authorized prefix and ask for the next page only if no NUL was found.
    /// Longer declared VFS paths use the same scanner without a second read.
    pub(crate) fn pathname(&self, address: u64) -> Result<Vec<u8>, i64> {
        let mut bytes = Vec::new();
        while bytes.len() < PAGE {
            let at = address.checked_add(bytes.len() as u64).ok_or(-14)?;
            if let Some(m) = &self.external {
                let mut byte = [0];
                m.read(at, &mut byte).map_err(|_| -14)?;
                if byte[0] == 0 {
                    return Ok(bytes);
                }
                bytes.push(byte[0]);
                continue;
            }
            let length = 9.min(PAGE - bytes.len()).min(PAGE - (at & 4095) as usize);
            let span = self.syscall_span(at, length, READ).map_err(|_| -14)?;
            let source = span.sources[0];
            let start = source.offset as usize;
            // Never fetch a byte after the terminating NUL, including when
            // that terminator is the last readable byte of a page.
            for offset in start..start + length {
                let byte = self.frame_bytes(source.frame)[offset];
                if byte == 0 {
                    return Ok(bytes);
                }
                bytes.push(byte);
            }
        }
        Err(-36)
    }
    #[inline(never)]
    pub fn fetch(&self,address:u64)->Result<(u8,ByteSource),Fault> {
        if let Some(ext)=&self.external {return Self::fetch_external(ext.as_ref(),address);}
        let s=self.source(address,EXECUTE)?;
        Ok((self.frame_bytes(s.frame)[usize::from(s.offset)],s))
    }
    #[cold] #[inline(never)]
    pub(super) fn fetch_external(x:&dyn ExternalMemory,address:u64)->Result<(u8,ByteSource),Fault>{x.fetch(address)}
    pub(crate) fn fetch_prefix(&self, address: u64, dst: &mut [u8]) -> Result<(ByteSource, usize), Fault> {
        if let Some(owner) = &self.external {
            return owner.fetch_prefix(address, dst);
        }
        let src = self.source(address, EXECUTE)?;
        let data = &self.frame_bytes(src.frame)[usize::from(src.offset)..];
        let n = dst.len().min(data.len());
        dst[..n].copy_from_slice(&data[..n]);
        Ok((src, n))
    }

    // Borrowed page data cannot outlive an external owner's callback.
    #[inline]
    pub(crate) fn fetch_slice(&self,address:u64)->Result<Option<(&[u8],ByteSource)>,Fault>{
        if self.external.is_some(){return Ok(None);}
        let s=self.source(address,EXECUTE)?;
        Ok(Some((&self.frame_bytes(s.frame)[usize::from(s.offset)..],s)))
    }
    pub(crate) fn fold_readable_words(&self, address: u64, limit: u32) -> Result<Option<(u64, u64, u32)>, Fault> {
        let offset = address as usize & (PAGE - 1);
        let maximum = (limit as usize).saturating_mul(8);
        let extent = self.maps.borrow().original_read_extent(address, maximum);
        let (bytes, words) = if let Some((allocation, start, length)) = extent {
            let allocation = &self.allocations[allocation];
            let words = length / 8;
            // Keep a full final word even when only its leading bytes were
            // exposed. The suffix contributes zero to the modular sum.
            let known = allocation.base.initialized().saturating_sub(start).div_ceil(8);
            let used = known.min(words);
            if used == 0 {
                return Ok((words != 0).then_some((0, 0, words as u32)));
            }
            (&allocation.read(start + used * 8)[start..], words)
        } else {
            let words = maximum.min(PAGE - offset) / 8;
            if words == 0 {
                return Ok(None);
            }
            let source = self.source(address, READ)?;
            (&self.frame_bytes(source.frame)[offset..offset + words * 8], words)
        };
        let Some((rest, last)) = bytes.split_last_chunk::<8>() else { return Ok(None) };
        let last = u64::from_le_bytes(*last);
        let total = last.wrapping_add(unsafe { sum_wasm_words(rest) });
        let loaded = if bytes.len() / 8 == words { last } else { 0 };
        Ok(Some((total, loaded, words as u32)))
    }

    /// Validate both permissions before an observable external read.
    pub(crate) fn read_for_update(&self, address: u64, length: usize) -> Result<u64, Fault> {
        if self.is_external() {
            self.check(address, length, READ)?;
            self.check(address, length, WRITE)?;
        }
        self.read(address, length)
    }

    #[inline]
    pub fn read(&self, address: u64, length: usize) -> Result<u64, Fault> {
        assert!(length <= 8);
        let Some(owner) = &self.external else {
            return self.read_local(address, length);
        };
        match &self.word_pages {
            Some(pages) => pages.0.borrow_mut().read_word(address, length),
            None => owner.read_word(address, length),
        }
    }

    pub(super) fn read_local(&self, address: u64, length: usize) -> Result<u64, Fault> {
        if let Some(span) = self.host_span(address, length, READ)? {
            return Ok(self.read_span(span.source, length));
        }
        // Each resident page has a single permission and frame. A hook or
        // external provider may grant less and must resolve the operand first.
        if length != 0 && length <= PAGE - (address as usize & (PAGE - 1)) {
            return Ok(self.read_span(self.source(address, READ)?, length));
        }
        let mut bytes = [0; 8];
        self.read_into(address, &mut bytes[..length])?;
        Ok(u64::from_le_bytes(bytes))
    }
    #[inline]
    pub fn write(
        &mut self, address: u64, length: usize, value: u64, index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        assert!(length <= 8);
        let Some(owner) = &self.external else {
            return self.write_local(address, length, value, index);
        };
        match &self.word_pages {
            Some(pages) => pages.0.borrow_mut().write_word(address, length, value),
            None => owner.write_word(address, length, value),
        }
    }

    pub(super) fn write_local(
        &mut self, address: u64, length: usize, value: u64, index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(span) = self.host_span(address, length, WRITE)? {
            self.write_span(span, length, value, index);
            return Ok(());
        }
        if length != 0 && length <= PAGE - (address as usize & (PAGE - 1)) {
            let source = self.source(address, WRITE)?;
            store_word(self.run_destination(source, length, index), value);
            self.grant_store(address, source, index);
            return Ok(());
        }
        self.write_bytes(address, &value.to_le_bytes()[..length], index)
    }
    /// Record what this synchronous write revoked in the current index.
    /// A successful receipt does not authorize the next operation.
    #[inline]
    pub(crate) fn write_with_disposition(
        &mut self,
        address: u64,
        length: usize,
        value: u64,
        index: &mut SpanIndex,
    ) -> Result<CommittedWrite, Fault> {
        let before = index.work().invalidated;
        self.write(address, length, value, index)?;
        Ok(if before == index.work().invalidated {
            CommittedWrite::UnchangedDependencies
        } else {
            CommittedWrite::RevokedDependencies
        })
    }

    pub(crate) fn read_vector(&self, address: u64) -> Result<[u8; 16], Fault> {
        let bytes = self.block(address)?;
        if !self.is_external() { self.grant_load(address); }
        Ok(bytes)
    }

    pub(crate) fn write_vector(
        &mut self, address: u64, bytes: &[u8; 16], index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        self.write_block(address, bytes, index)?;
        if !self.is_external() && let Ok(source) = self.source(address, WRITE) {
            self.grant_store(address, source, index);
        }
        Ok(())
    }

    pub(super) fn read_into(&self, address: u64, out: &mut [u8]) -> Result<(), Fault> {
        if let Some(m) = &self.external {
            return m.read(address, out);
        }
        self.visit_runs(address, out.len(), READ, |source, done, n| {
            out[done..done + n].copy_from_slice(self.run_slice(source, n));
        }).map_err(|(_, fault)| fault)
    }

    pub fn block<const N: usize>(&self, address: u64) -> Result<[u8; N], Fault> {
        let mut result = [0; N];
        self.read_into(address, &mut result)?;
        Ok(result)
    }
    pub fn write_block<const N: usize>(
        &mut self, address: u64, bytes: &[u8; N], index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        self.write_bytes(address, bytes, index)
    }

    // A single interval walk visits classes in first-overlap order.
    // No callback can observe an intermediate byte of this resident store.
    #[inline]
    pub(super) fn run_destination(&mut self, source: ByteSource, length: usize, index: &mut SpanIndex) -> &mut [u8] {
        index.write_run(source, length);
        let frame = &self.frames[source.frame as usize];
        let start = frame.offset + usize::from(source.offset);
        // A write through an alias still materializes its complete final page.
        let end = start + length;
        &mut self.allocations[frame.allocation].write(end.next_multiple_of(PAGE))[start..end]
    }

    pub(super) fn write_run_bytes(&mut self, source: ByteSource, bytes: &[u8], index: &mut SpanIndex) {
        self.run_destination(source, bytes.len(), index).copy_from_slice(bytes);
    }

    /// uname is a Linux copy-out, not an atomic CPU store. A later fault
    /// leaves the authorized prefix, including writes through aliases.
    pub(crate) fn copy_to_user(
        &mut self,
        address: u64,
        record: &[u8],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(owner) = &self.external {
            return owner.write(address, record);
        }
        // As with write_block, this syscall uses the resident page map, not
        // the connected operand lookup hook. Each page has its own authority.
        let mut done = 0;
        while done < record.len() {
            let at = address.checked_add(done as u64).ok_or(Fault {
                address,
                access: WRITE,
                present: false,
            })?;
            // The last Linux user page ends at this page-aligned boundary,
            // even if an embedding has installed a mapping beyond it.
            if at >= crate::system::linux::syscalls::USER_END {
                return Err(Fault {
                    address: at,
                    access: WRITE,
                    present: false,
                });
            }
            let source = self.source(at, WRITE)?;
            let n = (PAGE - source.offset as usize).min(record.len() - done);
            self.write_run_bytes(source, &record[done..done + n], index);
            done += n;
        }
        Ok(())
    }
    /// Commit exactly the writable prefix of a file read. A resident mapping
    /// has one permission and one stable physical frame for the entire page.
    /// No authorization of a later page may prevent an earlier byte's commit.
    #[inline(never)]
    pub(crate) fn write_file_prefix(&mut self, address: u64, bytes: &[u8], index: &mut SpanIndex) -> usize {
        if self.external.is_some() || self.lookup_slot.is_some() {
            // A provider or hook can observe, deny, or remap each operation.
            // Preserve the existing one-byte calls and their fault order.
            for (i, &value) in bytes.iter().enumerate() {
                if self.write(address.wrapping_add(i as u64), 1, u64::from(value), index).is_err() {
                    return i;
                }
            }
            return bytes.len();
        }
        let mut done = 0;
        while done < bytes.len() {
            let at = address.wrapping_add(done as u64);
            let Ok(src) = self.source(at, WRITE) else { break };
            let off = usize::from(src.offset);
            let n = (PAGE - off).min(bytes.len() - done);
            self.write_run_bytes(src, &bytes[done..done + n], index);
            done += n;
        }
        done
    }
    /// A syscall copy-out checks every page before any byte is changed. The
    /// private chunk list is consumed under the same exclusive memory borrow.
    pub fn write_bytes(
        &mut self,
        address: u64,
        bytes: &[u8],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(m) = &self.external {
            return m.write(address, bytes);
        }
        // Authorize before committing any byte. Scalar and vector stores
        // need at most two runs and do not allocate a temporary vector.
        let mut chunks = crate::support::inline_storage::InlineBuf::<_, 2>::default();
        self.visit_runs(address, bytes.len(), WRITE, |source, start, n| {
            chunks.push((source, start, n));
        }).map_err(|(_, fault)| fault)?;
        for &(source, start, n) in chunks.iter() {
            self.write_run_bytes(source, &bytes[start..start + n], index);
        }
        Ok(())
    }
    /// Length of the accessible prefix, clipped at the first failed permission.
    pub fn prefix(&self, address: u64, length: usize, access: u8) -> usize {
        if let Some(m) = &self.external {
            if length == 0 {
                return 0;
            }
            let allowed =
                |n| address.checked_add(n as u64 - 1).is_some() && m.permits(address, n, access);
            if allowed(length) {
                return length;
            }
            let (mut lo, mut hi) = (0, length);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if allowed(mid) { lo = mid } else { hi = mid }
            }
            return lo;
        }
        match self.check_local(address, length, access) {
            Ok(()) => length,
            Err((done, _)) => done,
        }
    }
    /// Borrow only for an immediate, synchronous snapshot. Zero-length,
    /// external and hooked offers keep the original owned read.
    #[inline(never)]
    pub(crate) fn output_slice(&self, address: u64, length: usize) -> Result<Option<&[u8]>, Fault> {
        if self.external.is_some() || self.lookup_slot.is_some() || length == 0 {
            return Ok(None);
        }
        let offset = (address & (PAGE as u64 - 1)) as usize;
        if length > PAGE - offset {
            return Ok(self.output_run(address, length));
        }
        let source = self.source(address, READ)?;
        Ok(Some(&self.frame_bytes(source.frame)[offset..offset + length]))
    }

    /// The same range, read access on every page and consecutive bytes in
    /// one allocation are all required. Otherwise bytes() decides the first
    /// fault or gathers the original offer, including across disjoint runs.
    #[inline(never)]
    pub(super) fn output_run(&self, address: u64, length: usize) -> Option<&[u8]> {
        if self.lookups.get().is_some() {
            return None;
        }
        let span = self.address_view().span(address, length as u64, READ)?;
        let frame = &self.frames[span.source.frame as usize];
        let start = frame.offset.checked_add(span.source.offset as usize)?;
        Some(&self.allocations[frame.allocation].read(start.checked_add(length)?)[start..])
    }
    pub fn bytes(&self, address: u64, length: usize) -> Result<Vec<u8>, Fault> {
        if let Some(m) = &self.external {
            let mut bytes = vec![0; length];
            m.read(address, &mut bytes)?;
            return Ok(bytes);
        }
        let mut result = Vec::with_capacity(length);
        self.visit_runs(address, length, READ, |source, _, n| {
            result.extend_from_slice(self.run_slice(source, n));
        }).map_err(|(_, fault)| fault)?;
        Ok(result)
    }
}
