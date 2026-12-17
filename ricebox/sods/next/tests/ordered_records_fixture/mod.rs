use sods_verifieder::compiler::elf::Image;

pub const LO:u64=0x401000;
pub const HEAD:u64=LO+4;
pub const TABLE:u64=0x404000;
pub const CODE:[u8;47]=[
    0x48,0x83,0xe8,0x18,
    0x48,0x85,0xc0,0x74,0x26,0x4c,0x89,0xd6,0x48,0x29,0xc6,
    0x48,0x8b,0x4e,0x08,0x81,0xe1,0xff,0xff,0xff,0x7f,0x48,0x83,0xf9,0x08,
    0x75,0xe1,0x4c,0x8b,0x5e,0x10,0x48,0x8b,0x0e,0x49,0x01,0xd3,
    0x4c,0x89,0x1c,0x11,0xeb,0xd1,
];

pub fn image(wire:&[u8],init:&[(u64,u64)])->Image {
    let mut elf=vec![0;0x3000];
    let mut set=|at:usize,b:&[u8]|elf[at..at+b.len()].copy_from_slice(b);
    set(0,b"\x7fELF\x02\x01\x01\0\0");
    set(16,&2u16.to_le_bytes());set(18,&62u16.to_le_bytes());set(20,&1u32.to_le_bytes());
    set(24,&HEAD.to_le_bytes());set(32,&64u64.to_le_bytes());
    set(52,&64u16.to_le_bytes());set(54,&56u16.to_le_bytes());set(56,&3u16.to_le_bytes());
    for (i,(va,file,size,p)) in [
        (0x400000u64,0,0x200,4u32),(LO,0x1000,wire.len() as u64,5),(TABLE,0x2000,0x1000,4),
    ].into_iter().enumerate() {
        let at=64+i*56;set(at,&1u32.to_le_bytes());set(at+4,&p.to_le_bytes());
        for (k,v) in [(8,file),(16,va),(32,size),(40,size),(48,4096)] {
            set(at+k,&v.to_le_bytes());
        }
    }
    set(0x1000,wire);
    for &(addr,value) in init {set(0x2000+(addr-TABLE) as usize,&value.to_le_bytes());}
    Image::parse(elf).unwrap()
}
