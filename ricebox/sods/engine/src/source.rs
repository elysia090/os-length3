//! Incremental ELF transport. Rust requests each necessary file range once;
//! immutable compact storage keeps file offsets without reserving file holes.
use crate::elf::{ElfError, Header, Layout};

const MAGIC: &[u8; 8] = b"SODSSRC1";
const PAGE: usize = 65536;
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
        20 + self.parts.len() * 16 + self.bytes.len()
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
        let mut owned = Vec::new();
        let mut previous = 0;
        for i in 0..count {
            let start = u64::from_le_bytes(take(bytes, &mut at, 8)?.try_into().unwrap());
            let n = u64::from_le_bytes(take(bytes, &mut at, 8)?.try_into().unwrap());
            let end = start.checked_add(n).ok_or(ElfError::Bounds)?;
            if n == 0 || end > length || i > 0 && start <= previous {
                return Err(ElfError::Format);
            }
            let n = usize::try_from(n).map_err(|_| ElfError::Bounds)?;
            let data = take(bytes, &mut at, n)?;
            parts.push(Part {
                range: Range { start, end },
                at: owned.len(),
            });
            owned.extend_from_slice(data);
            previous = end;
        }
        if at != bytes.len() || previous != length {
            return Err(ElfError::Format);
        }
        Ok(Self {
            bytes: owned,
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
    Payload,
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
    payload: Vec<u8>,
    header: Option<Header>,
    layout: Option<Layout>,
    loads: Vec<Part>,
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
            payload: Vec::new(),
            header: None,
            layout: None,
            loads: Vec::new(),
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
            Destination::Payload => &mut self.payload,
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
        let ranges = union(
            layout
                .segments
                .iter()
                .map(|s| Range {
                    start: s.file_offset,
                    end: s.file_offset + s.file_size as u64,
                })
                .collect(),
        );
        let ph = Range {
            start: header.ph_offset,
            end: header.ph_offset + self.table.len() as u64,
        };
        let metadata = union(vec![Range { start: 0, end: 64 }, ph]);
        let reserved = (mapped as usize)
            .checked_add(PAGE - 1)
            .ok_or(ElfError::Bounds)?
            & !(PAGE - 1);
        self.payload = vec![0; reserved];
        self.requests.clear();
        self.next = 0;
        let mut at = 0;
        for &range in &ranges {
            self.loads.push(Part { range, at });
            for (meta, bytes) in [
                (Range { start: 0, end: 64 }, self.header_bytes.as_slice()),
                (ph, self.table.as_slice()),
            ] {
                if let Some(r) = range.intersection(meta) {
                    self.payload[at + (r.start - range.start) as usize
                        ..at + (r.end - range.start) as usize]
                        .copy_from_slice(
                            &bytes[(r.start - meta.start) as usize..(r.end - meta.start) as usize],
                        );
                }
            }
            for r in missing(range, &metadata) {
                self.requests.push(Request {
                    range: r,
                    at: at + (r.start - range.start) as usize,
                    destination: Destination::Payload,
                });
            }
            at += range.len();
        }
        self.work.headers = header.count as u64;
        self.work.ranges = ranges.len() as u64;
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
        if self.stage != Stage::Done {
            return Err(ElfError::Format);
        }
        let header = self.header.as_ref().ok_or(ElfError::Format)?;
        let ph = Range {
            start: header.ph_offset,
            end: header.ph_offset + self.table.len() as u64,
        };
        let head = Range { start: 0, end: 64 };
        let metadata = union(vec![head, ph]);
        // These disjoint pieces are exactly the completed requests. Sorting
        // their small index permits one linear copy of owned bytes; no pass
        // over holes, byte bitmap, or repeated per-output-range source scan.
        let mut pieces = vec![(head, self.header_bytes.as_slice())];
        for r in missing(ph, &[head]) {
            pieces.push((
                r,
                &self.table[(r.start - ph.start) as usize..(r.end - ph.start) as usize],
            ));
        }
        for p in &self.loads {
            for r in missing(p.range, &metadata) {
                pieces.push((
                    r,
                    &self.payload[p.at + (r.start - p.range.start) as usize
                        ..p.at + (r.end - p.range.start) as usize],
                ));
            }
        }
        pieces.sort_unstable_by_key(|(r, _)| r.start);
        let mut bytes = Vec::with_capacity(self.work.transferred as usize);
        let mut parts: Vec<Part> = Vec::new();
        for (range, data) in pieces {
            if let Some(last) = parts.last_mut() {
                if range.start < last.range.end {
                    return Err(ElfError::Format);
                }
                if range.start == last.range.end {
                    last.range.end = range.end;
                } else {
                    parts.push(Part {
                        range,
                        at: bytes.len(),
                    });
                }
            } else {
                parts.push(Part { range, at: 0 });
            }
            bytes.extend_from_slice(data);
        }
        let length = parts.last().ok_or(ElfError::Format)?.range.end;
        let source = Source {
            bytes,
            parts,
            length,
        };
        Ok(Prepared {
            source,
            layout: self.layout.ok_or(ElfError::Format)?,
            work: self.work,
            file_length: self.file_length,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(bytes: &mut [u8], at: usize, n: usize, value: u64) {
        bytes[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
    }
    fn fixture() -> Vec<u8> {
        let mut bytes = vec![91; 0x2080];
        bytes[..64].fill(0);
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        for (at, n, value) in [
            (16, 2, 2),
            (18, 2, 62),
            (20, 4, 1),
            (24, 8, 0x400080),
            (32, 8, 64),
            (52, 2, 64),
            (54, 2, 56),
            (56, 2, 3),
        ] {
            put(&mut bytes, at, n, value);
        }
        for (i, (offset, address, file, memory, flags)) in [
            (0, 0x400000, 256, 256, 5),
            (0x2000, 0x410000, 17, 32, 6),
            (0x2000, 0x420000, 17, 32, 6),
        ]
        .into_iter()
        .enumerate()
        {
            let at = 64 + i * 56;
            bytes[at..at + 56].fill(0);
            for (off, n, v) in [
                (0, 4, 1),
                (4, 4, flags),
                (8, 8, offset),
                (16, 8, address),
                (32, 8, file),
                (40, 8, memory),
                (48, 8, 1),
            ] {
                put(&mut bytes, at + off, n, v);
            }
        }
        bytes
    }
    fn feed(bytes: &[u8]) -> (Prepared, Vec<(u64, usize)>) {
        let mut reader = Reader::new(bytes.len() as u64, None).unwrap();
        let mut requests = Vec::new();
        while let Some((offset, out)) = reader.request() {
            requests.push((offset, out.len()));
            out.copy_from_slice(&bytes[offset as usize..offset as usize + out.len()]);
            if reader.commit().unwrap() {
                break;
            }
        }
        (reader.finish().unwrap(), requests)
    }
    #[test]
    fn staged_source_is_exact_and_aliases_do_not_charge_transport_twice() {
        let bytes = fixture();
        let (prepared, requests) = feed(&bytes);
        assert_eq!(requests, [(0, 64), (64, 168), (232, 24), (8192, 17)]);
        assert_eq!(prepared.work.values(), [273, 3, 2, 290, 30, 232, 65536]);
        for (offset, n) in [(0, 256), (8192, 17)] {
            assert_eq!(
                prepared.source.get(offset, n).unwrap(),
                &bytes[offset as usize..offset as usize + n]
            );
        }
        assert!(prepared.source.get(256, 1).is_err());
        let source = Source::decode(&prepared.source.encode()).unwrap();
        assert_eq!(source.get(8192, 17).unwrap(), &bytes[8192..8209]);
        assert_eq!(source.length(), 8209);
        let mut changed = bytes.clone();
        changed[3000] = 13;
        changed.resize(bytes.len() + 4096, 12);
        assert_eq!(feed(&changed).0.source.encode(), source.encode());
        assert!(crate::elf::Image::from_layout(source, prepared.layout).is_ok());
    }
    #[test]
    fn early_metadata_refusal_does_not_request_payload() {
        let mut bytes = fixture();
        put(&mut bytes, 32, 8, u64::MAX - 15);
        let mut reader = Reader::new(bytes.len() as u64, None).unwrap();
        let (at, out) = reader.request().unwrap();
        assert_eq!(at, 0);
        out.copy_from_slice(&bytes[..64]);
        assert!(reader.commit().is_err());
    }
    #[test]
    fn range_subtraction_matches_an_independent_small_byte_set() {
        let mut seed = 11u64;
        for _ in 0..30000 {
            let mut sample = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                (seed >> 32) % 96
            };
            let mut metadata = Vec::new();
            let mut loads = Vec::new();
            for i in 0..8 {
                let a = sample();
                let b = sample();
                let r = Range {
                    start: a.min(b),
                    end: a.max(b),
                };
                if i < 2 {
                    metadata.push(r)
                } else {
                    loads.push(r)
                }
            }
            let seen = union(metadata.clone());
            let merged = union(loads.clone());
            let mut visits = [0u8; 96];
            for r in seen
                .iter()
                .copied()
                .chain(merged.iter().flat_map(|&r| missing(r, &seen)))
            {
                for n in r.start..r.end {
                    visits[n as usize] += 1;
                }
            }
            for i in 0..96 {
                let wanted = metadata
                    .iter()
                    .chain(&loads)
                    .any(|r| r.start <= i && i < r.end);
                assert_eq!(visits[i as usize], u8::from(wanted));
            }
        }
    }
}
