//! ELF64 program headers define process memory. Section tables are irrelevant.
use crate::{
    mem::index::SpanIndex,
    system::linux::syscalls::USER_END,
    mem::{EXECUTE, Memory, READ, WRITE},
    system::linux::elf_source::Source,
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
    /// The program runs at any address.
    pub(crate) moves: bool,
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
    moves: bool,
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
            moves: kind == 3,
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
            let permissions = crate::mem::page_rights(
                if flags & 4 != 0 { READ } else { 0 }
                    | if flags & 2 != 0 { WRITE } else { 0 }
                    | if flags & 1 != 0 { EXECUTE } else { 0 },
            );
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
            moves: self.moves,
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
    moves: bool,
    phdr: u64,
    phnum: u16,
}
/// Load segments whose pages touch and have the same rights.
#[derive(Clone, Copy)]
pub(crate) struct Run<'a> { pub(crate) segments: &'a [Segment] }
impl Run<'_> {
    pub(crate) fn pages(&self) -> (u64, u64) {
        let last = &self.segments[self.segments.len() - 1];
        (self.segments[0].address & !4095, (last.address + last.memory_size).next_multiple_of(4096))
    }
    pub(crate) fn permissions(&self) -> u8 { self.segments[0].permissions }
}
impl Image {
    fn runs(&self) -> impl Iterator<Item = Run<'_>> {
        self.segments
            .chunk_by(|a, b| a.permissions == b.permissions && b.address & !4095 <= (a.address + a.memory_size).next_multiple_of(4096))
            .map(|segments| Run { segments })
    }
    pub(crate) fn read_only(&self) -> impl Iterator<Item = Run<'_>> { self.runs().filter(|r| r.permissions() & WRITE == 0) }
    pub(crate) fn writable(&self) -> impl Iterator<Item = Run<'_>> { self.runs().filter(|r| r.permissions() & WRITE != 0) }
    pub(crate) fn end(&self) -> u64 { self.base + u64::from(self.length) }
    /// Is this the program in that file?
    pub(crate) fn is(&self, file: &[u8]) -> bool { self.source.agrees(file) }
    pub(crate) fn content(&self, s: &Segment) -> &[u8] {
        self.source.get(s.file_offset, s.file_size).expect("checked with the layout")
    }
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
            moves: layout.moves,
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
        // Byte-disjoint LOAD segments are ordered. Their page starts and
        // ends are both monotone. Merge the endpoints once; each emitted
        // interval has one permission and a constant set of logical ranges.
        // The preflight rejects W^X conflicts before taking any mapping.
        let pages: Vec<_> = self.segments.iter().map(|s| {
            work.declared_bss += s.memory_size - s.file_size as u64;
            (s.address >> 12, ((s.address + s.memory_size - 1) >> 12) + 1)
        }).collect();
        let mut spans = Vec::new();
        let (mut ended, mut begun, mut at) = (0, 0, pages[0].0);
        loop {
            while pages.get(begun).is_some_and(|p| p.0 == at) {
                begun += 1;
            }
            while pages.get(ended).is_some_and(|p| p.1 == at) {
                ended += 1;
            }
            let next = pages.get(begun).map_or(u64::MAX, |p| p.0)
                .min(pages.get(ended).map_or(u64::MAX, |p| p.1));
            if next == u64::MAX {
                break;
            }
            if ended != begun {
                let permissions = self.segments[ended].permissions;
                if self.segments[ended + 1..begun].iter().any(|s| s.permissions != permissions) {
                    return Err(ElfError::Layout);
                }
                spans.push((at, next, permissions, ended..begun));
            }
            at = next;
        }

        let initial = memory.pristine_elf();
        let ranges: Vec<_> = self.segments.iter().map(|s|
            memory.logical_range(s.address, s.address + s.memory_size)).collect();
        let mut runs = Vec::new();
        let mut first = 0;
        while first < spans.len() {
            let mut end = first + 1;
            while end < spans.len() && spans[end - 1].1 == spans[end].0 {
                end += 1;
            }
            let base = spans[first].0;
            let limit = spans[end - 1].1;
            let deferred = initial && end == spans.len()
                && self.segments.last().is_some_and(|s| s.memory_size > s.file_size as u64);
            let frames = memory.new_load_run((limit - base) as usize, deferred);
            runs.push((base << 12, limit << 12, frames[0]));
            for (lo, hi, permissions, scope) in &spans[first..end] {
                let pages = (*lo - base) as usize..(*hi - base) as usize;
                memory.install_load_extent(*lo, &frames[pages], *permissions,
                    &ranges[scope.clone()], index, initial).map_err(|_| ElfError::Bounds)?;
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
        }
        let after = memory.frame_work();
        work.frame_allocated_zeroed = after.allocated_zeroed - before.allocated_zeroed;
        work.frame_cleared = after.cleared - before.cleared;
        work.frame_copied = after.copied - before.copied;
        Ok(work)
    }
}
