//! Normalize the two Linux image formats into one physical layout. Nothing
//! here executes a guest instruction or gives the CPU a precomputed result.
use super::{COMMAND, Engine, GDT, LoadError, MIB, PARAMS, Ram, memory::Space};
use crate::mem::PAGE;
use LoadError::{Command, Header, Layout};

/// Physical bytes above usable RAM. The guest chooses the filesystem and
/// driver. No host path or block service survives the initial placement.
pub enum MemoryImage<'a> {
    Reserved(&'a [u8]),
    Persistent(&'a [u8]),
    /// Read-only image and private batch I/O in distinct reserved ranges.
    Batch(&'a [u8]),
}

struct Kernel<'a> {
    entry: usize,
    end: usize,
    initrd_top: usize,
    setup: Option<&'a [u8]>,
    segments: Vec<(usize, &'a [u8])>,
}

impl<'a> Kernel<'a> {
    fn bzimage(image: &'a [u8], command: &[u8]) -> Result<Self, LoadError> {
        if image.len() < 0x268
            || &image[0x202..0x206] != b"HdrS"
            || image[0x1fe..0x200] != [0x55, 0xaa]
            || u16::from_le_bytes([image[0x206], image[0x207]]) < 0x20c
            || image[0x211] & 1 == 0
            || image[0x234] == 0
            || image[0x236] & 1 == 0
        {
            return Err(Header);
        }
        let field = |i: usize| u32::from_le_bytes(image[i..i + 4].try_into().unwrap()) as usize;
        let offset = (if image[0x1f1] == 0 { 4 } else { image[0x1f1] as usize } + 1) * 512;
        let size = field(0x1f4).checked_mul(16).ok_or(Header)?;
        let header_end = 0x202 + image[0x201] as usize;
        if size == 0
            || header_end < 0x264
            || header_end > offset
            || offset > image.len()
            || size > image.len() - offset
        {
            return Err(Header);
        }
        if command.len() > field(0x238) {
            return Err(Command);
        }
        let align = field(0x230);
        let entry = field(0x258);
        let workspace = field(0x260);
        if field(0x25c) != 0 || !align.is_power_of_two() || entry % align != 0 || entry < MIB || workspace < size {
            return Err(Layout);
        }
        Ok(Self {
            entry,
            end: entry.checked_add(workspace).ok_or(Layout)?,
            initrd_top: field(0x22c).saturating_add(1),
            setup: Some(&image[0x1f1..header_end]),
            segments: vec![(entry, &image[offset..offset + size])],
        })
    }

    // x86-64 vmlinux uses a physical entry and high virtual link addresses.
    // PT_LOAD defines every byte, including zero-filled tails in fresh RAM.
    fn elf(image: &'a [u8], command: &[u8]) -> Result<Self, LoadError> {
        if command.len() >= 2048 {
            return Err(Command);
        }
        let hdr = image.get(..64).ok_or(Header)?;
        let elf = crate::system::linux::elf::Header::parse(hdr, image.len() as u64, None).map_err(|_| Header)?;
        if hdr[16..18] != [2, 0] {
            return Err(Header);
        }
        let num = |b: &[u8], i| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        let entry = usize::try_from(num(hdr, 24)).map_err(|_| Layout)?;
        let mut executable = false;
        let mut segments = Vec::new();
        let mut end = MIB;
        for ph in image[elf.ph_offset as usize..].chunks_exact(56).take(elf.count) {
            match u32::from_le_bytes(ph[..4].try_into().unwrap()) {
                1 => {}
                2 | 3 => return Err(Header), // no dynamic linking or interpreter
                _ => continue,
            }
            let field = |i| usize::try_from(num(ph, i)).map_err(|_| Layout);
            let offset = field(8)?;
            let base = field(24)?;
            let file = field(32)?;
            let size = field(40)?;
            let align = num(ph, 48);
            if file > size
                || base < end
                || (align > 1 && (!align.is_power_of_two() || (num(ph, 16) ^ num(ph, 8)) & (align - 1) != 0))
            {
                return Err(Layout);
            }
            end = base.checked_add(size).ok_or(Layout)?;
            let bytes = image
                .get(offset..offset.checked_add(file).ok_or(Header)?)
                .ok_or(Header)?;
            executable |= ph[4] & 1 != 0 && (base..base + file).contains(&entry);
            segments.push((base, bytes));
        }
        if !executable {
            return Err(Header);
        }
        Ok(Self {
            entry,
            end,
            initrd_top: usize::MAX,
            setup: None,
            segments,
        })
    }
}

fn identity_map(data: &mut Space, bytes: usize) {
    data.cr[0] = 0x8000_0011;
    data.cr[3] = 0x1000;
    data.cr[4] = 1 << 5; // PAE
    data.efer = (1 << 8) | (1 << 10); // LME, LMA
    data.put(0x1000, &0x2003u64.to_le_bytes());
    data.put(0x2000, &0x3003u64.to_le_bytes());
    for i in 0..bytes.div_ceil(2 * MIB) {
        data.put(0x3000 + 8 * i, &(0x83 | (i as u64) << 21).to_le_bytes());
    }
}

impl Engine {
    pub fn linux(image: &[u8], initrd: &[u8], command: &[u8], bytes: usize) -> Result<Self, LoadError> {
        Self::linux_boot(image, initrd, command, bytes, None, None)
    }

    /// Linux boot protocol 2.12+ protected entry, or a fixed ELF64 kernel
    /// at startup_64. Both use the same CPU, E820 map and boot parameters.
    pub fn linux_boot(
        image: &[u8],
        initrd: &[u8],
        command: &[u8],
        bytes: usize,
        memory: Option<MemoryImage<'_>>,
        seed: Option<&[u8; 32]>,
    ) -> Result<Self, LoadError> {
        if command.contains(&0) || command.len() >= 0xa0000 - COMMAND {
            return Err(Command);
        }
        let batch = matches!(memory, Some(MemoryImage::Batch(_)));
        let (extra, kind) = match memory {
            None => (&[][..], 0u32),
            Some(MemoryImage::Reserved(data)) => (data, 2),
            Some(MemoryImage::Persistent(data)) => (data, 12),
            Some(MemoryImage::Batch(data)) => (data, 2),
        };
        let total = bytes.checked_add(extra.len()).ok_or(Layout)?;
        if bytes < 2 * MIB
            || total > 1024 * MIB
            || bytes % PAGE != 0
            || extra.len() % PAGE != 0
            || (kind != 0 && extra.is_empty())
        {
            return Err(Layout);
        }
        let k = if image.starts_with(b"\x7fELF") {
            Kernel::elf(image, command)?
        } else {
            Kernel::bzimage(image, command)?
        };
        let top = bytes.min(k.initrd_top);
        let rd = if initrd.is_empty() {
            bytes
        } else {
            top.checked_sub(initrd.len()).ok_or(Layout)? & !(PAGE - 1)
        };
        if rd < k.end {
            return Err(Layout);
        }

        let ram = Ram::new(total + if batch { 4 * PAGE } else { 0 });
        let long = k.setup.is_none();
        {
            let mut data = ram.0.borrow_mut();
            if let Some(setup) = k.setup {
                data.put(PARAMS + 0x1f1, setup);
            } else {
                identity_map(&mut data, total);
                data.put(PARAMS + 0x1fe, &[0x55, 0xaa]);
                data.put(PARAMS + 0x202, b"HdrS");
                data.put(PARAMS + 0x206, &0x20fu16.to_le_bytes());
                data.put(PARAMS + 0x236, &1u16.to_le_bytes());
            }
            let code = if long {
                0x00af9b000000ffffu64
            } else {
                0x00cf9b000000ffffu64
            };
            data.put(GDT + 16, &code.to_le_bytes());
            data.put(GDT + 24, &0x00cf93000000ffffu64.to_le_bytes());
            data.put(PARAMS + 0x210, &[0xff, 1]);
            for (p, v) in [
                (0x208, 0),
                (0x214, k.entry),
                (0x218, if initrd.is_empty() { 0 } else { rd }),
                (0x21c, initrd.len()),
                (0x224, 0),
                (0x228, COMMAND),
            ] {
                data.put(PARAMS + p, &(v as u32).to_le_bytes());
            }
            for p in [0x240, 0x250] {
                data.put(PARAMS + p, &[0; 8]);
            }
            if let Some(seed) = seed {
                // setup_data node, between the GDT and the zero page.
                // The link is zero in new RAM. Linux consumes and clears it.
                const SETUP: usize = 0x8000;
                const SETUP_RNG_SEED: u32 = 9;
                data.put(PARAMS + 0x250, &(SETUP as u64).to_le_bytes());
                data.put(SETUP + 8, &SETUP_RNG_SEED.to_le_bytes());
                data.put(SETUP + 12, &(seed.len() as u32).to_le_bytes());
                data.put(SETUP + 16, seed);
            }
            let ranges = [
                (0, 0xa0000, 1u32),
                (0xa0000, 0x60000, 2),
                (MIB, bytes - MIB, 1),
                (if batch { super::ROOT } else { bytes }, extra.len(), kind),
                (super::IO, 4 * PAGE, 2),
            ];
            let ranges = &ranges[..3 + usize::from(kind != 0) + usize::from(batch)];
            data.put(PARAMS + 0x1e8, &[ranges.len() as u8]);
            for (i, (base, n, kind)) in ranges.iter().copied().enumerate() {
                let p = PARAMS + 0x2d0 + i * 20;
                data.put(p, &(base as u64).to_le_bytes());
                data.put(p + 8, &(n as u64).to_le_bytes());
                data.put(p + 16, &kind.to_le_bytes());
            }
            data.put(COMMAND, command);
            for (at, segment) in k.segments {
                data.put(at, segment);
            }
            data.put(rd, initrd);
            data.put(bytes, extra);
            if batch {
                data.batch = Some((bytes, extra.len()));
                data.put(total, b"SODS");
                data.put(total + 4, &1u32.to_le_bytes());
                data.put(total + 12, &(extra.len() as u32).to_le_bytes());
            }
        }
        let mut machine = Self::boot_entry(ram, k.entry as u64, long);
        if batch {
            machine.board_mut().unwrap().batch = Some(super::batch::Phase::Boot);
        }
        Ok(machine)
    }
}
