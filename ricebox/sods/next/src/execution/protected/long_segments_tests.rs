use super::*;
use crate::compiler::x86::SegmentRegister::{self,Ds,Es,Fs,Gs,Ss};
use boot::DescriptorError;

const STOCK_LONG:&[u8]=&[
    0xfc,0xfa,0x31,0xc0, // CLD; CLI; XOR EAX,EAX
    0x8e,0xd8,0x8e,0xc0,0x8e,0xd0,0x8e,0xe0,0x8e,0xe8, // MOV DS/ES/SS/FS/GS,AX
    0x48,0x8d,0x2d,0xeb,0xfd,0xff,0xff, // LEA RBP,[RIP-0x215]
    0x8b,0x86,0x30,0x02,0,0, // MOV EAX,DWORD PTR [RSI+0x230]
];

#[test]
fn stock_long_entry_in_a_synthetic_owner_reaches_the_first_paged_operand() {
    // These are exact stock entry bytes in independent synthetic RAM after
    // a checked RETF. The signed kernel does not actually reach this entry.
    let image=setup();
    let make=||{
        let mut owner=into_long(&image,TARGET,STOCK_LONG);
        // Null loads do not access even the first GDT entry.
        owner.state.gdtr=(0xffff_fffe,0);
        set(&mut owner,pte(GDTR_LINEAR),0);
        owner
    };
    let mut single=make();
    let mut states=vec![(single.state(),single.long_registers().unwrap())];
    let sizes=[1,1,2,2,2,2,2,2,7];
    for (i,size) in sizes.into_iter().enumerate() {
        let (flags,undef)=if i<2 {(0x883,0)} else {(0x046,16)};
        let before=single.state();
        let one=single.run(1);
        let after=single.state();
        assert_eq!((one.eip,one.used,one.retired,one.flags,one.undefined_rflags,one.ss_shadow,one.stop),
            (before.eip+size,1,1,flags,undef,i==5,Stop::Budget));
        assert_eq!((one.read,one.written),(0,0));
        if let Some(&register)=i.checked_sub(3).and_then(|n|[Ds,Es,Ss,Fs,Gs].get(n)) {
            assert_eq!(after.segments.selector(register),Some(0));
            assert_eq!(after.segments.get(register),None);
        }
        states.push((after,single.long_registers().unwrap()));
    }
    assert_eq!(states[0].1[0].low_bits,32);
    assert_eq!(states[3].1[0],KnownWord {low_bits:64,value:0});
    assert_eq!(states[9].1[5],KnownWord {low_bits:64,value:u64::from(START)});
    for i in 1..16 {if i!=5 {assert_eq!(states[9].1[i],states[0].1[i]);}}
    assert_eq!(states[9].0.eip,0x01000215);
    assert!(!states[9].0.ss_shadow);
    let boundary=single.run(1);
    assert_eq!((boundary.eip,boundary.retired,boundary.total_retired,boundary.stop),
        (0x01000215,0,20,Stop::OutsideLongProjection {byte:0x8b}));
    println!("synthetic Long64: 9 retired; next {:08x}, {:?}",boundary.eip,boundary.stop);
    for first in 0..=12 {
        let mut owner=make();
        let cut=owner.run(first);
        assert_eq!((cut.used,cut.retired),(first.min(4),first.min(4)));
        let mut index=cut.retired as usize;
        assert_eq!((owner.state(),owner.long_registers().unwrap()),states[index]);
        // Each observable segment load exits its own cut. No hidden scalar
        // engine is asked to finish the instructions beyond the budget.
        loop {
            let cut=owner.run(8192);
            index+=cut.retired as usize;
            assert_eq!((owner.state(),owner.long_registers().unwrap()),states[index]);
            assert_eq!((cut.read,cut.written),(0,0));
            if cut.stop!=Stop::System {
                assert_eq!((cut.eip,cut.total_retired,cut.stop),
                    (0x01000215,20,Stop::OutsideLongProjection {byte:0x8b}));
                break;
            }
        }
        assert_eq!(index,9);
        assert_eq!(get(&owner,pte(GDTR_LINEAR)),0);
    }
}

fn mov_segment(register:SegmentRegister)->u8 {0xc0|((register.index() as u8)<<3)}

#[test]
fn four_null_selectors_keep_their_visible_rpl_and_ss_requires_cpl_match() {
    let image=setup();
    for register in [Ds,Es,Ss,Fs,Gs] {
        for rpl in 0..=3 {
            let code=[0x66,0xb8,rpl,0,0x8e,mov_segment(register),0x0f,0xa2];
            let mut owner=into_long(&image,TARGET,&code);
            let before=owner.state();
            let cut=owner.run(8192);
            if register==Ss && rpl!=0 {
                assert_eq!((cut.eip,cut.used,cut.retired,cut.ss_shadow,cut.stop),
                    (TARGET+4,2,1,false,Stop::Descriptor(DescriptorError::NullStackPrivilege {cpl:0,rpl})));
                assert_eq!(owner.state().segments,before.segments);
            } else {
                let s=owner.state();
                assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.ss_shadow,cut.stop),
                    (TARGET+6,2,2,0,0,register==Ss,Stop::System));
                assert_eq!(s.segments.selector(register),Some(u16::from(rpl)));
                assert_eq!(s.segments.get(register),None);
                for other in [Ds,Es,Ss,Fs,Gs].into_iter().filter(|&r|r!=register) {
                    assert_eq!(s.segments.selector(other),before.segments.selector(other));
                    assert_eq!(s.segments.get(other),before.segments.get(other));
                }
            }
            assert_eq!(cut.flags,before.rflags);
        }
    }
}

#[test]
fn the_selector_projection_requires_sixteen_known_bits_not_sixty_four() {
    let image=setup();
    // R8W is entirely unknown on entry. A zero representative cannot clear DS.
    let mut owner=into_long(&image,TARGET,&[0x41,0x8e,0xd8]);
    let before=(owner.state(),owner.long_registers());
    let denied=owner.run(1);
    assert_eq!((denied.eip,denied.used,denied.retired,denied.kernel_calls,denied.stop),
        (TARGET,0,0,0,Stop::OutsideLongProjection {byte:0x41}));
    assert_eq!((owner.state(),owner.long_registers()),before);

    let mut owner=into_long(&image,TARGET,&[0x66,0x41,0xb8,0x03,0x00,0x41,0x8e,0xd8]);
    let cut=owner.run(2);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.stop),(TARGET+8,2,2,1,Stop::Budget));
    assert_eq!(owner.state().segments.selector(Ds),Some(3));
    assert_eq!(owner.long_registers().unwrap()[8],KnownWord {low_bits:16,value:3});
}

const GDT_LINEAR:u32=0x8000;
const GDT2:u32=0xb00000;
const DATA:u16=0x18;
const SLOT:u32=GDT2+DATA as u32;
const DATA_DESC:[u8;8]=[0xff,0xff,0,0,0,0x92,0xcf,0];

fn reload_fs(owner:&mut ProtectedOwner<'_>,a:bool,w:bool,wp:bool) {
    owner.state.gdtr=(GDT_LINEAR,0x1f);
    if !wp {owner.state.cr0&=!(1<<16);}
    set(owner,pte(GDT_LINEAR),u64::from(GDT2)|1|if w {2} else {0});
    let mut desc=DATA_DESC;
    desc[5]|=u8::from(a);
    owner.write(SLOT,&desc).unwrap();
    set(owner,SLOT-8,0xf17a56b88c20419d);
    set(owner,SLOT+8,0xb13ef5a486731290);
}

#[test]
fn nonnull_descriptor_reload_uses_paged_gdt_and_only_writes_when_accessed_bit_was_clear() {
    let image=setup();
    for (a,w,wp) in [(false,true,true),(true,false,true),(false,false,false)] {
        let mut owner=into_long(&image,TARGET,&[0x66,0xb8,0x18,0,0x8e,0xe0,0x31,0xc0,0x8e,0xe0,0x64,0x8b,0x00]);
        reload_fs(&mut owner,a,w,wp);
        assert_eq!(owner.state().segments.selector(Fs),None);
        assert_eq!(get(&owner,GDT_LINEAR+u32::from(DATA)),0); // Not identity mapped.
        let before_pages=owner.private_pages();
        let zero=owner.run(0);
        assert_eq!((zero.eip,zero.retired,zero.kernel_calls),(TARGET,0,0));
        assert_eq!(get(&owner,pte(GDT_LINEAR))&0x60,0);
        assert_eq!(owner.run(1).stop,Stop::Budget); // AX only; no GDT access.
        assert_eq!(get(&owner,pte(GDT_LINEAR))&0x60,0);
        let read=owner.run(1);
        assert_eq!((read.eip,read.used,read.retired,read.read,read.written,read.stop),
            (TARGET+6,1,1,8,if a {0} else {8},Stop::Budget));
        let fs=owner.state().segments.get(Fs).unwrap();
        assert_eq!((fs.selector,fs.access,fs.base,fs.limit),(DATA,0x93,0,u32::MAX));
        assert_eq!(get(&owner,pte(GDT_LINEAR))&0x60,if a {0x20} else {0x60});
        assert_eq!(get(&owner,SLOT),u64::from_le_bytes(DATA_DESC)|(1<<40));
        assert_eq!(get(&owner,SLOT-8),0xf17a56b88c20419d);
        assert_eq!(get(&owner,SLOT+8),0xb13ef5a486731290);
        assert_eq!(owner.private_pages(),before_pages);

        // The null load replaces the visible selector, but does not turn
        // the previous known descriptor into a new known FS.base.
        set(&mut owner,pte(GDT_LINEAR),0);
        let null=owner.run(8192);
        assert_eq!((null.eip,null.retired,null.read,null.written,null.stop),(TARGET+10,2,0,0,Stop::System));
        assert_eq!((owner.state().segments.selector(Fs),owner.state().segments.get(Fs)),(Some(0),None));
        // Shared decode recognizes the FS prefix, but this owner has
        // no hidden-base authority and cannot issue the data read.
        let stop=owner.run(1);
        assert_eq!((stop.eip,stop.retired,stop.read,stop.written,stop.stop),
            (TARGET+10,0,0,0,Stop::OutsideLongEffect {byte:0x64}));
    }
}

#[test]
fn failed_nonnull_reload_commits_only_quiet_prefix_not_descriptor_or_walk_marks() {
    use PagedDescriptorError::{Descriptor,Read,UnalignedSlot,Write};
    use PagedOperandError::{Map,WritesCode};
    let image=setup();
    for case in 0..5 {
        let mut owner=into_long(&image,TARGET,&[0x66,0xb8,0x18,0,0x8e,0xe0]);
        reload_fs(&mut owner,false,case!=0,true);
        let entry=pte(GDT_LINEAR);
        let slot=GDT_LINEAR+u32::from(DATA);
        let linear=u64::from(slot);
        let reason=match case {
            0=>Write(Map {address:linear,reason:PageError::WriteDenied {level:PageLevel::Pt}}),
            1=>{
                set(&mut owner,entry,0);
                Read(Map {address:linear,reason:PageError::NotPresent {level:PageLevel::Pt,address:u64::from(entry)}})
            }
            2=>{
                owner.state.gdtr.0+=1;
                UnalignedSlot(slot+1)
            }
            3=>{
                owner.write(SLOT+5,&[0x12]).unwrap(); // not present
                Descriptor(DescriptorError::Profile)
            }
            4=>{
                set(&mut owner,entry,u64::from(PHYSICAL)|3);
                owner.write(PHYSICAL+u32::from(DATA),&DATA_DESC).unwrap();
                Write(WritesCode(PHYSICAL))
            }
            _=>unreachable!(),
        };
        let before=owner.state();
        let memory=[entry,SLOT-8,SLOT,SLOT+8,PHYSICAL+u32::from(DATA)];
        let saved=memory.map(|a|get(&owner,a));
        let cut=owner.run(8192);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.stop),
            (TARGET+4,2,1,0,0,Stop::LongDescriptor(reason)));
        assert_eq!(owner.state().segments,before.segments);
        assert_eq!(owner.state().gpr[0]&0xffff,u32::from(DATA));
        assert_eq!(memory.map(|a|get(&owner,a)),saved);
        assert_eq!(owner.run(1).stop,cut.stop);
    }
}

#[test]
fn unsupported_nested_shadow_and_compatibility_never_publish_a_long_null() {
    let image=setup();
    let mut owner=into_long(&image,TARGET,&[0x31,0xc0,0x8e,0xd0,0x8e,0xd0]);
    let first=owner.run(8192);
    assert_eq!((first.eip,first.retired,first.ss_shadow,first.stop),(TARGET+4,2,true,Stop::System));
    let before=owner.state();
    let next=owner.run(8192);
    assert_eq!((next.eip,next.used,next.retired,next.ss_shadow,next.stop),
        (TARGET+4,1,0,true,Stop::OutsideInterruptShadow));
    assert_eq!(owner.state(),before);

    let mut owner=attach(&image);
    map(&mut owner,false);
    owner.write(PHYSICAL+OFFSET,&[0x8e,0xd0]).unwrap();
    activate(&mut owner,8192);
    let before=owner.state();
    let next=owner.run(8192);
    assert_eq!((next.eip,next.used,next.retired,next.stop),
        (before.eip,0,0,Stop::OutsideCompatibilityEffect {byte:0x8e}));
    assert_eq!(owner.state(),before);
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
fn native_userspace_ds_es_match_all_four_exact_visible_selectors() {
    for selector in 0u16..=3 {
        let (ds,es,before,after):(u64,u64,u64,u64);
        // Valid Linux user-mode null DS/ES loads; neither TLS segment nor
        // segment cache internals are accessed. Restore the visible values.
        unsafe { std::arch::asm!(
            "mov cx, ds", "mov dx, es",
            "pushfq", "pop r8",
            "mov ds, ax", "mov es, ax",
            "mov r10d, ds", "mov r11d, es",
            "pushfq", "pop r9",
            "mov ds, cx", "mov es, dx",
            in("ax") selector, lateout("rcx") _, lateout("rdx") _,
            lateout("r8") before, lateout("r9") after, lateout("r10") ds, lateout("r11") es,
        ); }
        assert_eq!((ds,es,before),(u64::from(selector),u64::from(selector),after));
    }
}
