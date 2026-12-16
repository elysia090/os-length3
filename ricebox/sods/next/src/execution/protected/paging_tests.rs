use super::*;
use boot::{PageError, PageLevel, tests::{CMD, INIT, kernel}};

const ROOT:u32=0x18000;
const DIRECTORY_PTR:u32=0x19000;
const DIRECTORY:u32=0x1a000;
const TABLE:u32=0x1b000;
const PHYSICAL:u32=0x600000;
const START:u32=0x1000000;
const PROGRAM:&[u8]=&[
    0xb8,0x20,0,0,0,0x0f,0x22,0xe0,  // EAX=PAE; MOV CR4,EAX
    0xb8,0,0x80,1,0,0x0f,0x22,0xd8,  // EAX=ROOT; MOV CR3,EAX
    0xb9,0x80,0,0,0xc0,               // ECX=IA32_EFER
    0xb8,0,1,0,0,0x0f,0x30,          // EAX=LME; WRMSR
    0xb8,0x33,0,5,0x80,0x0f,0x22,0xc0,// EAX=PE|PG|other; MOV CR0,EAX
    0xf4,                             // This physical byte must not be fetched.
];
const OFFSET:u32=36;
const PDE:u32=DIRECTORY+8*((START>>21)&511);

fn setup()->Vec<u8> {
    let mut image=kernel();
    image[5*512..5*512+PROGRAM.len()].copy_from_slice(PROGRAM);
    image
}
fn attach(image:&[u8])->ProtectedOwner<'_> {
    ProtectedOwner::attach(boot::admit(image,&INIT,CMD).unwrap())
}
fn get(owner:&ProtectedOwner<'_>,at:u32)->u64 {
    let mut word=[0;8];
    owner.read(at,&mut word).unwrap();
    u64::from_le_bytes(word)
}
fn set(owner:&mut ProtectedOwner<'_>,at:u32,word:u64) {
    owner.write(at,&word.to_le_bytes()).unwrap();
}
fn activate(owner:&mut ProtectedOwner<'_>,budget:u32) {
    let first=owner.state();
    let mut remaining=9;
    for _ in 0..10 {
        let cut=owner.run(budget);
        remaining-=cut.retired;
        if remaining==0 {
            assert_eq!(cut.eip,START+OFFSET);
            assert!(matches!(cut.stop,Stop::ModeTransition|Stop::Budget));
            let active=owner.state();
            assert_eq!((active.cr0,active.cr3,active.cr4,active.efer),(0x80050033,ROOT,0x20,0x500));
            assert_eq!((active.segments,active.gdtr,active.gpr[4]),(first.segments,first.gdtr,first.gpr[4]));
            return;
        }
        assert!(matches!(cut.stop,Stop::Budget|Stop::System));
    }
    panic!("activation did not retire");
}
fn map(owner:&mut ProtectedOwner<'_>,huge:bool) -> Vec<(u32,u64)> {
    let mut entries=vec![(ROOT,u64::from(DIRECTORY_PTR)|7),(DIRECTORY_PTR,u64::from(DIRECTORY)|7)];
    if huge {
        entries.push((PDE,u64::from(PHYSICAL)|0x183));
    } else {
        entries.push((PDE,u64::from(TABLE)|7));
        entries.push((TABLE,u64::from(PHYSICAL)|3));
    }
    for &(at,value) in &entries { set(owner,at,value); }
    entries
}

#[test]
fn nonidentity_compatibility_fetch_proves_both_leaf_sizes_and_never_runs_flat_retf() {
    for huge in [false,true] {
        for budget in [1,2,8192] {
            let image=setup();
            let mut owner=attach(&image);
            let entries=map(&mut owner,huge);
            owner.write(PHYSICAL+OFFSET,&[0xbb,0x45,0x23,0x01,0,0xcb]).unwrap();
            let before=owner.private_pages();
            activate(&mut owner,budget);
            let activated=owner.state();
            assert_eq!(owner.run(0).kernel_calls,0);
            for &(at,value) in &entries { assert_eq!(get(&owner,at),value); }

            let cut=owner.run(8192);
            assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.read,cut.written,cut.stop),
                (START+OFFSET+5,1,1,1,0,0,Stop::OutsideCompatibilityEffect {byte:0xcb}));
            let mut expected=ProtectedEntry {eip:cut.eip,..activated};
            expected.gpr[3]=0x12345;
            assert_eq!(owner.state(),expected);
            for &(at,value) in &entries { assert_eq!(get(&owner,at),value|0x20); }
            let again=owner.run(1);
            assert_eq!((again.eip,again.retired,again.kernel_calls,again.stop),(cut.eip,0,0,cut.stop));
            assert_eq!(owner.state(),expected);
            assert_eq!(owner.private_pages(),before);
        }
    }
}

#[test]
fn malformed_or_aliasing_translation_is_a_stop_not_a_flat_fetch() {
    for (at,value,error) in [
        (ROOT,0,PageError::NotPresent {level:PageLevel::Pml4,address:u64::from(ROOT)}),
        (ROOT,0xa0007,PageError::TableRam {level:PageLevel::Pdpt,address:0xa0000}),
        (PDE,0x602183,PageError::OutsideBits {level:PageLevel::Pd,bits:0x2000}),
        (PDE,0x8000_0000_0060_0183,PageError::OutsideBits {level:PageLevel::Pd,bits:1<<63}),
        (PDE,0x20000183,PageError::TargetRam(0x20000000)),
        (TABLE,u64::from(ROOT)|3,PageError::FetchAliasesTable(ROOT)),
        (DIRECTORY_PTR,0x20000081,PageError::OutsideBits {level:PageLevel::Pdpt,bits:0x80}),
    ] {
        let image=setup();
        let mut owner=attach(&image);
        let baseline=map(&mut owner,at!=TABLE);
        set(&mut owner,at,value);
        activate(&mut owner,8192);
        let state=owner.state();
        let cut=owner.run(1);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.stop),
            (START+OFFSET,0,0,0,Stop::PageWalk(error)));
        assert_eq!(owner.state(),state);
        for (slot,old) in baseline { assert_eq!(get(&owner,slot),if slot==at {value} else {old}); }
    }
}

#[test]
fn the_first_paged_window_never_reads_the_following_one() {
    let image=setup();
    let mut owner=attach(&image);
    map(&mut owner,false);
    owner.write(PHYSICAL+PAGE-2,&[0x90,0x90]).unwrap();
    activate(&mut owner,8192);
    owner.state.eip=START+PAGE-2; // No branch or far transfer modeled by this fixture.
    let cut=owner.run(16);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.stop),(START+PAGE,2,2,Stop::PageBoundary));
    assert_eq!(get(&owner,TABLE),u64::from(PHYSICAL)|0x23);
    assert_eq!(get(&owner,TABLE+8),0);
    let next=owner.run(1);
    assert_eq!((next.eip,next.used,next.retired,next.kernel_calls,next.stop),
        (START+PAGE,0,0,0,Stop::PageWalk(PageError::NotPresent{
            level:PageLevel::Pt,address:u64::from(TABLE)+8,
        })));
}
