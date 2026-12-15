//! ELF64 program headers define process memory. Section tables are irrelevant.
use crate::{
    cache::SpanIndex,
    linux::USER_END,
    memory::{EXECUTE, Memory, READ, WRITE},
    source::Source,
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElfError {
    Format,
    Unsupported,
    Bounds,
    Layout,
    NoEntry,
}
/// Counts at loader operations, not elapsed time or physical memory traffic.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadWork {
    pub elf_bytes: u64,
    pub owned_elf_copied: u64,
    pub file_payload_copied: u64,
    pub declared_bss: u64,
    pub composed_page_zeroed: u64,
    pub frame_allocated_zeroed: u64,
    pub frame_cleared: u64,
    pub frame_copied: u64,
}
#[derive(Clone)]
pub struct Segment {
    pub address: u64,
    pub memory_size: u64,
    pub file_offset: u64,
    pub file_size: usize,
    pub permissions: u8,
}
pub struct Image {
    pub(crate) source: Source,
    pub entry: u64,
    pub base: u64,
    pub length: u32,
    segments: Vec<Segment>,
    pub phdr: u64,
    pub phnum: u16,
}
fn field(b: &[u8], start: usize, size: usize) -> Result<u64, ElfError> {
    let mut v = 0;
    for (i, x) in b
        .get(start..start.checked_add(size).ok_or(ElfError::Bounds)?)
        .ok_or(ElfError::Bounds)?
        .iter()
        .enumerate()
    {
        v |= (*x as u64) << (i * 8);
    }
    Ok(v)
}
/// Header validation precedes any program-header or payload request.
#[derive(Clone)]
pub(crate) struct Header {
    pub file_length: u64,
    pub ph_offset: u64,
    pub count: usize,
    entry: u64,
    bias: u64,
}
impl Header {
    pub fn parse(b: &[u8], file_length: u64, load_bias: Option<u64>) -> Result<Self, ElfError> {
        if b.len() != 64
            || b[..7] != [127, b'E', b'L', b'F', 2, 1, 1]
            || field(b, 18, 2)? != 62
            || field(b, 20, 4)? != 1
            || field(b, 52, 2)? != 64
            || field(b, 54, 2)? != 56
        {
            return Err(ElfError::Format);
        }
        let kind = field(b, 16, 2)?;
        if kind != 2 && kind != 3 {
            return Err(ElfError::Unsupported);
        }
        let bias = if kind == 3 {
            load_bias.unwrap_or(0x400000)
        } else {
            0
        };
        if bias & 4095 != 0 || kind == 2 && load_bias.is_some_and(|n| n != 0) {
            return Err(ElfError::Layout);
        }
        let entry = field(b, 24, 8)?.checked_add(bias).ok_or(ElfError::Bounds)?;
        let ph_offset = field(b, 32, 8)?;
        let count = field(b, 56, 2)? as usize;
        if count == 0
            || count > 1024
            || ph_offset
                .checked_add((count * 56) as u64)
                .is_none_or(|end| end > file_length)
        {
            return Err(ElfError::Bounds);
        }
        Ok(Self {
            file_length,
            ph_offset,
            count,
            entry,
            bias,
        })
    }
    pub fn layout(&self, table: &[u8]) -> Result<Layout, ElfError> {
        if table.len() != self.count * 56 {
            return Err(ElfError::Bounds);
        }
        let mut segments = Vec::new();
        let mut dynamic = Vec::new();
        for p in (0..table.len()).step_by(56) {
            let kind = field(table, p, 4)?;
            if kind == 3 {
                return Err(ElfError::Unsupported);
            }
            if kind == 2 {
                let off = field(table, p + 8, 8)?;
                let size = field(table, p + 32, 8)?;
                if size % 16 != 0
                    || off
                        .checked_add(size)
                        .is_none_or(|end| end > self.file_length)
                {
                    return Err(ElfError::Bounds);
                }
                dynamic.push((off, usize::try_from(size).map_err(|_| ElfError::Bounds)?));
            }
            if kind != 1 {
                continue;
            }
            let flags = field(table, p + 4, 4)?;
            let offset = field(table, p + 8, 8)?;
            let address = field(table, p + 16, 8)?
                .checked_add(self.bias)
                .ok_or(ElfError::Bounds)?;
            let fs = field(table, p + 32, 8)?;
            let ms = field(table, p + 40, 8)?;
            let align = field(table, p + 48, 8)?;
            if fs > ms
                || address
                    .checked_add(ms)
                    .is_none_or(|end| ms != 0 && end > USER_END)
                || fs > 0
                    && offset
                        .checked_add(fs)
                        .is_none_or(|end| end > self.file_length)
            {
                return Err(ElfError::Bounds);
            }
            if align > 1 && (!align.is_power_of_two() || offset % align != address % align) {
                return Err(ElfError::Layout);
            }
            if ms == 0 {
                continue;
            }
            let permissions = if flags & 4 != 0 { READ } else { 0 }
                | if flags & 2 != 0 { WRITE } else { 0 }
                | if flags & 1 != 0 { EXECUTE } else { 0 };
            // The static image profile excludes writable executable loads.
            // Later changes to mapped permissions use the regular Linux path.
            if permissions & (WRITE | EXECUTE) == (WRITE | EXECUTE) {
                return Err(ElfError::Unsupported);
            }
            segments.push(Segment {
                address,
                memory_size: ms,
                file_offset: offset,
                file_size: usize::try_from(fs).map_err(|_| ElfError::Bounds)?,
                permissions,
            });
        }
        segments.sort_by_key(|s| s.address);
        if segments
            .windows(2)
            .any(|p| p[0].address + p[0].memory_size > p[1].address)
        {
            return Err(ElfError::Layout);
        }
        if !segments.iter().any(|s| {
            s.permissions & EXECUTE != 0
                && self.entry >= s.address
                && self.entry - s.address < s.memory_size
        }) {
            return Err(ElfError::NoEntry);
        }
        let base = segments.first().unwrap().address & !4095;
        let last = segments.last().unwrap();
        let end = last
            .address
            .checked_add(last.memory_size)
            .and_then(|n| n.checked_add(4095))
            .ok_or(ElfError::Bounds)?
            & !4095;
        let length = u32::try_from(end - base).map_err(|_| ElfError::Bounds)?;
        if length > 256 * 1024 * 1024 {
            return Err(ElfError::Unsupported);
        }
        let phdr = segments
            .iter()
            .find(|s| {
                self.ph_offset >= s.file_offset
                    && self
                        .ph_offset
                        .checked_add((self.count * 56) as u64)
                        .is_some_and(|end| end <= s.file_offset + s.file_size as u64)
            })
            .map(|s| s.address + (self.ph_offset - s.file_offset))
            .unwrap_or(0);
        Ok(Layout {
            segments,
            dynamic,
            entry: self.entry,
            base,
            length,
            phdr,
            phnum: self.count as u16,
        })
    }
}
pub(crate) struct Layout {
    pub segments: Vec<Segment>,
    pub dynamic: Vec<(u64, usize)>,
    entry: u64,
    base: u64,
    length: u32,
    phdr: u64,
    phnum: u16,
}
impl Image {
    pub fn parse(bytes: Vec<u8>) -> Result<Self, ElfError> {
        Self::parse_at(bytes, None)
    }
    pub fn parse_at(bytes: Vec<u8>, bias: Option<u64>) -> Result<Self, ElfError> {
        Self::parse_source(Source::whole(bytes), bias)
    }
    pub(crate) fn parse_source(source: Source, bias: Option<u64>) -> Result<Self, ElfError> {
        let header = Header::parse(source.get(0, 64)?, source.length(), bias)?;
        let layout = header.layout(source.get(header.ph_offset, header.count * 56)?)?;
        Self::from_layout(source, layout)
    }
    pub(crate) fn from_layout(source: Source, layout: Layout) -> Result<Self, ElfError> {
        for s in &layout.segments {
            if s.file_size > 0 {
                source.get(s.file_offset, s.file_size)?;
            }
        }
        for &(offset, length) in &layout.dynamic {
            let bytes = source.get(offset, length)?;
            let mut ended = false;
            for at in (0..length).step_by(16) {
                let tag = field(bytes, at, 8)?;
                if tag == 0 {
                    ended = true;
                    break;
                }
                if tag == 1 {
                    return Err(ElfError::Unsupported);
                }
            }
            if !ended {
                return Err(ElfError::Format);
            }
        }
        Ok(Self {
            source,
            entry: layout.entry,
            base: layout.base,
            length: layout.length,
            segments: layout.segments,
            phdr: layout.phdr,
            phnum: layout.phnum,
        })
    }
    pub fn map(&self, memory: &mut Memory, index: &mut SpanIndex) -> Result<LoadWork, ElfError> {
        let before = memory.frame_work();
        let mut work = LoadWork {
            elf_bytes: self.source.length(),
            ..LoadWork::default()
        };
        // Only page permissions are staged. Each contiguous mapped run owns
        // one logically zero allocation. An initial tail can leave its unwritten
        // suffix implicit. Holes in virtual addresses allocate no bytes.
        // LOAD payload is then copied directly into these final frames.
        // The admitted, nonempty LOADs are sorted and byte-disjoint. Stage only
        // maximal page intervals of equal permissions. Check all conflicts
        // before mutating Memory, including when mapping over an existing owner.
        let mut spans: Vec<(u64, u64, u8)> = Vec::with_capacity(self.segments.len());
        for s in &self.segments {
            work.declared_bss += s.memory_size - s.file_size as u64;
            let lo = s.address >> 12;
            let hi = ((s.address + s.memory_size - 1) >> 12) + 1;
            if let Some(last) = spans.last_mut() {
                if lo < last.1 && s.permissions != last.2 {
                    return Err(ElfError::Layout);
                }
                if lo <= last.1 && s.permissions == last.2 {
                    last.1 = last.1.max(hi);
                    continue;
                }
            }
            spans.push((lo, hi, s.permissions));
        }
        // Every full page inside the final LOAD belongs only to that
        // segment. File and zero bytes share a single contiguous reservation
        // and the initial page table rows are implicit.
        let tail = self.segments.last().and_then(|segment| {
            let end = segment.address + segment.memory_size;
            let first = segment.address.div_ceil(4096);
            let stop = end >> 12;
            (stop.saturating_sub(first) >= 16 && memory.pristine_elf())
                .then_some((first, stop, segment.address, end))
        });
        let mut runs = Vec::new();
        let mut first = 0;
        while first < spans.len() {
            let mut end = first + 1;
            while end < spans.len() && spans[end - 1].1 == spans[end].0 {
                end += 1;
            }
            let base = spans[first].0;
            let limit = spans[end - 1].1;
            let deferred = tail.is_some() && end == spans.len()
                && self.segments.last().is_some_and(|s| s.memory_size > s.file_size as u64);
            let frames = memory.new_load_run((limit - base) as usize, deferred);
            runs.push((base << 12, limit << 12, frames[0]));
            for &(lo, hi, permissions) in &spans[first..end] {
                let begin = (lo - base) as usize;
                let stop = (hi - base) as usize;
                let mut remaining = begin;
                if let Some((lo_page, hi_page, source_lo, source_hi)) =
                    tail.filter(|&(a, z, _, _)| lo <= a && z <= hi)
                {
                    let run_start = (lo_page - base) as usize;
                    let run_end = (hi_page - base) as usize;
                    for (i, &frame) in frames[begin..run_start].iter().enumerate() {
                        memory.map((lo + i as u64) << 12, frame, permissions, index)
                            .map_err(|_| ElfError::Bounds)?;
                    }
                    memory.register_load_tail(
                        lo_page, &frames[run_start..run_end], permissions, source_lo, source_hi,
                    );
                    remaining = run_end;
                }
                for (i, &frame) in frames[remaining..stop].iter().enumerate() {
                    memory.map((base + remaining as u64 + i as u64) << 12, frame, permissions, index)
                        .map_err(|_| ElfError::Bounds)?;
                }
            }
            first = end;
        }
        let mut run = 0;
        for s in &self.segments {
            // Segments and runs are both ordered. Page registration is complete;
            // payload copying neither searches the page tree nor repeats a check
            // for each page/byte. Pure BSS performs no payload operation.
            while run + 1 < runs.len() && runs[run + 1].0 <= s.address {
                run += 1;
            }
            if s.file_size > 0 {
                let (base, end, frame) = runs[run];
                if s.address < base || s.address + s.file_size as u64 > end {
                    return Err(ElfError::Bounds);
                }
                memory
                    .initialize_payload(
                        frame,
                        (s.address - base) as usize,
                        self.source.get(s.file_offset, s.file_size)?,
                    )
                    .map_err(|_| ElfError::Bounds)?;
                work.file_payload_copied += s.file_size as u64;
            }
            memory.address_range(s.address, s.memory_size);
        }
        let after = memory.frame_work();
        work.frame_allocated_zeroed = after.allocated_zeroed - before.allocated_zeroed;
        work.frame_cleared = after.cleared - before.cleared;
        work.frame_copied = after.copied - before.copied;
        Ok(work)
    }
}
