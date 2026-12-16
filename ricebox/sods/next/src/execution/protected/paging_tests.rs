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
fn nonidentity_compatibility_fetch_never_reads_a_flat_return_frame() {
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
            let stop=Stop::PagedReturn(PagedReturnError::Map {access:ReturnAccess::Stack,address:0x40000,
                reason:PageError::NotPresent {level:PageLevel::Pd,address:u64::from(DIRECTORY)},
            });
            assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.read,cut.written,cut.stop),
                (START+OFFSET+5,2,1,1,0,0,stop));
            let mut expected=ProtectedEntry {eip:cut.eip,..activated};
            expected.gpr[3]=0x12345;
            assert_eq!(owner.state(),expected);
            for &(at,value) in &entries { assert_eq!(get(&owner,at),value|0x20); }
            let again=owner.run(1);
            assert_eq!((again.eip,again.retired,again.kernel_calls,again.stop),(cut.eip,0,1,cut.stop));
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

const LOW_TABLE:u32=0x1c000;
const STACK_LINEAR:u32=0x40000;
const STACK1:u32=0x800000;
const STACK2:u32=0x900000;
const GDTR_LINEAR:u32=0x7000;
const GDT_PHYSICAL:u32=0xa00000;
const SELECTOR:u16=0x10;
const DESCRIPTOR:[u8;8]=[0xff,0xff,0,0,0,0x9a,0xaf,0];
const TARGET:u32=0x1000200;

fn pte(linear:u32)->u32 { LOW_TABLE+8*((linear>>12)&511) }

fn bind_far(owner:&mut ProtectedOwner<'_>,offset:u32,accessed:bool,writable:bool)->u32 {
    let stack=STACK_LINEAR+offset;
    map(owner,false);
    set(owner,DIRECTORY,u64::from(LOW_TABLE)|7);
    set(owner,pte(STACK_LINEAR),u64::from(STACK1)|3);
    set(owner,pte(STACK_LINEAR+PAGE),u64::from(STACK2)|3);
    set(owner,pte(GDTR_LINEAR),u64::from(GDT_PHYSICAL)|if writable {3} else {1});
    let mut program=vec![0xbc]; // compatibility MOV ESP,imm32
    program.extend_from_slice(&stack.to_le_bytes());
    program.push(0xcb);
    owner.write(PHYSICAL+OFFSET,&program).unwrap();
    let mut frame=Vec::from(TARGET.to_le_bytes());
    frame.extend_from_slice(&SELECTOR.to_le_bytes());
    frame.extend_from_slice(&[0x77,0xa3]); // Ignored high half of the second slot.
    let left=(PAGE-offset).min(8) as usize;
    owner.write(STACK1+offset,&frame[..left]).unwrap();
    if left<8 {owner.write(STACK2,&frame[left..]).unwrap();}
    let mut descriptor=DESCRIPTOR;
    descriptor[5]|=u8::from(accessed);
    owner.write(GDT_PHYSICAL+u32::from(SELECTOR),&descriptor).unwrap();
    set(owner,GDT_PHYSICAL+8,0x1122334455667788);
    set(owner,GDT_PHYSICAL+24,0x8877665544332211);
    stack
}

#[test]
fn paged_far_switch_preserves_the_owner_and_does_not_fetch_the_64bit_target() {
    use crate::compiler::x86::SegmentRegister::Cs;
    for (offset,footprint) in [(0xff8,1),(0xffc,2),(0xffe,2)] {
        for (a,w,wp) in [(false,true,true),(true,false,true),(false,false,false)] {
            for prefix in [0,1,8192] {
                let mut image=setup();
                if !wp {image[5*512+31]&=!1;} // CR0.WP is bit 16 of MOV EAX,imm32.
                let mut owner=attach(&image);
                let stack=bind_far(&mut owner,offset,a,w);
                let old=owner.state().segments.get(Cs).unwrap();
                // The fixture represents the old cached ring0 CS selector.
                owner.state.segments.loaded(Cs,boot::Segment {selector:8,..old});
                if wp {activate(&mut owner,8192);}
                else {
                    for _ in 0..4 { assert!(matches!(owner.run(8192).stop,Stop::System|Stop::ModeTransition)); }
                    assert_eq!(owner.state().cr0,0x80040033);
                }
                let before=owner.state();
                let cut=owner.run(prefix);
                let taken=if prefix==8192 {cut} else {owner.run(8192)};
                assert_eq!((taken.eip,taken.used,taken.retired,taken.read,taken.written,taken.stop),
                    (TARGET,if prefix==1 {1} else {2},if prefix==1 {1} else {2},16,
                     if a {0} else {8},Stop::ModeTransition));
                assert_eq!(taken.total_retired,11);
                let s=owner.state();
                let cs=s.segments.get(Cs).unwrap();
                assert_eq!((cs.selector,cs.flags&0x60,cs.access),(SELECTOR,0x20,0x9b));
                let mut expected=ProtectedEntry {eip:TARGET,..before};
                expected.gpr[4]=stack+8;
                expected.segments.loaded(Cs,cs);
                assert_eq!(s,expected);
                let mut actual=[0;8];
                owner.read(GDT_PHYSICAL+u32::from(SELECTOR),&mut actual).unwrap();
                let mut descriptor=DESCRIPTOR;
                descriptor[5]=0x9b;
                assert_eq!(actual,descriptor);
                assert_eq!(get(&owner,pte(GDTR_LINEAR)) & 0x60,if a {0x20} else {0x60});
                assert_eq!(get(&owner,pte(STACK_LINEAR))&0x60,0x20);
                assert_eq!(get(&owner,pte(STACK_LINEAR+PAGE))&0x60,if footprint==2 {0x20} else {0});
                assert_eq!(get(&owner,DIRECTORY)&0x60,0x20);
                assert_eq!(get(&owner,GDT_PHYSICAL+8),0x1122334455667788);
                assert_eq!(get(&owner,GDT_PHYSICAL+24),0x8877665544332211);
                // The mapping exists, but there is no 64-bit execution.
                let next=owner.run(8192);
                assert_eq!((next.eip,next.used,next.retired,next.kernel_calls,next.stop),
                    (TARGET,0,0,0,Stop::OutsideOpcode {byte:0}));
                assert_eq!(owner.state(),s);
            }
        }
    }
}

#[test]
fn denied_far_effect_publishes_no_frame_descriptor_or_data_paging_marks() {
    use boot::DescriptorError;
    let image=setup();
    for case in 0..9 {
        let mut owner=attach(&image);
        let stack=bind_far(&mut owner,if case==3 {0xffa} else {0xffc},false,true);
        activate(&mut owner,8192);
        let err=match case {
            0|1=>{
                let address=if case==0 {stack} else {STACK_LINEAR+PAGE};
                let at=pte(address);
                set(&mut owner,at,0);
                PagedReturnError::Map {access:ReturnAccess::Stack,address,reason:PageError::NotPresent {
                    level:PageLevel::Pt,address:u64::from(at),
                }}
            }
            2=>{
                let at=pte(GDTR_LINEAR);
                set(&mut owner,at,0);
                PagedReturnError::Map {access:ReturnAccess::Descriptor,address:GDTR_LINEAR+16,
                    reason:PageError::NotPresent {level:PageLevel::Pt,address:u64::from(at)}}
            }
            3=>PagedReturnError::SelectorPaddingPage(stack),
            4=>{
                let (base,_)=owner.state.gdtr;
                owner.state.gdtr=(base,22);
                PagedReturnError::Descriptor(DescriptorError::Limit)
            }
            5=>{
                let (base,limit)=owner.state.gdtr;
                owner.state.gdtr=(base+1,limit);
                PagedReturnError::UnalignedGdtSlot(GDTR_LINEAR+17)
            }
            6=>{
                owner.write(GDT_PHYSICAL+22,&[0xef]).unwrap(); // L=1,D=1
                PagedReturnError::Descriptor(DescriptorError::Profile)
            }
            7|8=>{
                let (at,level)=if case==7 {(pte(GDTR_LINEAR),PageLevel::Pt)} else {(DIRECTORY,PageLevel::Pd)};
                let before=get(&owner,at);
                set(&mut owner,at,before&!2);
                PagedReturnError::Map {access:ReturnAccess::AccessedBit,address:GDTR_LINEAR+16,
                    reason:PageError::WriteDenied {level}}
            }
            _=>unreachable!(),
        };
        let points=[DIRECTORY,pte(STACK_LINEAR),pte(STACK_LINEAR+PAGE),pte(GDTR_LINEAR),GDT_PHYSICAL+16];
        let before=points.map(|at|get(&owner,at));
        let mut expected=owner.state();
        assert_eq!(owner.run(0).kernel_calls,0);
        let cut=owner.run(8192);
        expected.eip+=5;
        expected.gpr[4]=stack;
        assert_eq!((owner.state(),cut.used,cut.retired,cut.read,cut.written,cut.stop),
            (expected,2,1,0,0,Stop::PagedReturn(err)),"case {case}");
        assert_eq!(points.map(|at|get(&owner,at)),before,"data walk marks escaped in case {case}");
        assert_eq!(get(&owner,TABLE)&0x60,0x20); // already authorized code fetch
    }
}

#[test]
fn high_compatibility_stack_uses_the_old_low_word_and_wraps_esp_without_target_fetch() {
    let image=setup();
    let mut owner=attach(&image);
    bind_far(&mut owner,0xff8,false,true);
    let high_stack=0xfffffff8u32;
    let target=0x80203456u32;
    let pd=0x1d000u32;
    let pt=0x1e000u32;
    set(&mut owner,DIRECTORY_PTR+3*8,u64::from(pd)|7);
    set(&mut owner,pd+511*8,u64::from(pt)|7);
    set(&mut owner,pt+511*8,u64::from(STACK1)|3);
    owner.write(PHYSICAL+OFFSET+1,&high_stack.to_le_bytes()).unwrap();
    owner.write(STACK1+0xff8,&target.to_le_bytes()).unwrap();
    activate(&mut owner,8192);
    let ret=owner.run(8192);
    assert_eq!((ret.eip,ret.retired,ret.stop,owner.state().gpr[4]),(target,2,Stop::ModeTransition,0));
    assert_eq!(get(&owner,DIRECTORY_PTR+2*8),0); // the target has no translation
    assert_eq!(owner.run(1).stop,Stop::PageWalk(PageError::NotPresent{
        level:PageLevel::Pdpt,address:u64::from(DIRECTORY_PTR)+2*8,
    }));
    assert_eq!(get(&owner,pt+511*8)&0x60,0x20);
}

#[test]
fn staged_aliases_are_named_before_any_data_mark_or_descriptor_write() {
    for cross in [false,true] {
        let image=setup();
        let mut owner=attach(&image);
        let stack=bind_far(&mut owner,0xff8,false,true);
        let (desc,err)=if cross {
            // The new descriptor walk would use the sampled stack page
            // as a table. Do not reorder its writes past the stack read.
            owner.state.gdtr.0=0x201000;
            set(&mut owner,DIRECTORY+8,u64::from(STACK1)|7);
            set(&mut owner,STACK1+8,u64::from(GDT_PHYSICAL)|3);
            (GDT_PHYSICAL+16,PagedReturnError::AliasesTable(STACK1))
        } else {
            set(&mut owner,pte(GDTR_LINEAR),u64::from(PHYSICAL)|3);
            owner.write(PHYSICAL+16,&DESCRIPTOR).unwrap();
            (PHYSICAL+16,PagedReturnError::WritesCode(PHYSICAL))
        };
        activate(&mut owner,8192);
        let mut prior=owner.state();
        prior.eip+=5;
        prior.gpr[4]=stack;
        let ret=owner.run(8192);
        assert_eq!((ret.used,ret.retired,ret.stop),(2,1,Stop::PagedReturn(err)));
        assert_eq!(owner.state(),prior);
        assert_eq!(get(&owner,pte(STACK_LINEAR))&0x60,0);
        assert_eq!(get(&owner,desc),u64::from_le_bytes(DESCRIPTOR));
    }
}

#[test]
fn stock_shaped_return_joins_stack_and_gdt_marks_on_one_real_two_mib_leaf() {
    use crate::compiler::x86::SegmentRegister::Cs;
    let image=setup();
    let mut owner=attach(&image);
    let stack=0x01b9aff8u32;
    let gdtr=0x01b95010u32;
    let old=owner.state().segments.get(Cs).unwrap();
    owner.state.segments.loaded(Cs,boot::Segment {selector:8,..old});
    owner.state.gdtr=(gdtr,0x2f);
    map(&mut owner,true);
    let leaf=DIRECTORY+8*((gdtr>>21)&511);
    let phys=0x800000u32;
    let relocate=|linear| phys | (linear&0x1fffff);
    set(&mut owner,leaf,u64::from(phys)|0x183);
    let mut code=vec![0xbc];
    code.extend_from_slice(&stack.to_le_bytes());
    code.push(0xcb);
    owner.write(PHYSICAL+OFFSET,&code).unwrap();
    let frame=0x00000010_01000200u64;
    set(&mut owner,relocate(stack),frame);
    owner.write(relocate(gdtr+16),&DESCRIPTOR).unwrap();
    assert_eq!(get(&owner,gdtr+16),0); // unpaged same-valued memory is not the GDT
    activate(&mut owner,8192);
    let ret=owner.run(8192);
    assert_eq!((ret.eip,ret.total_retired,ret.read,ret.written,ret.stop),(TARGET,11,16,8,Stop::ModeTransition));
    let state=owner.state();
    assert_eq!(state.gpr[4],stack+8);
    assert_eq!(state.segments.get(Cs).unwrap().flags&0x60,0x20);
    assert_eq!(get(&owner,relocate(stack)),frame);
    assert_eq!(get(&owner,leaf),u64::from(phys)|0x1e3); // only this leaf is dirty
    assert_eq!(get(&owner,PDE),u64::from(PHYSICAL)|0x1a3);
    assert_eq!(get(&owner,relocate(gdtr+16)),u64::from_le_bytes(DESCRIPTOR)|(1<<40));
    assert_eq!(owner.run(1).stop,Stop::OutsideOpcode {byte:0});
}

fn into_long<'a>(image:&'a [u8],at:u32,bytes:&[u8])->ProtectedOwner<'a> {
    let mut owner=attach(image);
    bind_far(&mut owner,0xff8,false,true);
    owner.write(STACK1+0xff8,&at.to_le_bytes()).unwrap();
    owner.write(PHYSICAL+(at-START),bytes).unwrap();
    owner.state.rflags|=0xc81; // Synthetic DF/OF/SF/CF; IF already masked.
    activate(&mut owner,8192);
    let ret=owner.run(8192);
    assert_eq!((ret.eip,ret.retired,ret.stop),(at,2,Stop::ModeTransition));
    owner
}

#[test]
fn first_stock_shaped_long_quiet_bytes_match_each_funded_cut_and_then_stop() {
    // Bytes at the unaltered stock image's normal long entry, copied into
    // independent nonidentity *synthetic* RAM. The stock run is not resumed.
    let image=setup();
    let code=[0xfc,0xfa,0x31,0xc0,0x8e,0xd8];
    let make=||into_long(&image,TARGET,&code);
    let mut single=make();
    let mut states=vec![(single.state(),single.long_registers().unwrap())];
    for (size,flags,undef) in [(1,0x883,0),(1,0x883,0),(2,0x046,0x10)] {
        let before=single.state();
        let one=single.run(1);
        states.push((single.state(),single.long_registers().unwrap()));
        assert_eq!((one.eip,one.used,one.retired,one.flags,one.undefined_rflags,one.stop),
            (before.eip+size,1,1,flags,undef,Stop::Budget));
    }
    assert_eq!(states[0].1[0].low_bits,32);
    assert_eq!(states[3].1[0],KnownWord {low_bits:64,value:0});
    for i in 1..16 { assert_eq!(states[3].1[i],states[0].1[i]); }
    for first in 0..=4 {
        let mut owner=make();
        let cut=owner.run(first);
        let index=cut.retired as usize;
        assert_eq!((owner.state(),owner.long_registers().unwrap()),states[index]);
        let full=owner.run(8192);
        assert_eq!((full.eip,full.total_retired,full.read,full.written,full.stop),
            (TARGET+4,14,0,0,Stop::OutsideLongEffect {byte:0x8e}));
        assert_eq!((owner.state(),owner.long_registers().unwrap()),states[3]);
    }
}

#[test]
fn long_projection_exposes_real_rex_lanes_and_not_unknown_high_bits() {
    let image=setup();
    let code=[
        0x89,0xc3,                 // MOV EBX,EAX defines all RBX
        0x49,0x89,0xd8,            // MOV R8,RBX
        0x66,0x41,0xb9,0x63,0x24,  // MOV R9W,0x2463 defines 16 bits
        0x4d,0x89,0xca,            // MOV R10,R9 requires unknown high bits
    ];
    let mut owner=into_long(&image,TARGET,&code);
    let initial=owner.long_registers().unwrap();
    assert_eq!(initial[0],KnownWord {low_bits:32,value:0x80050033});
    assert_eq!(initial[8],KnownWord {low_bits:0,value:0});
    let cut=owner.run(8192);
    assert_eq!((cut.eip,cut.retired,cut.kernel_calls,cut.stop),
        (TARGET+10,3,1,Stop::OutsideLongProjection {byte:0x4d}));
    let regs=owner.long_registers().unwrap();
    assert_eq!(regs[3],KnownWord {low_bits:64,value:0x80050033});
    assert_eq!(regs[8],regs[3]);
    assert_eq!(regs[9],KnownWord {low_bits:16,value:0x2463});
    assert_eq!(regs[10],initial[10]);
    assert_eq!(regs[0],initial[0]);
}

#[test]
fn a_qword_flag_observation_cannot_read_unbound_upper_bits() {
    let image=setup();
    let mut owner=into_long(&image,TARGET,&[0x48,0x85,0xc0]); // TEST RAX,RAX
    let before=owner.state();
    let regs=owner.long_registers();
    let cut=owner.run(8192);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.stop),
        (before.eip,0,0,0,Stop::OutsideLongProjection {byte:0x48}));
    assert_eq!((owner.state(),owner.long_registers()),(before,regs));
}

#[test]
fn long_window_never_borrows_the_next_mapping_for_lookahead() {
    let image=setup();
    let at=START+PAGE-1;
    for (first,retired,reason) in [(0x90,1,Stop::PageBoundary),(0x31,0,Stop::OutsideInstructionWindow)] {
        let mut owner=into_long(&image,at,&[first]);
        let next_pte=TABLE+8;
        let physical=0xb00000u32;
        set(&mut owner,next_pte,u64::from(physical)|3);
        owner.write(physical,&[0xc0]).unwrap();
        let next=owner.run(8192);
        assert_eq!((next.eip,next.retired,next.stop),(at+retired,retired,reason));
        assert_eq!(get(&owner,next_pte),u64::from(physical)|3);
    }
}

#[test]
fn known_qword_flags_distinguish_a_high_sign_and_dword_redefines_the_whole_register() {
    let image=setup();
    let code=[
        0x48,0xb8,0,0,0,0,0,0,0,0x80, // MOV RAX,0x8000000000000000
        0x48,0x85,0xc0,                 // TEST RAX,RAX
        0xb8,0xff,0xff,0xff,0xff,       // MOV EAX,0xffffffff
        0x8e,0xd8,
    ];
    let mut owner=into_long(&image,TARGET,&code);
    let sign=owner.run(2);
    assert_eq!((sign.eip,sign.retired,sign.flags,sign.undefined_rflags),
        (TARGET+13,2,0x486,0x10));
    assert_eq!(owner.long_registers().unwrap()[0],KnownWord {low_bits:64,value:1<<63});
    assert_eq!(owner.state().gpr[0],0);
    let dword=owner.run(8192);
    assert_eq!((dword.eip,dword.retired,dword.flags,dword.stop),
        (TARGET+18,1,0x486,Stop::OutsideLongEffect {byte:0x8e}));
    assert_eq!(owner.long_registers().unwrap()[0],KnownWord {low_bits:64,value:0xffffffff});
}
