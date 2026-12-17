#[path="../x86_owner_fixture/mod.rs"]
mod elf;
pub use elf::fixture;

pub const PC:u64=0x401000;
pub const CODE:[u8;19]=[
    0x48,0x85,0xd2,      // TEST RDX,RDX
    0x74,0x17,           // JE exhausted
    0x83,0x38,0x02,      // CMP dword [RAX],2
    0x74,0x09,           // JE found
    0x48,0x83,0xea,0x01, // SUB RDX,1
    0x48,0x01,0xc8,      // ADD RAX,RCX
    0xeb,0xed,           // JMP head
];
