use sods_verifieder::compiler::elf::Image;

pub const CODE:[u8;18]=[
    0x48,0x8b,0x54,0x24,0xb0, // [RSP-80] -> RDX
    0x48,0x8b,0x4c,0x24,0xa8, // [RSP-88] -> RCX
    0x48,0x8b,0x44,0x24,0xa0, // [RSP-96] -> RAX
    0x48,0x85,0xd2,           // TEST RDX,RDX
];

pub fn fixture(wire:&[u8])->Image {
    let mut b=vec![0;0x1000+wire.len()];
    b[..9].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0");
    b[16..18].copy_from_slice(&2u16.to_le_bytes());
    b[18..20].copy_from_slice(&62u16.to_le_bytes());
    b[20..24].copy_from_slice(&1u32.to_le_bytes());
    b[24..32].copy_from_slice(&0x401000u64.to_le_bytes());
    b[32..40].copy_from_slice(&64u64.to_le_bytes());
    b[52..54].copy_from_slice(&64u16.to_le_bytes());
    b[54..56].copy_from_slice(&56u16.to_le_bytes());
    b[56..58].copy_from_slice(&2u16.to_le_bytes());
    for (i,(pc,off,size,f)) in [(0x400000u64,0u64,0x200u64,4u32),(0x401000,0x1000,wire.len() as u64,5)]
        .into_iter().enumerate() {
        let at=64+i*56;
        b[at..at+4].copy_from_slice(&1u32.to_le_bytes());
        b[at+4..at+8].copy_from_slice(&f.to_le_bytes());
        for (p,v) in [(8,off),(16,pc),(32,size),(40,size),(48,4096)] {
            b[at+p..at+p+8].copy_from_slice(&v.to_le_bytes());
        }
    }
    b[0x1000..].copy_from_slice(wire);
    Image::parse(b).unwrap()
}
