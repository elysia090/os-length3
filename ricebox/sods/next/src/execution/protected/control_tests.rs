use super::*;
use boot::{ControlError, PageError, PageLevel, Paging, tests::{CMD, INIT, kernel}};

fn source(code:&[u8])->Vec<u8> {
    let mut image=kernel();
    image[5*512..5*512+code.len()].copy_from_slice(code);
    image
}

#[test]
fn unpaged_setup_and_activation_have_exact_state_at_every_split() {
    // Synthetic handoff, same raw system encodings as the stock byte stream.
    let image=source(&[
        0x0f,0x20,0xe0,                   // MOV EAX,CR4
        0x83,0xc8,0x20,                   // OR EAX,PAE
        0x0f,0x22,0xe0,                   // MOV CR4,EAX
        0xb8,0x00,0x80,0x01,0x00,         // MOV EAX,0x18000
        0x0f,0x22,0xd8,                   // MOV CR3,EAX
        0x0f,0x20,0xdb,                   // MOV EBX,CR3
        0xb9,0x80,0x00,0x00,0xc0,         // MOV ECX,IA32_EFER
        0x0f,0x32,                        // RDMSR
        0xb8,0x00,0x01,0x00,0x00,         // MOV EAX,LME (no BTS in this fixture)
        0x0f,0x30,                        // WRMSR
        0x0f,0x32,                        // RDMSR
        0xb8,0x23,0x00,0x05,0x00,         // MOV EAX,0x50023 (no ET)
        0x0f,0x22,0xc0,                   // MOV CR0,EAX
        0x0f,0x20,0xc7,                   // MOV EDI,CR0
        0xb8,0x33,0x00,0x05,0x80,         // MOV EAX,0x80050033
        0x0f,0x22,0xc0,                   // MOV CR0,EAX: activate four-level paging
        0xcb,
    ]);
    let attach=|| ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let mut single=attach();
    let base=single.state().eip;
    let mut states=vec![single.state()];
    for offset in [3,6,9,14,17,20,25,27,32,34,36,41,44,47,52] {
        let cut=single.run(1);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.stop),(base+offset,1,1,1,Stop::Budget));
        assert_eq!((cut.read,cut.written),(0,0));
        states.push(single.state());
    }
    assert_eq!(states[1].gpr[0],0);
    assert_eq!(states[3].cr4,0x20);
    assert_eq!(states[5].cr3,0x18000);
    assert_eq!(states[6].gpr[3],0x18000);
    assert_eq!((states[8].gpr[0],states[8].gpr[2]),(0,0));
    assert_eq!((states[10].efer,states[11].gpr[0],states[11].gpr[2]),(0x100,0x100,0));
    assert_eq!(states[13].cr0,0x50033);
    assert_eq!(states[14].gpr[7],0x50033);
    assert_eq!((states[15].gpr[0],states[15].efer),(0x80050033,0x100));

    let activate=single.run(1);
    assert_eq!((activate.eip,activate.retired,activate.stop),(base+55,1,Stop::Budget));
    states.push(single.state());
    assert_eq!((states[16].cr0,states[16].efer),(0x80050033,0x500));

    let denied=Stop::PageWalk(PageError::NotPresent {level:PageLevel::Pml4,address:0x18000});
    for first in 0..=16 {
        let mut owner=attach();
        let mut retired=0;
        let mut calls=0;
        let mut refused=false;
        let mut inputs=[first,8192].into_iter();
        for _ in 0..20 {
            let cut=owner.run(inputs.next().unwrap_or(8192));
            retired+=cut.retired;
            calls+=cut.kernel_calls;
            assert_eq!((cut.total_retired,cut.read,cut.written),(u64::from(retired),0,0));
            assert_eq!(owner.state(),states[retired as usize]);
            assert_eq!(owner.private_pages(),0);
            if cut.stop==denied {
                assert_eq!((cut.eip,cut.used,cut.total_retired),(base+55,0,16));
                assert_eq!((owner.state().cr0,owner.state().efer),(0x80050033,0x500));
                assert!(calls<=11,"only the funded cuts bind transfers");
                if first==0 { assert_eq!(calls,10); }
                refused=true;
                let retry=owner.run(1);
                assert_eq!((retry.retired,retry.stop,retry.eip),(0,denied,base+55));
                break;
            }
            assert!(matches!(cut.stop,Stop::Budget|Stop::System|Stop::AlgebraBoundary|Stop::ModeTransition));
        }
        assert!(refused);
        assert_eq!(retired,16);
    }
}

#[test]
fn control_moves_use_every_gpr_and_no_modrm_memory_operand() {
    for (field,word) in [(0,0x50033),(3,0xfffff000),(4,0x20)] {
        for direction in [0x20,0x22] {
            for mode in 0..4 {
                for gpr in 0..8 {
                    let code=[0x0f,direction,(mode<<6)|(field<<3)|gpr as u8,0xf4];
                    let image=source(&code);
                    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
                    let set=|state:&mut ProtectedEntry| match field {
                        0=>state.cr0=word,3=>state.cr3=word,4=>state.cr4=word,_=>unreachable!(),
                    };
                    if direction==0x20 { set(&mut owner.state); }
                    else { owner.state.gpr[gpr]=word; }
                    owner.state.rflags|=0x8d5;
                    owner.state.ss_shadow=true;
                    let before=owner.state();
                    let zero=owner.run(0);
                    assert_eq!((zero.stop,zero.kernel_calls,owner.state()),(Stop::Budget,0,before));
                    let cut=owner.run(64);
                    assert_eq!((cut.used,cut.retired,cut.eip,cut.read,cut.written,cut.kernel_calls,cut.stop),
                        (1,1,before.eip+3,0,0,1,Stop::System));
                    let mut expected=ProtectedEntry {eip:before.eip+3,ss_shadow:false,..before};
                    if direction==0x20 { expected.gpr[gpr]=word; }
                    else { set(&mut expected); }
                    assert_eq!(owner.state(),expected);
                    assert_eq!(owner.private_pages(),0);
                    if field==3 { assert_eq!(owner.read(word,&mut [0]),Err(Fault::OutsideRam)); }
                }
            }
        }
    }
}

#[test]
fn paging_request_discriminates_all_modes_and_only_four_level_activates() {
    for (pae,lme,result) in [(0,0,Some(Paging::Legacy32)),(0x20,0,Some(Paging::Pae)),
        (0x20,0x100,Some(Paging::Ia32e4)),(0,0x100,None)]
    {
        let image=source(&[0xb8,0x33,0x00,0x05,0x80,0x0f,0x22,0xc0,0xf4]);
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.cr4=pae;
        owner.state.efer=lme;
        owner.state.cr3=0x28000;
        let before=owner.state();
        let cut=owner.run(8192);
        let mut expected=ProtectedEntry {eip:before.eip+5,..before};
        expected.gpr[0]=0x80050033;
        let (taken,stop)=if result==Some(Paging::Ia32e4) {
            expected.eip+=3;
            expected.cr0=0x80050033;
            expected.efer|=0x400;
            (2,Stop::ModeTransition)
        } else {
            let err=result.map_or(ControlError::LongModeNeedsPae,|mode|
                ControlError::PagingNotInstalled {mode,root:0x28000});
            (1,Stop::ControlState(err))
        };
        assert_eq!((cut.eip,cut.retired,cut.used,cut.kernel_calls,cut.read,cut.written,cut.stop),
            (expected.eip,taken,2,1,0,0,stop));
        assert_eq!(owner.state(),expected);
        assert_eq!(owner.private_pages(),0);
    }
}

#[test]
fn a_denied_control_request_preserves_the_whole_unretired_observation() {
    let efer=0xc0000080;
    for (bytes,eax,ecx,edx,error) in [
        (&[0x0f,0x22,0xc0][..],0x80000000,0,0,ControlError::ProtectionDisabled),
        (&[0x0f,0x22,0xc0][..],0x40000011,0,0,ControlError::Cr0Bits(0x40000000)),
        (&[0x0f,0x22,0xd8][..],0x12345008,0,0,ControlError::Cr3Bits(8)),
        (&[0x0f,0x22,0xe0][..],0x1020,0,0,ControlError::Cr4Bits(0x1000)),
        (&[0x0f,0x30][..],0x500,efer,0,ControlError::EferBits(0x400)),
        (&[0x0f,0x30][..],0x100,efer,1,ControlError::EferBits(1<<32)),
        (&[0x0f,0x30][..],0x100,0x10,0,ControlError::MsrIndex(0x10)),
        (&[0x0f,0x32][..],0x76543210,0x10,0x12345678,ControlError::MsrIndex(0x10)),
    ] {
        let image=source(bytes);
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gpr[..3].copy_from_slice(&[eax,ecx,edx]);
        owner.state.ss_shadow=true;
        owner.state.rflags|=0x8d5;
        let before=owner.state();
        assert_eq!(owner.run(0).kernel_calls,0);
        let denied=owner.run(1);
        assert_eq!((denied.eip,denied.used,denied.retired,denied.kernel_calls,denied.stop),
            (before.eip,1,0,1,Stop::ControlState(error)));
        assert_eq!(owner.state(),before);
        assert_eq!(owner.private_pages(),0);
    }
}

#[test]
fn lme_can_be_set_and_cleared_with_pae_off() {
    let image=source(&[
        0x0f,0x30,0xba,0xef,0xbe,0xad,0xde,0x0f,0x32, // RDMSR replaces all of EDX
        0x31,0xc0,0x0f,0x30,0x0f,0x32,0xf4,
    ]);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[..3].copy_from_slice(&[0x100,0xc0000080,0]);
    for (eax, efer) in [(0x100,0x100),(0x100,0x100),(0,0),(0,0)] {
        let cut=owner.run(8192);
        let s=owner.state();
        assert_eq!(cut.stop,Stop::System);
        assert_eq!((s.gpr[0],s.gpr[1],s.gpr[2],s.cr4,s.efer),(eax,0xc0000080,0,0,efer));
    }
    assert_eq!(owner.run(8192).stop,Stop::OutsideOpcode {byte:0xf4});
}

#[test]
fn raw_control_bytes_do_not_grant_privilege_or_paged_identity() {
    use crate::compiler::x86::{self,protected::Outside};
    for bytes in [&[0x0f,0x20,0xe0][..],&[0x0f,0x22,0xe0][..],&[0x0f,0x30][..],&[0x0f,0x32][..]] {
        assert!(matches!(x86::protected::decode(bytes,0x01000000,0x13,0,x86::protected::Layout::Narrow),Err(Outside::Privilege)));
        assert!(x86::meaning(bytes,0x01000000).is_err());
    }
    for bytes in [&[0xf0,0x0f,0x20,0xe0][..],&[0x66,0x0f,0x22,0xe0][..],
        &[0x0f,0x20,0xd0][..],&[0x0f,0x20,0xe8][..]]
    {
        assert!(matches!(x86::protected::decode(bytes,0x01000000,0x10,0,x86::protected::Layout::Narrow),Err(Outside::Opcode(_))));
    }
    let image=source(&[0x0f,0x20,0xc0]);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.cr0|=0x80000000; // impossible through the current checked interface
    let before=owner.state();
    let cut=owner.run(1);
    assert_eq!((cut.stop,cut.kernel_calls,cut.retired,owner.state()),(Stop::OutsideMode,0,0,before));
}
