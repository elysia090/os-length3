use super::*;

pub(crate) const INIT: [u8; 17] = [0xbf; 17];
pub(crate) const CMD: &[u8] = b"console=ttyS0,115200n8 BOOT_DEBUG=3";
const FILE_AT: usize = 5 * 512;
const BODY: usize = 512;
pub(crate) fn kernel() -> Vec<u8> {
    let mut sample = vec![0u8; FILE_AT + BODY + 7];
    put(&mut sample, 0x1fe, [0x55, 0xaa]);
    put(&mut sample, 0x200, [0xeb, 0x6a]);
    put(&mut sample, 0x202, *b"HdrS");
    put(&mut sample, 0x206, 0x020fu16.to_le_bytes());
    sample[0x211] = 1 | (1 << 6);
    put(&mut sample, 0x214, 0x100000u32.to_le_bytes());
    put(&mut sample, 0x1f4, (BODY as u32 / 16).to_le_bytes());
    put(&mut sample, 0x260, 0x4000u32.to_le_bytes());
    put(&mut sample, 0x22c, (RAM_TOP - 1).to_le_bytes());
    put(&mut sample, 0x230, 0x200000u32.to_le_bytes());
    sample[0x234] = 1;
    put(&mut sample, 0x236, 1u16.to_le_bytes());
    put(&mut sample, 0x238, 255u32.to_le_bytes());
    put(&mut sample, 0x248, 32u32.to_le_bytes());
    put(&mut sample, 0x24c, 128u32.to_le_bytes());
    put(&mut sample, 0x250, 0x42424242u64.to_le_bytes());
    put(&mut sample, 0x258, u64::from(BOARD.kernel).to_le_bytes());
    sample[FILE_AT..FILE_AT + BODY].fill(0x91);
    sample[FILE_AT + BODY..].fill(0xaa);
    sample
}

#[test]
fn exact_headers_and_source_authority() {
    let image = kernel();
    let plan = admit(&image, &INIT, CMD).unwrap();
    let entry = plan.entry();
    assert_eq!(plan.image_file_offset(), FILE_AT);
    assert_eq!((entry.eip,entry.gpr[6],entry.gpr[4]), (0x1000000,0x9000,0x40000));
    use crate::compiler::x86::SegmentRegister::{Cs, Ds, Es, Fs, Gs, Ss};
    assert_eq!(entry.segments.get(Cs).unwrap().selector,0x10);
    for data in [Ds,Es,Ss] { assert_eq!(entry.segments.get(data).unwrap().selector,0x18); }
    for null in [Fs,Gs] { assert_eq!(entry.segments.get(null),None); }
    assert_eq!((entry.rflags,entry.ss_shadow), (2,false));
    assert_eq!((entry.cr0,entry.cr3,entry.cr4,entry.efer), (0x11,0,0,0));
    assert_eq!(entry.gdtr, (0x7000,31));
    assert_eq!(entry.idtr, (0,0));

    let [(gdt_at,gdt),(bp_at,bp),(cmd_at,cmd),(code_at,code),(initrd_at,initrd)] = plan.copies();
    assert_eq!((gdt_at,bp_at,cmd_at,code_at,initrd_at),
               (0x7000,0x9000,0x20000,0x1000000,496_107_520));
    assert_eq!(u64::from_le_bytes(field(gdt,16)),0x00cf9b000000ffff);
    assert_eq!(u64::from_le_bytes(field(gdt,24)),0x00cf93000000ffff);
    assert!(gdt[..16].iter().all(|&b| b == 0));
    assert_eq!(bp.len(),4096);
    assert_eq!(bp[0x1e8],3);
    assert_eq!(bp[0x210],0xff);
    assert_eq!(bp[0x211],1);
    assert_eq!(&bp[0x202..0x206],b"HdrS");
    assert_eq!([word(bp,0x214),word(bp,0x218),word(bp,0x21c),word(bp,0x228)],
               [entry.eip,initrd_at,INIT.len() as u32,cmd_at]);
    assert_eq!(u64::from_le_bytes(field(bp,0x250)),0);
    assert_eq!(bp[0x1ef],0); // zero-page copied-header sentinel left clear
    assert_eq!(bp[0x290..0x2d0],[0;0x40]);
    for (i, expected) in MEM.into_iter().enumerate() {
        let pos = 0x2d0 + i * 20;
        assert_eq!((u64::from_le_bytes(field(bp,pos)), u64::from_le_bytes(field(bp,pos+8)),
                    word(bp,pos+16)), expected);
    }
    assert_eq!(cmd,[CMD,&[0]].concat());
    assert_eq!(code,&image[FILE_AT..FILE_AT+BODY]);
    assert_eq!(code.as_ptr(),image[FILE_AT..].as_ptr());
    assert_eq!(initrd,&INIT);
    assert!(std::ptr::eq(initrd.as_ptr(),INIT.as_ptr()));
    assert_eq!(plan.claims()[4],0x1000000..0x1004000);
}

#[test]
fn every_truncated_protected_source_rejects_without_panic() {
    let image = kernel();
    for n in 0..FILE_AT+BODY {
        assert!(admit(&image[..n],&INIT,CMD).is_err(),"accepted {n}");
    }
    assert!(admit(&image[..FILE_AT+BODY],&INIT,CMD).is_ok());
}
#[test]
fn checked_header_mode_alignment_command_and_initrd_boundaries() {
    let sample = kernel();
    for (offset, val, expected) in [
        (0x1fe, 0, Error::Header), (0x201, 0xff, Error::Header), (0x201, 2, Error::Header),
        (0x202, 0, Error::Header), (0x207, 0, Error::Protocol), (0x211, 0, Error::Protocol),
        (0x236, 0, Error::Protocol), (0x234, 2, Error::KernelAddress),
        (0x234, 0, Error::KernelAddress), (0x230, 3, Error::KernelAddress),
        (0x258, 1, Error::KernelAddress), (0x25f, 0xff, Error::KernelAddress),
        (0x1f7, 0xff, Error::SourceRange), (0x261, 0, Error::SourceRange),
        (0x248, 0, Error::SourceRange), (0x24f, 0xff, Error::SourceRange),
        (0x238, 1, Error::CommandLine), (0x22f, 0, Error::InitrdLimit),
    ] {
        let mut image = sample.clone();
        image[offset] = val;
        assert_eq!(admit(&image,&INIT,CMD).err(),Some(expected), "offset {offset:#x}");
    }
    assert_eq!(admit(&sample,&INIT,b"\0").err(),Some(Error::CommandLine));
    assert_eq!(admit(&sample,&INIT,b"").err(),Some(Error::CommandLine));
    assert_eq!(admit(&sample,&[],CMD).err(),Some(Error::PhysicalRange));
    let mut image = sample.clone();
    put(&mut image,0x22c,(BOARD.initrd + INIT.len() as u32 - 1).to_le_bytes());
    assert!(admit(&image,&INIT,CMD).is_ok()); // inclusive max
    put(&mut image,0x22c,(BOARD.initrd + INIT.len() as u32 - 2).to_le_bytes());
    assert_eq!(admit(&image,&INIT,CMD).err(),Some(Error::InitrdLimit));
}
#[test]
fn physical_ownership_is_validated_before_a_plan_exists() {
    let source=kernel();
    for (layout, e) in [
        (Layout{initrd:BOARD.kernel,..BOARD}, Error::Overlap),
        (Layout{params:BOARD.gdt,..BOARD}, Error::Overlap),
        (Layout{stack_bottom:0x9f000, command:0x9f100,..BOARD}, Error::Overlap),
        (Layout{initrd:0xa0000,..BOARD}, Error::PhysicalRange),
        (Layout{initrd:0xfffffff0,..BOARD}, Error::PhysicalRange),
        (Layout{params:0x9001,..BOARD}, Error::PhysicalRange),
    ] {
        assert_eq!(plan(&source,&INIT,CMD,layout).err(),Some(e));
    }
    let near=vec![0xaa;PAGE as usize];
    assert!(plan(&source,&near,CMD,Layout{initrd:RAM_TOP-PAGE,..BOARD}).is_ok());
    let crossing=vec![0xaa;PAGE as usize+1];
    assert_eq!(plan(&source,&crossing,CMD,Layout{initrd:RAM_TOP-PAGE,..BOARD}).err(),
               Some(Error::PhysicalRange));
}

#[test]
fn fixed_load_and_preferred_address_have_one_claim() {
    let mut image = kernel();
    image[0x234] = 0;
    put(&mut image,0x214,BOARD.kernel.to_le_bytes());
    assert!(admit(&image,&INIT,CMD).is_ok());
    put(&mut image,0x258,u64::from(BOARD.kernel-0x200000).to_le_bytes());
    assert_eq!(admit(&image,&INIT,CMD).err(),Some(Error::KernelAddress));
    image[0x234] = 1;
    assert!(admit(&image,&INIT,CMD).is_ok());
}
