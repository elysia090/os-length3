use super::*;
use crate::verifieder::boot;
use boot::tests::{kernel, CMD, INIT};

#[test]
fn exact_owner_cut_and_refund_at_first_outside_byte() {
    let mut image = kernel();
    image[5*512..5*512+3].copy_from_slice(&[0xfc, 0xfa, 0xf4]);
    let mut owner = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    owner.state.rflags |= DF; // Synthetic flags positive; stock starts DF=0.
    let before = owner.state();
    let zero = owner.run(0);
    assert_eq!((zero.stop, zero.retired, zero.kernel_calls), (Stop::Budget, 0, 0));
    assert_eq!(owner.state(), before);
    let one = owner.run(1);
    assert_eq!((one.eip, one.retired, one.total_retired, one.stop, one.kernel_calls),
        (before.eip + 1, 1, 1, Stop::Budget, 1));
    assert_eq!(owner.state(), ProtectedEntry { eip: before.eip+1, rflags: before.rflags & !DF, ..before });
    let two = owner.run(8192);
    assert_eq!((two.eip, two.retired, two.total_retired, two.stop, two.kernel_calls),
        (before.eip + 2, 1, 2, Stop::OutsideOpcode { byte: 0xf4 }, 1));
    assert_eq!(owner.state(), ProtectedEntry { eip: before.eip+2, rflags: before.rflags & !DF, ..before });
    let stuck = owner.run(7);
    assert_eq!((stuck.eip, stuck.retired, stuck.total_retired, stuck.stop, stuck.kernel_calls),
        (before.eip + 2, 0, 2, Stop::OutsideOpcode { byte: 0xf4 }, 0));
    assert_eq!(owner.private_pages(), 0);

    let mut whole = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    whole.state.rflags |= DF;
    let gathered = whole.run(8192);
    assert_eq!(gathered, Cut { retired: 2, used: 2, ..two });
    assert_eq!(whole.state(), owner.state());
}

#[test]
fn mode_privilege_and_post_write_source_authority_stay_separate() {
    assert_eq!(protected::flag_slot(0xfa,0x10,IF), Ok(IF_SLOT));
    assert_eq!(protected::flag_slot(0xfa,0x13,0), Err(Outside::Privilege));
    assert_eq!(protected::flag_slot(0xfa,0x13,3<<12), Ok(IF_SLOT));
    assert_eq!(protected::flag_slot(0xfc,0x13,DF), Ok(DF_SLOT));
    let image = kernel();
    let mut owner = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    let base = owner.state().eip;
    owner.write(base, &[0xfa,0xf4]).unwrap();
    owner.state.rflags |= IF; // Out-of-model interrupt-enabled state.
    let refused = owner.run(5);
    assert_eq!((refused.stop, refused.eip, refused.retired, refused.kernel_calls),
        (Stop::OutsideMode, base, 0, 0));
    owner.state.rflags &= !IF;
    let granted = owner.run(5);
    assert_eq!((granted.stop, granted.eip, granted.retired, granted.kernel_calls),
        (Stop::OutsideOpcode { byte: 0xf4 }, base + 1, 1, 1));
}

#[test]
fn page_frontier_is_funded_and_never_reads_the_next_page() {
    let image = kernel();
    let mut owner = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    let near = owner.state().eip + PAGE - 1;
    owner.state.eip = near;
    owner.write(near,&[0xfc,0xfa,0xf4]).unwrap();
    let prefix = owner.run(3);
    assert_eq!((prefix.stop, prefix.eip, prefix.retired, prefix.kernel_calls),
        (Stop::PageBoundary, near + 1, 1, 1));
    let resumed = owner.run(2);
    assert_eq!((resumed.stop, resumed.eip, resumed.retired, resumed.total_retired, resumed.kernel_calls),
        (Stop::OutsideOpcode { byte: 0xf4 }, near + 2, 1, 2, 1));
}

#[test]
fn lea_uses_byte_locations_not_hint_counts_and_composes_with_flags() {
    let mut image = kernel();
    image[5*512..5*512+9].copy_from_slice(&[0xfc,0xfa,0x8d,0xa6,0xe8,1,0,0,0xf4]);
    for split in 0..=3 {
        let mut owner = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
        let before = owner.state().eip;
        let first = owner.run(split);
        assert_eq!(first.eip, before + [0,1,2,8][split as usize]);
        assert_eq!(first.retired, split);
        let final_cut = owner.run(8192);
        assert_eq!(final_cut.stop, Stop::OutsideOpcode { byte: 0xf4 });
        assert_eq!((final_cut.eip, final_cut.retired, final_cut.total_retired), (before+8, 3-split, 3));
        assert_eq!(owner.state().gpr[4], 0x91e8);
        assert_eq!(owner.state().rflags, 2);
        assert_eq!(owner.private_pages(), 0);
    }
}

#[test]
fn legacy_disp32_absolute_and_sib_share_the_affine_low_view() {
    let mut image=kernel();
    let payload=[0x8d,0x05,0xfe,0xff,0xff,0xff, 0x8d,0x5c,0x86,0x01, 0x8d,0x4b,0x0b, 0xf4];
    image[5*512..5*512+payload.len()].copy_from_slice(&payload);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    // EAX receives the absolute address fffffffe, not current EIP.
    // EBX = ESI+EAX*4+1, ECX = EBX+11, each read in the low view.
    let base=owner.state().eip;
    let result=owner.run(8192);
    assert_eq!((result.eip,result.retired,result.kernel_calls),(base+13,3,1));
    assert_eq!(owner.state().gpr[0], 0xfffffffe);
    assert_eq!(owner.state().gpr[3], 0x8ff9);
    assert_eq!(owner.state().gpr[1], 0x9004);
    assert_eq!(owner.state().rflags,2);
}

#[test]
fn an_incomplete_instruction_is_not_committed_as_a_shorter_cell() {
    let image=kernel();
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let near=owner.state().eip+PAGE-1;
    owner.write(near,&[0x8d,0x40,1]).unwrap();
    owner.state.eip=near;
    let before=owner.state();
    let result=owner.run(1);
    assert_eq!((result.eip,result.retired,result.stop),(near,0,Stop::OutsideInstructionWindow));
    assert_eq!(owner.state(),before);
}

#[test]
fn near_stack_store_is_one_funded_four_byte_observation() {
    let mut image=kernel();
    let body=[0xfc,0xfa,0x8d,0xa6,0xe8,1,0,0,0xe8,0,0,0,0,0x5d];
    image[5*512..5*512+body.len()].copy_from_slice(&body);
    for split in 0..=4 {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        let eip=owner.state().eip;
        let first=owner.run(split);
        assert_eq!(first.eip,eip+[0,1,2,8,13][split as usize]);
        assert_eq!((first.used,first.retired),(split,split));
        if split<4 {
            let mut bytes=[0xff;4];
            owner.read(0x91e4,&mut bytes).unwrap();
            assert_eq!(bytes,[0;4]);
            let rest=owner.run(8192);
            assert_eq!((rest.eip,rest.used,rest.retired,rest.written,rest.kernel_calls,rest.stop),
                (eip+13,4-split,4-split,4,1,Stop::Control));
        }
        let state=owner.state();
        let mut bytes=[0;8];
        owner.read(0x91e4,&mut bytes).unwrap();
        assert_eq!(&bytes[..4],&(eip+13).to_le_bytes());
        assert_eq!(&bytes[4..],&[3,0,0,0]); // E820 count preserved beside the scratch word
        assert_eq!(state.gpr[4],0x91e4);
        assert_eq!(state.rflags,2);
        let pop=owner.run(1);
        assert_eq!((pop.eip,pop.used,pop.retired,pop.total_retired,pop.stop,pop.read),
            (eip+14,1,1,5,Stop::Budget,4));
        assert_eq!(owner.state().gpr[4],0x91e8);
        assert_eq!(owner.state().gpr[5],eip+13);
    }
}

#[test]
fn stack_fault_publishes_the_quiet_prefix_but_not_the_call() {
    let mut image=kernel();
    image[5*512..5*512+6].copy_from_slice(&[0xfc,0xe8,0,0,0,0]);
    for (esp,stop) in [(0xa0002,Stop::Stack(Fault::OutsideRam)),(2,Stop::OutsideStackSegment)] {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gpr[4]=esp;
        owner.state.rflags|=DF;
        owner.write(0x9fffe,&[42,43]).unwrap();
        let before=owner.state();
        let cut=owner.run(8192);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.stop,cut.written,cut.kernel_calls),
            (before.eip+1,2,1,1,stop,0,1));
        assert_eq!(owner.state(),ProtectedEntry { eip: before.eip+1, rflags:2,..before });
        let mut untouched=[0;2];
        owner.read(0x9fffe,&mut untouched).unwrap();
        assert_eq!(untouched,[42,43]);
    }
}

#[test]
fn no_target_fetch_until_the_next_funded_cut() {
    let mut image=kernel();
    let eip=0x01000000u32;
    let target=0xa0000u32; // Not RAM.
    image[5*512]=0xe8;
    image[5*512+1..5*512+5].copy_from_slice(&target.wrapping_sub(eip+5).to_le_bytes());
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[4]=0x40000;
    let cut=owner.run(100);
    assert_eq!((cut.eip,cut.retired,cut.stop,cut.written),(target,1,Stop::Control,4));
    let mut word=[0;4];
    owner.read(0x3fffc,&mut word).unwrap();
    assert_eq!(word,(eip+5).to_le_bytes());
    let next=owner.run(1);
    assert_eq!((next.eip,next.used,next.retired,next.stop),(target,0,0,Stop::Fetch(Fault::OutsideRam)));
}

#[test]
fn pop_and_sub_lea_store_share_the_same_affine_observation_cut() {
    let mut image=kernel();
    let instructions=[0x5d,0x83,0xed,0x0d,0x8d,0x45,0x20,0x89,0x40,0x02,0x8e,0xd8];
    image[5*512..5*512+instructions.len()].copy_from_slice(&instructions);
    for split in 0..=3 {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        let entry=owner.state().eip;
        owner.state.gpr[4]=0x3fffc;
        owner.write(0x3fffc,&0x2400du32.to_le_bytes()).unwrap();
        let pop=owner.run(8192);
        assert_eq!((pop.eip,pop.retired,pop.read,pop.stop),(entry+1,1,4,Stop::Memory));
        assert_eq!((owner.state().gpr[4],owner.state().gpr[5]),(0x40000,0x2400d));
        let partial=owner.run(split);
        assert_eq!((partial.eip,partial.retired,partial.stop),(entry+[1,4,7,10][split as usize],split,Stop::Budget));
        if split<3 {
            assert_eq!(partial.written,0);
            let tail=owner.run(8192);
            assert_eq!((tail.eip,tail.retired,tail.written,tail.kernel_calls,tail.stop),
                (entry+10,3-split,4,1,Stop::Memory));
        } else { assert_eq!(partial.written,4); }
        let final_state=owner.state();
        assert_eq!((final_state.gpr[5],final_state.gpr[0],final_state.rflags),(0x24000,0x24020,6));
        let mut word=[0xff;4];
        owner.read(0x24022,&mut word).unwrap();
        assert_eq!(word,0x24020u32.to_le_bytes());
        let outside=owner.run(1);
        assert_eq!((outside.eip,outside.used,outside.retired,outside.total_retired,outside.stop),
            (entry+10,0,0,4,Stop::OutsideOpcode{byte:0x8e}));
    }
}

#[test]
fn stack_read_alias_and_denial_have_exact_publication() {
    let mut image=kernel();
    image[5*512..5*512+3].copy_from_slice(&[0xfc,0x5c,0xf4]); // CLD; POP ESP
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let initial=owner.state();
    owner.state.gpr[4]=0x3fffe;
    owner.write(0x3fffe,&0x1234ff00u32.to_le_bytes()).unwrap();
    let pop=owner.run(8192);
    assert_eq!((pop.eip,pop.used,pop.retired,pop.read,pop.kernel_calls,pop.stop),
        (initial.eip+2,2,2,4,1,Stop::Memory));
    assert_eq!(owner.state().gpr[4],0x1234ff00);

    let mut denied=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    denied.state.gpr[4]=0x9fffe;
    denied.state.rflags|=DF;
    let cut=denied.run(8192);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.kernel_calls,cut.stop),
        (initial.eip+1,2,1,0,1,Stop::Stack(Fault::OutsideRam)));
    assert_eq!((denied.state().gpr[4],denied.state().rflags),(0x9fffe,2));
    assert_eq!(denied.private_pages(),0);
}

#[test]
fn denied_data_store_preserves_the_projected_prefix_flags() {
    let mut image=kernel();
    let bytes=[0x83,0xed,0x0d,0x8d,0x45,0,0x89,0x40,2,0xf4];
    image[5*512..5*512+bytes.len()].copy_from_slice(&bytes);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let eip=owner.state().eip;
    owner.state.gpr[5]=0xa000du32;
    let cut=owner.run(8192);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.written,cut.kernel_calls,cut.stop),
        (eip+6,3,2,0,1,Stop::Data(Fault::OutsideRam)));
    assert_eq!((owner.state().gpr[5],owner.state().gpr[0],owner.state().rflags),(0xa0000,0xa0000,6));
    assert_eq!(owner.private_pages(),0);
}

#[test]
fn the_same_read_frontier_feeds_an_ordinary_dependent_store() {
    let mut image=kernel();
    // MOV ESI,[ESP+4]; MOV [ESI],EAX; HLT remains outside this profile.
    let bytes=[0x8b,0x74,0x24,0x04,0x89,0x06,0xf4];
    image[5*512..5*512+bytes.len()].copy_from_slice(&bytes);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let eip=owner.state().eip;
    owner.state.gpr[4]=0x3fffc;
    owner.state.gpr[0]=0x9182_7364;
    owner.write(0x40000,&0x50000u32.to_le_bytes()).unwrap();
    let read=owner.run(8192);
    assert_eq!((read.eip,read.retired,read.read,read.written,read.stop),(eip+4,1,4,0,Stop::Memory));
    assert_eq!((owner.state().gpr[4],owner.state().gpr[6]),(0x3fffc,0x50000));
    let mut slot=[0xff;4];
    owner.read(0x50000,&mut slot).unwrap();
    assert_eq!(slot,[0;4]);
    let store=owner.run(8192);
    assert_eq!((store.eip,store.retired,store.read,store.written,store.stop),(eip+6,1,0,4,Stop::Memory));
    owner.read(0x50000,&mut slot).unwrap();
    assert_eq!(slot,0x91827364u32.to_le_bytes());
    assert_eq!(owner.state().rflags,2);
}

#[test]
fn one_descriptor_read_updates_only_its_selected_table_register() {
    let mut image=kernel();
    let code=[0x0f,0x01,0x10, 0x0f,0x01,0x58,0x06, 0x8e,0xd8];
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let eip=owner.state().eip;
    owner.state.gpr[0]=0x3fffe; // The six-byte source straddles two physical pages.
    owner.write(0x3fffe,&[0xff,0xff,0xef,0xbe,0xad,0xde, 0xff,0,0x78,0x56,0x34,0x12]).unwrap();
    let before=owner.state();
    let zero=owner.run(0);
    assert_eq!((zero.used,zero.read,zero.retired),(0,0,0));
    assert_eq!(owner.state(),before);

    // The pointed-to 0xDEADBEEF is not in RAM. LGDT reads its operand,
    // not the descriptor table, and must not update any cached selector.
    let gdt=owner.run(8192);
    let after=ProtectedEntry{ eip:eip+3, gdtr:(0xdeadbeef,0xffff), ..before };
    assert_eq!((gdt.eip,gdt.used,gdt.retired,gdt.stop,gdt.read,gdt.written,gdt.kernel_calls),
        (eip+3,1,1,Stop::System,6,0,1));
    assert_eq!(owner.state(),after);
    let idt=owner.run(1);
    assert_eq!((idt.eip,idt.retired,idt.stop,idt.read,idt.written),(eip+7,1,Stop::Budget,6,0));
    assert_eq!(owner.state(),ProtectedEntry{ eip:eip+7, idtr:(0x12345678,0xff), ..after });

    let next=owner.run(8192);
    assert_eq!((next.eip,next.used,next.retired,next.stop),
        (eip+7,0,0,Stop::OutsideOpcode { byte:0x8e }));
}

#[test]
fn denied_and_nondefault_descriptor_loads_never_publish_a_table() {
    let mut image=kernel();
    let code=[0xfc,0x0f,0x01,0x10];
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[0]=0x9fffd;
    owner.state.rflags|=DF;
    let before=owner.state();
    let cut=owner.run(8192);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.stop,cut.read,cut.written,cut.kernel_calls),
        (before.eip+1,2,1,Stop::Data(Fault::OutsideRam),0,0,1));
    assert_eq!(owner.state(),ProtectedEntry { eip:before.eip+1, rflags:2, ..before });
    assert!(matches!(protected::lower(&[0x0f,0x01,0x10],before.eip,0x13,2),
        Err(Outside::Privilege)));
    assert!(matches!(protected::lower(&[0x66,0x0f,0x01,0x10],before.eip,0x10,2),
        Err(Outside::Opcode(0x66))));
    assert!(matches!(protected::lower(&[0x0f,0x01,0xd0],before.eip,0x10,2),
        Err(Outside::Opcode(0x0f))));
    assert!(crate::compiler::x86::meaning(&[0x0f,0x01,0x10],u64::from(before.eip)).is_err());
}
