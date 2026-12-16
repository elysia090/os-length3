//! Read-only admission for one diskless Linux x86 32-bit direct-boot profile.
//! This is a plan for a fresh physical owner, not a CPU or a kernel witness.
//! Source: https://docs.kernel.org/arch/x86/boot.html#bit-boot-protocol

use std::ops::Range;

pub mod capability;
mod platform;
pub use platform::{CpuIdError, CpuProfile};
pub(crate) mod exception;
pub(crate) mod x87;
pub use x87::{ControlView as X87Control,X87Error};
pub use exception::GateError;
pub(crate) mod control;
pub use control::{ControlError, Paging};
pub(crate) mod paging;
pub use paging::{Level as PageLevel, PageError};
mod flags;
pub use flags::FlagsError;
pub(crate) use flags::{EXCLUDED_FLAGS, RF, admit_stack_flags, stack_image};
mod segments;
pub use segments::{DescriptorError, Segment, Segments};
pub(crate) use segments::{GdtSlot, LongSegment, SegmentUse};

pub const PAGE: u32 = 4096;
pub const RAM_TOP: u32 = 512 * 1024 * 1024;
pub const PHYSICAL_BITS: u8 = 39;
pub const UART: (u16, u8) = (0x3f8, 4);

const SETUP: usize = 0x1f1;
const BOOT_PARAMS: usize = PAGE as usize;
const MEM: [(u64, u64, u32); 3] = [
    (0, 0xa0000, 1),
    (0xa0000, 0x60000, 2),
    (0x100000, RAM_TOP as u64 - 0x100000, 1),
];
const GDT: [u8; 32] = [
    0,0,0,0,0,0,0,0, 0,0,0,0,0,0,0,0,
    0xff,0xff,0,0,0,0x9b,0xcf,0, 0xff,0xff,0,0,0,0x93,0xcf,0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtectedEntry {
    pub eip: u32,
    /// EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI.
    pub gpr: [u32; 8],
    pub segments: Segments,
    /// MOV SS blocks delivery at its following instruction boundary.
    pub ss_shadow: bool,
    pub rflags: u32,
    pub undefined_rflags: u32,
    pub cr0: u32,
    pub cr3: u32,
    pub cr4: u32,
    pub efer: u64,
    pub gdtr: (u32, u16),
    pub idtr: (u32, u16),
}
// The board enters at CPL 0 with A20 on. FS/GS are zero.
// LDTR/TR are unusable on entry.
// Claims here do not advertise CPUID or emulate a protected instruction.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Header,
    Protocol,
    SourceRange,
    KernelAddress,
    CommandLine,
    InitrdLimit,
    PhysicalRange,
    Overlap,
}

#[derive(Clone, Copy)]
struct Layout {
    gdt: u32,
    params: u32,
    command: u32,
    stack_bottom: u32,
    kernel: u32,
    initrd: u32,
}
const BOARD: Layout = Layout {
    gdt: 0x7000, params: 0x9000, command: 0x20000, stack_bottom: 0x3f000,
    kernel: 0x01000000, initrd: 496_107_520,
};

/// All intervals and borrowed source ranges are validated before this exists.
pub struct Plan<'a> {
    entry: ProtectedEntry,
    cpu_profile: Option<CpuProfile>,
    claims: [Range<u32>; 6],
    params: [u8; BOOT_PARAMS],
    command: Vec<u8>,
    image: &'a [u8],
    initrd: &'a [u8],
    image_offset: usize,
}

impl Plan<'_> {
    pub fn entry(&self) -> ProtectedEntry { self.entry }

    /// Select a sealed platform before creating the owner. The ordinary
    /// boot admission has none and does not consult the host CPU.
    pub fn with_cpu_profile(mut self,profile:CpuProfile)->Self {
        self.cpu_profile=Some(profile);
        self
    }

    pub fn cpu_profile(&self)->Option<CpuProfile> { self.cpu_profile }

    pub fn image_file_offset(&self) -> usize { self.image_offset }
    /// GDT, zero page, command, initial stack, workspace, and initrd.
    pub fn claims(&self) -> &[Range<u32>; 6] { &self.claims }
    /// Copy the five byte blocks into a **fresh zeroed** physical owner only.
    /// The rest of the workspace and the stack are retained as implicit zeros.
    pub fn copies(&self) -> [(u32, &[u8]); 5] {
        [
            (self.claims[0].start, &GDT),
            (self.claims[1].start, &self.params),
            (self.claims[2].start, &self.command),
            (self.claims[4].start, self.image),
            (self.claims[5].start, self.initrd),
        ]
    }
}

pub fn admit<'a>(image: &'a [u8], initrd: &'a [u8], command: &[u8])
    -> Result<Plan<'a>, Error>
{
    plan(image, initrd, command, BOARD)
}

fn plan<'a>(image: &'a [u8], initrd: &'a [u8], command: &[u8], at: Layout)
    -> Result<Plan<'a>, Error>
{
    let code = image.get(0x200..0x202).ok_or(Error::Header)?;
    if code[0] != 0xeb || code[1] > 127 { return Err(Error::Header); }
    let end = 0x202 + usize::from(code[1]);
    if !(0x264..=0x290).contains(&end) { return Err(Error::Header); }
    let raw = image.get(..end).ok_or(Error::Header)?;
    if field::<2>(raw, 0x1fe) != [0x55, 0xaa] || &raw[0x202..0x206] != b"HdrS" {
        return Err(Error::Header);
    }
    let protocol = u16::from_le_bytes(field(raw, 0x206));
    if !(0x020c..=0x020f).contains(&protocol) || raw[0x211] & 1 == 0
        || u16::from_le_bytes(field(raw, 0x236)) & 1 == 0
    {
        return Err(Error::Protocol);
    }
    let code32 = word(raw, 0x214);
    let alignment = word(raw, 0x230);
    let relocatable = raw[0x234];
    let preferred = u64::from_le_bytes(field(raw, 0x258));
    // Keep the loaded address and the documented decompression workspace
    // start equal. The profile does not search a second placement.
    if at.kernel < 0x100000 || relocatable > 1
        || (relocatable == 0 && (at.kernel != code32 || preferred != u64::from(at.kernel)))
        || (relocatable != 0 && (preferred > u64::from(at.kernel)
            || !alignment.is_power_of_two() || at.kernel % alignment != 0))
    {
        return Err(Error::KernelAddress);
    }

    // syssize is in 16-byte paragraphs; no setup or trailing bytes are copied.
    let setup = match raw[SETUP] { 0 => 4, n => usize::from(n) };
    let offset = (setup + 1) * 512;
    let body_len = word(raw, 0x1f4).checked_mul(16).ok_or(Error::SourceRange)?;
    let workspace = word(raw, 0x260);
    if body_len == 0 || workspace < body_len { return Err(Error::SourceRange); }
    let source_end = offset.checked_add(body_len as usize).ok_or(Error::SourceRange)?;
    let payload = image.get(offset..source_end).ok_or(Error::SourceRange)?;
    let compressed_at = word(raw, 0x248);
    let compressed_len = word(raw, 0x24c);
    if (compressed_at == 0 && compressed_len != 0)
        || (compressed_at != 0 && (compressed_len == 0
            || compressed_at.checked_add(compressed_len).is_none_or(|end| end > body_len)))
    {
        return Err(Error::SourceRange);
    }

    if command.is_empty() || command.len() > word(raw, 0x238) as usize {
        return Err(Error::CommandLine);
    }
    let command_len = command.len().checked_add(1).ok_or(Error::CommandLine)?;

    // A board cannot advertise the same physical bytes under two authorities.
    let claims = [
        claim(at.gdt, GDT.len())?, claim(at.params, BOOT_PARAMS)?,
        claim(at.command, command_len)?, claim(at.stack_bottom, PAGE as usize)?,
        claim(at.kernel, workspace as usize)?, claim(at.initrd, initrd.len())?,
    ];
    if at.gdt % 8 != 0 || at.params % PAGE != 0 || at.stack_bottom % PAGE != 0 || at.initrd % PAGE != 0 {
        return Err(Error::PhysicalRange);
    }
    if claims[5].end - 1 > word(raw, 0x22c) { return Err(Error::InitrdLimit); }
    for (i, left) in claims.iter().enumerate() {
        if claims[i + 1..].iter().any(|right| left.start < right.end && right.start < left.end) {
            return Err(Error::Overlap);
        }
    }

    if command.contains(&0) { return Err(Error::CommandLine); }

    let mut params = [0; BOOT_PARAMS];
    params[SETUP..end].copy_from_slice(&raw[SETUP..]);
    params[0x210] = 0xff; // BIOS-free loader with no assigned type ID.
    params[0x211] &= !(1 << 6); // The kernel may reload its flat selectors.
    put(&mut params, 0x214, at.kernel.to_le_bytes());
    put(&mut params, 0x218, at.initrd.to_le_bytes());
    put(&mut params, 0x21c, (claims[5].end - claims[5].start).to_le_bytes());
    put(&mut params, 0x228, at.command.to_le_bytes());
    put(&mut params, 0x23c, 0u32.to_le_bytes()); // native hardware_subarch
    put(&mut params, 0x240, 0u64.to_le_bytes());
    put(&mut params, 0x250, 0u64.to_le_bytes()); // no setup_data chain
    params[0x1e8] = MEM.len() as u8;
    for (i, (start, length, kind)) in MEM.into_iter().enumerate() {
        let pos = 0x2d0 + i * 20;
        put(&mut params, pos, start.to_le_bytes());
        put(&mut params, pos + 8, length.to_le_bytes());
        put(&mut params, pos + 16, kind.to_le_bytes());
    }
    let mut cmd = Vec::with_capacity(command_len);
    cmd.extend_from_slice(command);
    cmd.push(0);
    let entry = ProtectedEntry {
        eip: at.kernel, gpr: [0, 0, 0, 0, claims[3].end, 0, at.params, 0],
        segments: Segments::handoff(&GDT), ss_shadow: false, rflags: 2, undefined_rflags: 0, cr0: 0x11, cr3: 0, cr4: 0, efer: 0, gdtr: (at.gdt, (GDT.len()-1) as u16), idtr: (0, 0),
    };
    Ok(Plan { entry, cpu_profile:None, claims, params, command:cmd, image:payload, initrd, image_offset:offset })
}

pub(crate) fn claim(start: u32, length: usize) -> Result<Range<u32>, Error> {
    let size = u32::try_from(length).map_err(|_| Error::PhysicalRange)?;
    let end = start.checked_add(size).ok_or(Error::PhysicalRange)?;
    if size == 0 || !MEM.iter().any(|&(base, len, kind)| kind == 1
        && base <= u64::from(start) && u64::from(end) <= base + len)
    {
        return Err(Error::PhysicalRange);
    }
    Ok(start..end)
}

fn field<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes[at..at + N].try_into().unwrap()
}
fn word(bytes: &[u8], at: usize) -> u32 { u32::from_le_bytes(field(bytes, at)) }
fn put<const N: usize>(bytes: &mut [u8], at: usize, value: [u8; N]) {
    bytes[at..at+N].copy_from_slice(&value);
}

#[cfg(test)]
pub(crate) mod tests;
