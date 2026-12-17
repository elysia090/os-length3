//! Read-only admission of the file-backed code in a static ELF64 image.
//! No section table, guest segments, relocations, stack or process are loaded.
use std::ops::Range;

use super::x86::{self, DecodeError};

const ELF_HEADER: usize = 64;
const PROGRAM_HEADER: usize = 56;
pub(crate) const PAGE: u64 = 4096;
// Keep the low-half address envelope of Sods's userspace profile.
pub(crate) const USER_END: u64 = (1 << 47) - PAGE;

const LOAD: u32 = 1;
const DYNAMIC: u32 = 2;
const INTERP: u32 = 3;
const NOTE: u32 = 4;
const GNU_EH_FRAME: u32 = 0x6474_e550;
const GNU_RELRO: u32 = 0x6474_e552;
const GNU_PROPERTY: u32 = 0x6474_e553;
const GNU_STACK: u32 = 0x6474_e551;
const EXECUTE: u32 = 1;
const WRITE: u32 = 2;
const READ: u32 = 4;
const PERMISSIONS: u32 = READ | WRITE | EXECUTE;

/// The profile admits an immutable snapshot, not a valid Linux process.
#[derive(Debug)]
pub struct Image {
    bytes: Vec<u8>,
    entry: u64,
    bias: u64,
    loads: Vec<Load>,
    relative_relocations: usize,
    program_headers: Option<ProgramHeaders>,
}

/// The exact readable mapping of the program-header table, if unique.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramHeaders {
    pub address: u64,
    pub entry_size: u16,
    pub count: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Load {
    pub addresses: Range<u64>,
    pub file: Range<usize>,
    pub permissions: Permissions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permissions(u32);

impl Permissions {
    pub fn read(self) -> bool { self.0 & READ != 0 }
    pub fn write(self) -> bool { self.0 & WRITE != 0 }
    pub fn execute(self) -> bool { self.0 & EXECUTE != 0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    Header,
    Unsupported { kind: u16, machine: u16 },
    ProgramHeaders,
    Bias { kind: u16, requested: Option<u64> },
    Interpreter { index: usize },
    Metadata { index: usize },
    Property { index: usize },
    Dynamic(DynamicError),
    UnsupportedHeader { index: usize, kind: u32 },
    Stack { index: usize, flags: u32 },
    Segment { index: usize, error: LoadError },
    NoLoad,
    Entry(RangeError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynamicError {
    Header,
    Unclosed,
    NotPie,
    Dependency,
    TextRelocation,
    Tag(u64),
    Table,
    Record { index: usize, info: u64 },
    Destination { index: usize, address: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    Flags(u32),
    WriteExecute,
    FileLargerThanMemory,
    FileBounds,
    AddressBounds,
    Alignment,
    OutOfOrder,
    Overlap,
    SharedPage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeError {
    Empty,
    AddressOverflow,
    Outside { at: u64 },
    NonExecutable { at: u64 },
    ZeroFill { at: u64 },
    CrossSegment { at: u64 },
}

/// A borrowed, fixed-address slice from a single non-writable executable load.
#[derive(Clone, Copy, Debug)]
pub struct Executable<'a> {
    base: u64,
    bytes: &'a [u8],
}

impl<'a> Executable<'a> {
    pub fn base(self) -> u64 { self.base }
    pub fn bytes(self) -> &'a [u8] { self.bytes }

    /// The decoder still checks instruction boundaries and profile membership.
    pub fn translate(self) -> Result<x86::Image, DecodeError> {
        x86::decode(self.bytes, self.base)
    }
}

impl Image {
    pub fn parse(bytes: Vec<u8>) -> Result<Self, ImageError> {
        Self::parse_at(bytes, None)
    }

    /// Admit a fixed ET_EXEC or a static PIE at a caller-declared bias.
    /// This only authorizes pre-relocation file-backed execution bytes; it
    /// neither allocates guest pages nor applies relocations or initializers.
    pub fn parse_at(bytes: Vec<u8>, requested: Option<u64>) -> Result<Self, ImageError> {
        let h = bytes.get(..ELF_HEADER).ok_or(ImageError::Header)?;
        if h[..7] != *b"\x7fELF\x02\x01\x01"
            || !matches!(h[7], 0 | 3)
            || h[8] != 0
            || word(h, 20) != 1
            || word(h, 48) != 0
            || half(h, 52) as usize != ELF_HEADER
            || half(h, 54) as usize != PROGRAM_HEADER
        {
            return Err(ImageError::Header);
        }
        let kind = half(h, 16);
        let machine = half(h, 18);
        if !matches!(kind, 2 | 3) || machine != 62 {
            return Err(ImageError::Unsupported { kind, machine });
        }
        let pie = kind == 3;
        let bias = match (pie, requested) {
            (false, None | Some(0)) => 0,
            (true, Some(bias)) if bias % PAGE == 0 => bias,
            _ => return Err(ImageError::Bias { kind, requested }),
        };
        let entry = quad(h, 24).checked_add(bias)
            .ok_or(ImageError::Entry(RangeError::AddressOverflow))?;
        let count = half(h, 56);
        if matches!(count, 0 | u16::MAX) {
            return Err(ImageError::ProgramHeaders);
        }
        let offset = usize::try_from(quad(h, 32)).map_err(|_| ImageError::ProgramHeaders)?;
        let length = usize::from(count) * PROGRAM_HEADER;
        let end = offset.checked_add(length).ok_or(ImageError::ProgramHeaders)?;
        let table = bytes.get(offset..end).ok_or(ImageError::ProgramHeaders)?;
        if offset < ELF_HEADER {
            return Err(ImageError::ProgramHeaders);
        }

        let mut loads = Vec::<Load>::new();
        let mut stack = false;
        let mut dynamic = None;
        for (index, ph) in table.chunks_exact(PROGRAM_HEADER).enumerate() {
            match word(ph, 0) {
                0 => {}
                INTERP => return Err(ImageError::Interpreter { index }),
                DYNAMIC if pie => {
                    if dynamic.replace(ph).is_some() {
                        return Err(ImageError::Dynamic(DynamicError::Header));
                    }
                }
                NOTE | GNU_EH_FRAME | GNU_RELRO if pie => {
                    if backing(&bytes, quad(ph, 8), quad(ph, 32)).is_none() {
                        return Err(ImageError::Metadata { index });
                    }
                }
                GNU_PROPERTY if pie => {
                    let raw = backing(&bytes, quad(ph, 8), quad(ph, 32))
                        .ok_or(ImageError::Metadata { index })?;
                    if !advisory_property(raw) {
                        return Err(ImageError::Property { index });
                    }
                }
                GNU_STACK => {
                    let flags = word(ph, 4);
                    if stack || flags & !(READ | WRITE) != 0 {
                        return Err(ImageError::Stack { index, flags });
                    }
                    stack = true;
                }
                LOAD => {
                    let segment = |error| ImageError::Segment { index, error };
                    let Some(load) = Load::parse(ph, bytes.len(), bias).map_err(segment)? else {
                        continue;
                    };
                    if let Some(last) = loads.last() {
                        if last.addresses.start > load.addresses.start {
                            return Err(segment(LoadError::OutOfOrder));
                        }
                        if last.addresses.end > load.addresses.start {
                            return Err(segment(LoadError::Overlap));
                        }
                        // Adjacent logical segments may nonetheless share a
                        // page. Do not guess that one Linux mapping wins.
                        if (last.addresses.end - 1) / PAGE == load.addresses.start / PAGE {
                            return Err(segment(LoadError::SharedPage));
                        }
                    }
                    loads.push(load);
                }
                kind => return Err(ImageError::UnsupportedHeader { index, kind }),
            }
        }
        if loads.is_empty() {
            return Err(ImageError::NoLoad);
        }
        let dynamic = dynamic.map(|ph| (quad(ph, 8), quad(ph, 16), quad(ph, 32), quad(ph, 40)));
        let program_headers = mapped_headers(&loads, offset..end, count);
        let mut image = Self { bytes, entry, bias, loads, relative_relocations: 0, program_headers };
        if pie {
            let ph = dynamic.ok_or(ImageError::Dynamic(DynamicError::Header))?;
            image.relative_relocations = image.check_dynamic(ph).map_err(ImageError::Dynamic)?;
        }
        image.entry_code(1).map_err(ImageError::Entry)?;
        Ok(image)
    }

    pub fn entry(&self) -> u64 { self.entry }
    pub fn load_bias(&self) -> u64 { self.bias }
    pub fn loads(&self) -> &[Load] { &self.loads }

    pub(crate) fn file_bytes(&self) -> &[u8] { &self.bytes }

    pub fn program_headers(&self) -> Option<ProgramHeaders> { self.program_headers }

    /// Validated relative records in writable loads. None has been applied.
    pub fn relative_relocations(&self) -> usize { self.relative_relocations }

    pub fn entry_code(&self, length: usize) -> Result<Executable<'_>, RangeError> {
        self.executable(self.entry, length)
    }

    /// The first byte outside a single file-backed executable range is
    /// reported; another independently admitted segment is a scope boundary.
    /// Neither this boundary nor any rejection models a CPU fault.
    pub fn executable(&self, start: u64, length: usize) -> Result<Executable<'_>, RangeError> {
        if length == 0 {
            return Err(RangeError::Empty);
        }
        let length = u64::try_from(length).map_err(|_| RangeError::AddressOverflow)?;
        let end = start.checked_add(length).ok_or(RangeError::AddressOverflow)?;
        self.executable_window(start,Some(end))
    }

    /// Borrow the remaining immutable file-backed bytes of this load.
    /// The decoder, not this view, decides how much is actually examined.
    pub(crate) fn executable_tail(&self,start:u64)->Result<Executable<'_>,RangeError> {
        self.executable_window(start,None)
    }

    fn executable_window(&self,start:u64,end:Option<u64>)->Result<Executable<'_>,RangeError> {
        let load = self.locate(start).ok_or(RangeError::Outside { at: start })?;
        if !load.permissions.execute() {
            return Err(RangeError::NonExecutable { at: start });
        }
        let file_end = load.addresses.start + load.file.len() as u64;
        if start >= file_end {
            return Err(RangeError::ZeroFill { at: start });
        }
        let end=end.unwrap_or(file_end);
        if end > file_end {
            return Err(if file_end < load.addresses.end {
                RangeError::ZeroFill { at: file_end }
            } else {
                RangeError::CrossSegment { at: file_end }
            });
        }
        // Both differences are bounded by the validated in-file slice.
        let first = load.file.start + (start - load.addresses.start) as usize;
        let limit = load.file.start + (end - load.addresses.start) as usize;
        Ok(Executable { base: start, bytes: &self.bytes[first..limit] })
    }

    fn locate(&self, at: u64) -> Option<&Load> {
        let n = self.loads.partition_point(|load| load.addresses.start <= at);
        self.loads.get(n.checked_sub(1)?).filter(|load| load.addresses.contains(&at))
    }

    fn file_window(&self, address: u64, size: u64) -> Option<Range<usize>> {
        let load = self.locate(address).filter(|load| load.permissions.read())?;
        let offset = address - load.addresses.start;
        let end = offset.checked_add(size)?;
        if end > load.file.len() as u64 {
            return None;
        }
        Some(load.file.start + offset as usize..load.file.start + end as usize)
    }

    fn check_dynamic(&self, (offset, start, size, memory): (u64, u64, u64, u64))
        -> Result<usize, DynamicError>
    {
        use DynamicError as E;
        let address = start.checked_add(self.bias).ok_or(E::Header)?;
        let range = self.file_window(address, size).ok_or(E::Header)?;
        if offset != range.start as u64 || size > memory || size % 16 != 0 {
            return Err(E::Header);
        }
        let config = Dynamic::parse(&self.bytes[range])?;
        let Some((start, size)) = config.table()? else {
            return Ok(0);
        };
        let start = start.checked_add(self.bias).ok_or(E::Table)?;
        let range = self.file_window(start, size).ok_or(E::Table)?;
        let records = self.bytes[range].chunks_exact(RELA_BYTES);
        let count = records.len();
        for (index, record) in records.enumerate() {
            let info = quad(record, 8);
            if info != 8 { // R_X86_64_RELATIVE, symbol zero, 8-byte destination.
                return Err(E::Record { index, info });
            }
            let offset = quad(record, 0);
            let at = offset.checked_add(self.bias).ok_or(E::Destination { index, address: offset })?;
            let allowed = self.locate(at).is_some_and(|load| {
                load.permissions.write() && at.checked_add(8).is_some_and(|end| end <= load.addresses.end)
            });
            if !allowed {
                return Err(E::Destination { index, address: at });
            }
            // The signed addend is data; no guest-relative pointer is installed.
        }
        Ok(count)
    }
}

fn mapped_headers(loads: &[Load], file: Range<usize>, count: u16) -> Option<ProgramHeaders> {
    let mut containing = loads.iter().filter(|load| {
        load.permissions.read() && load.file.start <= file.start && file.end <= load.file.end
    });
    let load = containing.next()?;
    if containing.next().is_some() {
        return None;
    }
    let address = load.addresses.start + (file.start - load.file.start) as u64;
    Some(ProgramHeaders { address, entry_size: PROGRAM_HEADER as u16, count })
}

const RELA_BYTES: usize = 24;

#[derive(Default)]
struct Dynamic {
    address: Option<u64>,
    size: Option<u64>,
    stride: Option<u64>,
    count: Option<u64>,
    flags: Option<u64>,
}

impl Dynamic {
    fn parse(bytes: &[u8]) -> Result<Self, DynamicError> {
        use DynamicError as E;
        const PIE: u64 = 0x0800_0000;
        let mut config = Self::default();
        for d in bytes.chunks_exact(16) {
            let tag = quad(d, 0);
            let value = quad(d, 8);
            let field = match tag {
                0 if config.flags.is_some_and(|flags| flags & PIE != 0) => return Ok(config),
                0 => return Err(E::NotPie),
                1 => return Err(E::Dependency), // DT_NEEDED
                22 => return Err(E::TextRelocation),
                30 if value & 4 != 0 => return Err(E::TextRelocation), // DF_TEXTREL
                7 => &mut config.address, // DT_RELA
                8 => &mut config.size, // DT_RELASZ
                9 => &mut config.stride, // DT_RELAENT
                0x6fff_fff9 => &mut config.count, // DT_RELACOUNT
                0x6fff_fffb if value & !(PIE | 1) == 0 => &mut config.flags, // DT_FLAGS_1
                // Symbols, metadata, initializer declarations. This reader
                // never resolves a symbol or invokes an initializer.
                4 | 5 | 6 | 10 | 11 | 12 | 13 | 21 | 25 | 26 | 27 | 28 | 32 | 33
                | 0x6fff_fef5 => continue,
                30 if value & !8 == 0 => continue, // BIND_NOW metadata
                _ => return Err(E::Tag(tag)), // no REL/RELR/JMPREL/other loaders
            };
            if field.replace(value).is_some() {
                return Err(E::Tag(tag));
            }
        }
        Err(E::Unclosed)
    }

    fn table(&self) -> Result<Option<(u64, u64)>, DynamicError> {
        match (self.address, self.size, self.stride) {
            (None, None, None) if self.count.unwrap_or(0) == 0 => Ok(None),
            (Some(start), Some(size), Some(stride))
                if stride == RELA_BYTES as u64 && size % stride == 0
                    && self.count.unwrap_or(0) <= size / stride =>
            {
                Ok((size != 0).then_some((start, size)))
            }
            _ => Err(DynamicError::Table),
        }
    }
}

fn backing(bytes: &[u8], start: u64, size: u64) -> Option<&[u8]> {
    let end = usize::try_from(start.checked_add(size)?).ok()?;
    bytes.get(usize::try_from(start).ok()?..end)
}

fn advisory_property(bytes: &[u8]) -> bool {
    let Some(note) = bytes.get(..16) else {
        return false;
    };
    let data = &bytes[16..];
    // This scope admits only the FEATURE_2_USED and ISA_1_USED properties,
    // not CPU requirements, CET enablement or other architectural changes.
    word(note, 0) == 4 && word(note, 4) as usize == data.len()
        && word(note, 8) == 5 && &note[12..16] == b"GNU\0"
        && data.len() % 16 == 0
        && data.chunks_exact(16).all(|d| {
            matches!(word(d, 0), 0xc001_0001 | 0xc001_0002)
                && word(d, 4) == 4 && word(d, 12) == 0
        })
}

impl Load {
    fn parse(ph: &[u8], file_length: usize, bias: u64) -> Result<Option<Self>, LoadError> {
        let flags = word(ph, 4);
        let offset = quad(ph, 8);
        let start = quad(ph, 16).checked_add(bias).ok_or(LoadError::AddressBounds)?;
        let file_size = quad(ph, 32);
        let mem_size = quad(ph, 40);
        let alignment = quad(ph, 48);
        if file_size > mem_size {
            return Err(LoadError::FileLargerThanMemory);
        }
        if mem_size == 0 {
            return Ok(None);
        }
        if flags & !PERMISSIONS != 0 {
            return Err(LoadError::Flags(flags));
        }
        if flags & (WRITE | EXECUTE) == (WRITE | EXECUTE) {
            return Err(LoadError::WriteExecute);
        }
        let end = start.checked_add(mem_size).filter(|&end| end <= USER_END)
            .ok_or(LoadError::AddressBounds)?;
        let front = usize::try_from(offset).map_err(|_| LoadError::FileBounds)?;
        let limit = offset.checked_add(file_size)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n <= file_length)
            .ok_or(LoadError::FileBounds)?;
        if offset % PAGE != start % PAGE
            || alignment > 1 && (!alignment.is_power_of_two() || offset % alignment != start % alignment)
        {
            return Err(LoadError::Alignment);
        }
        Ok(Some(Self {
            addresses: start..end,
            file: front..limit,
            permissions: Permissions(flags),
        }))
    }
}

fn half(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn quad(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
