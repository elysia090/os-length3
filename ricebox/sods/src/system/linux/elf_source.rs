//! Incremental ELF transport. Rust requests each necessary file range once;
//! immutable compact storage keeps file offsets without reserving file holes.
use crate::system::linux::elf::{ElfError, Header, Layout};

const MAGIC: &[u8; 8] = b"SODSSRC1";
const MAX_LOADS: usize = 32;
const MAX_INITIALIZER: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Range {
    start: u64,
    end: u64,
}
impl Range {
    fn len(self) -> usize {
        (self.end - self.start) as usize
    }
    fn intersection(self, other: Self) -> Option<Self> {
        let r = Self {
            start: self.start.max(other.start),
            end: self.end.min(other.end),
        };
        (r.start < r.end).then_some(r)
    }
}
fn union(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.retain(|r| r.start < r.end);
    ranges.sort_unstable_by_key(|r| r.start);
    let mut out: Vec<Range> = Vec::new();
    for r in ranges {
        if let Some(last) = out.last_mut().filter(|last| r.start <= last.end) {
            last.end = last.end.max(r.end);
        } else {
            out.push(r);
        }
    }
    out
}
fn missing(mut range: Range, seen: &[Range]) -> Vec<Range> {
    let mut out = Vec::new();
    for &s in seen {
        if s.end <= range.start {
            continue;
        }
        if s.start >= range.end {
            break;
        }
        if range.start < s.start {
            out.push(Range {
                start: range.start,
                end: s.start,
            });
        }
        range.start = range.start.max(s.end);
        if range.start >= range.end {
            return out;
        }
    }
    if range.start < range.end {
        out.push(range);
    }
    out
}
#[derive(Clone, Copy)]
struct Part {
    range: Range,
    at: usize,
}

/// Only recorded source intervals exist. File holes have neither bytes nor
/// backing allocation, even when a load has a large original file offset.
pub(crate) struct Source {
    bytes: Vec<u8>,
    parts: Vec<Part>,
    length: u64,
}
/// Validated offsets within the encoded source, before selecting its backing.
pub(super) struct Encoding {
    parts: Vec<Part>,
    length: u64,
    encoded_len: usize,
}
impl Encoding {
    pub(super) fn bind(mut self, bytes: Vec<u8>, base: usize) -> Source {
        // Both callers pass the exact checked slice, with any namespace gone.
        assert_eq!(bytes.len().checked_sub(base), Some(self.encoded_len));
        for p in &mut self.parts {
            p.at += base;
        }
        Source { bytes, parts: self.parts, length: self.length }
    }
}
impl Source {
    pub fn whole(bytes: Vec<u8>) -> Self {
        let length = bytes.len() as u64;
        Self {
            bytes,
            parts: vec![Part {
                range: Range {
                    start: 0,
                    end: length,
                },
                at: 0,
            }],
            length,
        }
    }
    // The owned frame includes a length prefix and range headers. Neither
    // contributes to the original payload budget or its re-encoded size.
    fn payload_len(&self) -> usize {
        self.parts.iter().map(|p| p.range.len()).sum()
    }
    /// Does a whole file have every byte this source recorded?
    pub fn agrees(&self, file: &[u8]) -> bool {
        self.length == file.len() as u64 && self.parts.iter().all(|p| {
            self.bytes.get(p.at..p.at + p.range.len()) == file.get(p.range.start as usize..p.range.end as usize)
        })
    }
    pub fn length(&self) -> u64 {
        self.length
    }
    pub fn get(&self, offset: u64, length: usize) -> Result<&[u8], ElfError> {
        if length == 0 {
            return Ok(&[]);
        }
        let end = offset.checked_add(length as u64).ok_or(ElfError::Bounds)?;
        let n = self.parts.partition_point(|p| p.range.start <= offset);
        let p = self
            .parts
            .get(n.checked_sub(1).ok_or(ElfError::Bounds)?)
            .ok_or(ElfError::Bounds)?;
        if end > p.range.end {
            return Err(ElfError::Bounds);
        }
        let at = p.at + usize::try_from(offset - p.range.start).map_err(|_| ElfError::Bounds)?;
        self.bytes.get(at..at + length).ok_or(ElfError::Bounds)
    }
    pub fn encoded_len(&self) -> usize {
        20 + self.parts.len() * 16 + self.payload_len()
    }
    pub fn append_encoding(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.length.to_le_bytes());
        out.extend_from_slice(&(self.parts.len() as u32).to_le_bytes());
        for p in &self.parts {
            out.extend_from_slice(&p.range.start.to_le_bytes());
            out.extend_from_slice(&(p.range.len() as u64).to_le_bytes());
            out.extend_from_slice(&self.bytes[p.at..p.at + p.range.len()]);
        }
    }
    #[cfg(test)]
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.encoded_len());
        self.append_encoding(&mut out);
        out
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, ElfError> {
        Ok(Self::inspect(bytes)?.bind(bytes.to_vec(), 0))
    }
    pub(super) fn inspect(bytes: &[u8]) -> Result<Encoding, ElfError> {
        if bytes.get(..8) != Some(MAGIC) {
            return Err(ElfError::Format);
        }
        let mut at = 8usize;
        fn take<'a>(b: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8], ElfError> {
            let end = at.checked_add(n).ok_or(ElfError::Bounds)?;
            let out = b.get(*at..end).ok_or(ElfError::Bounds)?;
            *at = end;
            Ok(out)
        }
        let length = u64::from_le_bytes(take(bytes, &mut at, 8)?.try_into().unwrap());
        let count = u32::from_le_bytes(take(bytes, &mut at, 4)?.try_into().unwrap()) as usize;
        if count == 0 || count > MAX_LOADS + 2 {
            return Err(ElfError::Format);
        }
        let mut parts = Vec::with_capacity(count);
        let mut previous = 0;
        for i in 0..count {
            let start = u64::from_le_bytes(take(bytes, &mut at, 8)?.try_into().unwrap());
            let n = u64::from_le_bytes(take(bytes, &mut at, 8)?.try_into().unwrap());
            let end = start.checked_add(n).ok_or(ElfError::Bounds)?;
            if n == 0 || end > length || i > 0 && start <= previous {
                return Err(ElfError::Format);
            }
            let n = usize::try_from(n).map_err(|_| ElfError::Bounds)?;
            let payload = at;
            take(bytes, &mut at, n)?;
            parts.push(Part {
                range: Range { start, end },
                at: payload,
            });
            previous = end;
        }
        if at != bytes.len() || previous != length {
            return Err(ElfError::Format);
        }
        Ok(Encoding {
            encoded_len: bytes.len(),
            parts,
            length,
        })
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Work {
    pub transferred: u64,
    pub headers: u64,
    pub ranges: u64,
    pub mapped: u64,
    pub zero: u64,
    pub staged: u64,
    pub reserved: u64,
}
impl Work {
    pub fn values(self) -> [u64; 7] {
        [
            self.transferred,
            self.headers,
            self.ranges,
            self.mapped,
            self.zero,
            self.staged,
            self.reserved,
        ]
    }
}
#[derive(Clone, Copy)]
enum Destination {
    Header,
    Table,
    Source,
}
#[derive(Clone, Copy)]
struct Request {
    range: Range,
    at: usize,
    destination: Destination,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Header,
    Table,
    Payload,
    Done,
}
pub(crate) struct Reader {
    file_length: u64,
    bias: Option<u64>,
    header_bytes: Box<[u8; 64]>,
    table: Vec<u8>,
    bytes: Vec<u8>,
    header: Option<Header>,
    layout: Option<Layout>,
    parts: Vec<Part>,
    stage: Stage,
    requests: Vec<Request>,
    next: usize,
    work: Work,
}
pub(crate) struct Prepared {
    pub source: Source,
    pub layout: Layout,
    pub work: Work,
    pub file_length: u64,
}
impl Reader {
    pub fn new(file_length: u64, bias: Option<u64>) -> Result<Self, ElfError> {
        if file_length < 64 {
            return Err(ElfError::Bounds);
        }
        Ok(Self {
            file_length,
            bias,
            header_bytes: Box::new([0; 64]),
            table: Vec::new(),
            bytes: Vec::new(),
            header: None,
            layout: None,
            parts: Vec::new(),
            stage: Stage::Header,
            requests: vec![Request {
                range: Range { start: 0, end: 64 },
                at: 0,
                destination: Destination::Header,
            }],
            next: 0,
            work: Work::default(),
        })
    }
    pub fn bias(&self) -> Option<u64> {
        self.bias
    }
    pub fn request(&mut self) -> Option<(u64, &mut [u8])> {
        let r = *self.requests.get(self.next)?;
        let storage: &mut [u8] = match r.destination {
            Destination::Header => self.header_bytes.as_mut(),
            Destination::Table => &mut self.table,
            Destination::Source => &mut self.bytes,
        };
        Some((r.range.start, &mut storage[r.at..r.at + r.range.len()]))
    }
    pub fn commit(&mut self) -> Result<bool, ElfError> {
        let r = self.requests.get(self.next).ok_or(ElfError::Format)?;
        self.work.transferred += r.range.len() as u64;
        self.next += 1;
        if self.next < self.requests.len() {
            return Ok(false);
        }
        match self.stage {
            Stage::Header => {
                let header =
                    Header::parse(self.header_bytes.as_ref(), self.file_length, self.bias)?;
                self.table = vec![0; header.count * 56];
                let ph = Range {
                    start: header.ph_offset,
                    end: header.ph_offset + self.table.len() as u64,
                };
                if let Some(r) = ph.intersection(Range { start: 0, end: 64 }) {
                    self.table[(r.start - ph.start) as usize..(r.end - ph.start) as usize]
                        .copy_from_slice(&self.header_bytes[r.start as usize..r.end as usize]);
                }
                self.requests = missing(ph, &[Range { start: 0, end: 64 }])
                    .into_iter()
                    .map(|r| Request {
                        range: r,
                        at: (r.start - ph.start) as usize,
                        destination: Destination::Table,
                    })
                    .collect();
                self.next = 0;
                self.header = Some(header);
                self.stage = Stage::Table;
                if self.requests.is_empty() {
                    self.prepare_payload()?;
                }
            }
            Stage::Table => self.prepare_payload()?,
            Stage::Payload => self.stage = Stage::Done,
            Stage::Done => return Err(ElfError::Format),
        }
        Ok(self.stage == Stage::Done)
    }
    fn prepare_payload(&mut self) -> Result<(), ElfError> {
        let header = self.header.as_ref().ok_or(ElfError::Format)?;
        let layout = header.layout(&self.table)?;
        if layout.segments.len() > MAX_LOADS {
            return Err(ElfError::Unsupported);
        }
        let mapped = layout
            .segments
            .iter()
            .try_fold(0u64, |n, s| n.checked_add(s.file_size as u64))
            .ok_or(ElfError::Bounds)?;
        // The public initialized-image budget counts every private mapping,
        // not just the immutable source union. An image also needs nonempty
        // metadata, so a payload alone reaching the ceiling cannot be admitted.
        if mapped >= MAX_INITIALIZER {
            return Err(ElfError::Unsupported);
        }
        let mut ranges = union(
            layout
                .segments
                .iter()
                .map(|s| Range {
                    start: s.file_offset,
                    end: s.file_offset + s.file_size as u64,
                })
                .collect(),
        );
        let load_ranges = ranges.len() as u64;
        let head = Range { start: 0, end: 64 };
        let ph = Range {
            start: header.ph_offset,
            end: header.ph_offset + self.table.len() as u64,
        };
        let metadata = union(vec![head, ph]);
        ranges.extend_from_slice(&metadata);
        let canonical = union(ranges);
        // Header, PH table and load bytes have one canonical representation.
        // Assign each union interval an owned offset before issuing payload
        // requests. Metadata may be outside, inside, or split by the loads;
        // no byte is requested twice and finish never repacks the image.
        let reserved = canonical
            .iter()
            .try_fold(0usize, |n, part| n.checked_add(part.len()))
            .ok_or(ElfError::Bounds)?;
        self.bytes = vec![0; reserved];
        self.parts = Vec::with_capacity(canonical.len());
        self.requests.clear();
        self.next = 0;
        let mut at = 0;
        for range in canonical {
            self.parts.push(Part { range, at });
            for (meta, bytes) in [
                (head, self.header_bytes.as_slice()),
                (ph, self.table.as_slice()),
            ] {
                if let Some(r) = range.intersection(meta) {
                    let target = at + (r.start - range.start) as usize;
                    let source = (r.start - meta.start) as usize;
                    self.bytes[target..target + r.len()]
                        .copy_from_slice(&bytes[source..source + r.len()]);
                }
            }
            for r in missing(range, &metadata) {
                self.requests.push(Request {
                    range: r,
                    at: at + (r.start - range.start) as usize,
                    destination: Destination::Source,
                });
            }
            at += range.len();
        }

        self.work.headers = header.count as u64;
        self.work.ranges = load_ranges;
        self.work.mapped = mapped;
        self.work.zero = layout
            .segments
            .iter()
            .map(|s| s.memory_size - s.file_size as u64)
            .sum();
        self.work.staged = (64 + self.table.len()) as u64;
        self.work.reserved = reserved as u64;
        self.layout = Some(layout);
        self.stage = if self.requests.is_empty() {
            Stage::Done
        } else {
            Stage::Payload
        };
        Ok(())
    }

    pub fn finish(self) -> Result<Prepared, ElfError> {
        if self.stage != Stage::Done || self.work.transferred != self.bytes.len() as u64 {
            return Err(ElfError::Format);
        }
        let length = self.parts.last().ok_or(ElfError::Format)?.range.end;
        Ok(Prepared {
            source: Source {
                bytes: self.bytes,
                parts: self.parts,
                length,
            },
            layout: self.layout.ok_or(ElfError::Format)?,
            work: self.work,
            file_length: self.file_length,
        })
    }

}

#[cfg(test)]
#[path = "../../../test/unit/system/linux/elf_source.rs"]
mod tests;
