use sods_verifieder::compiler::elf::Image;

const LO:u64=0x401000;
const LATER:u64=0x70003000;
pub const BYTES:[u8;29]=[
    0x48,0x83,0xc2,0x10,0x48,0x8b,0x0a,0x48,0x85,0xc9,0x74,0x11,
    0x48,0x83,0xf9,0x1f,0x77,0xee,0x4c,0x8b,0x4a,0x08,0x4c,0x89,
    0x4c,0xcc,0x88,0xeb,0xe3,
];

pub fn fixture(bytes:&[u8])->Image {fixture_at(bytes,LATER)}

pub fn fixture_at(bytes:&[u8],record_address:u64)->Image {
    let mut input=vec![0;0x2040];
    input[..9].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0");
    input[16..18].copy_from_slice(&2u16.to_le_bytes());
    input[18..20].copy_from_slice(&62u16.to_le_bytes());
    input[20..24].copy_from_slice(&1u32.to_le_bytes());
    input[24..32].copy_from_slice(&LO.to_le_bytes());
    input[32..40].copy_from_slice(&64u64.to_le_bytes());
    input[52..54].copy_from_slice(&64u16.to_le_bytes());
    input[54..56].copy_from_slice(&56u16.to_le_bytes());
    input[56..58].copy_from_slice(&3u16.to_le_bytes());
    for (i,(pc,at,n,flags)) in [
        (0x400000u64,0u64,0x200u64,4u32),(LO,0x1000,bytes.len() as u64,5),(record_address,0x2000,64,4),
    ].into_iter().enumerate() {
        let start=64+i*56;
        input[start..start+4].copy_from_slice(&1u32.to_le_bytes());
        input[start+4..start+8].copy_from_slice(&flags.to_le_bytes());
        for (o,v) in [(8,at),(16,pc),(32,n),(40,n),(48,4096)] {
            input[start+o..start+o+8].copy_from_slice(&v.to_le_bytes());
        }
    }
    input[0x1000..0x1000+bytes.len()].copy_from_slice(bytes);
    input[0x2000..0x2008].copy_from_slice(&1u64.to_le_bytes());
    input[0x2008..0x2010].copy_from_slice(&0xab08e9u64.to_le_bytes());
    Image::parse(input).unwrap()
}
