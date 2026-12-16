use sods_verifieder::compiler::elf::Image;

pub const ENTRY:u64=0x401000;
pub const SCAN_BYTES:[u8;17]=[
    0x4c,0x8b,0x44,0xc7,0x08, // MOV r8,[rdi+rax*8+8]
    0x48,0x89,0xc2,           // MOV rdx,rax
    0x48,0x83,0xc0,0x01,      // ADD rax,1
    0x4d,0x85,0xc0,           // TEST r8,r8
    0x75,0xef,                // JNE 0
];

pub fn fixture(code:&[u8])->Image {
    let mut b=vec![0;0x1000+code.len()];
    b[..9].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0");
    b[16..18].copy_from_slice(&2u16.to_le_bytes());
    b[18..20].copy_from_slice(&62u16.to_le_bytes());
    b[20..24].copy_from_slice(&1u32.to_le_bytes());
    b[24..32].copy_from_slice(&ENTRY.to_le_bytes());
    b[32..40].copy_from_slice(&64u64.to_le_bytes());
    b[52..54].copy_from_slice(&64u16.to_le_bytes());
    b[54..56].copy_from_slice(&56u16.to_le_bytes());
    b[56..58].copy_from_slice(&2u16.to_le_bytes());
    for (i,(pc,at,n,flags)) in [
        (0x400000u64,0u64,0x200u64,4u32),(ENTRY,0x1000,code.len() as u64,5),
    ].into_iter().enumerate() {
        let start=64+i*56;
        b[start..start+4].copy_from_slice(&1u32.to_le_bytes());
        b[start+4..start+8].copy_from_slice(&flags.to_le_bytes());
        for (o,v) in [(8,at),(16,pc),(32,n),(40,n),(48,4096)] {
            b[start+o..start+o+8].copy_from_slice(&v.to_le_bytes());
        }
    }
    b[0x1000..].copy_from_slice(code);
    Image::parse(b).unwrap()
}
