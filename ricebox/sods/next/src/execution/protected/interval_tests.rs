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
    assert_eq!(protected::flag_slot(crate::compiler::x86::ClearedFlag::Interrupt,0x10,IF), Ok(IF_SLOT));
    assert_eq!(protected::flag_slot(crate::compiler::x86::ClearedFlag::Interrupt,0x13,0), Err(Outside::Privilege));
    assert_eq!(protected::flag_slot(crate::compiler::x86::ClearedFlag::Interrupt,0x13,3<<12), Ok(IF_SLOT));
    assert_eq!(protected::flag_slot(crate::compiler::x86::ClearedFlag::Direction,0x13,DF), Ok(DF_SLOT));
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
    let instructions=[0x5d,0x83,0xed,0x0d,0x8d,0x45,0x20,0x89,0x40,0x02,0xf4];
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
            (entry+10,0,0,4,Stop::OutsideOpcode{byte:0xf4}));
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

    owner.state.gpr[0]=0x18;
    let next=owner.run(8192);
    assert_eq!((next.eip,next.used,next.retired,next.stop),
        (eip+7,1,0,Stop::DescriptorRam(Fault::OutsideRam)));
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

#[test]
fn descriptor_load_uses_low_selector_and_changes_only_one_cache_and_one_bit() {
    let mut image=kernel();
    // EAX has irrelevant high bits; use a distinct selector so cache isolation is visible.
    let instructions=[0xb8,0x20,0,0xad,0xde,0x8e,0xd8,0x8e,0xc0,0xf4];
    image[5*512..5*512+instructions.len()].copy_from_slice(&instructions);
    let descriptor=[0xff,0xff,0,0,0,0x92,0xdf,0]; // AVL must survive too.
    let after=[0xff,0xff,0,0,0,0x93,0xdf,0];
    for split in 0..=2 {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gdtr=(0x3ffdc,0x27); // Descriptor straddles the physical page.
        let slot=0x3fffc;
        owner.write(slot-1,&[0x77]).unwrap();
        owner.write(slot,&descriptor).unwrap();
        owner.write(slot+8,&[0x99]).unwrap();
        let initial=owner.state();
        let first=owner.run(split);
        assert_eq!((first.eip,first.used,first.retired),
            (initial.eip+[0,5,7][split as usize],split,split));
        if split<2 {
            assert_eq!(owner.state().segments,initial.segments);
            let mut before=[0;8];
            owner.read(slot,&mut before).unwrap();
            assert_eq!(before,descriptor);
            let ds=owner.run(8192);
            assert_eq!((ds.eip,ds.used,ds.retired,ds.read,ds.written,ds.stop,ds.kernel_calls),
                (initial.eip+7,2-split,2-split,8,1,Stop::System,1));
        } else { assert_eq!((first.read,first.written),(8,1)); }
        let cache=owner.state().segments;
        let ds=cache.get(SegmentRegister::Ds).unwrap();
        assert_eq!((ds.selector,ds.base,ds.limit,ds.access,ds.flags),(0x20,0,u32::MAX,0x93,0xd0));
        for r in [SegmentRegister::Es,SegmentRegister::Cs,SegmentRegister::Ss,
                  SegmentRegister::Fs,SegmentRegister::Gs] {
            assert_eq!(cache.get(r),initial.segments.get(r));
        }

        let es=owner.run(8192);
        assert_eq!((es.eip,es.retired,es.total_retired,es.read,es.written,es.stop),
            (initial.eip+9,1,3,8,0,Stop::System));
        assert_eq!(owner.state().segments.get(SegmentRegister::Es),Some(ds));
        assert_eq!(owner.state().gpr[0],0xdead0020);
        let mut around=[0;10];
        owner.read(slot-1,&mut around).unwrap();
        assert_eq!(around,[&[0x77], &after[..], &[0x99]].concat().as_slice());

        // Changing a live table entry does not retroactively change a cache.
        owner.write(slot+5,&[0x12]).unwrap();
        let stopped=owner.run(8192);
        assert_eq!(stopped.stop,Stop::OutsideOpcode{byte:0xf4});
        assert_eq!(owner.state().segments.get(SegmentRegister::Ds),Some(ds));
    }
}

#[test]
fn denied_selector_and_descriptor_leave_only_the_real_quiet_prefix() {
    let mut image=kernel();
    let code=[0xfc,0x8e,0xd8];
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let shape=Stop::Descriptor(DescriptorError::Profile);
    let invalid=[
        (0,0x7000,0x1f,None,Stop::Descriptor(DescriptorError::Selector)),
        (0x19,0x7000,0x1f,None,Stop::Descriptor(DescriptorError::Selector)),
        (0x1c,0x7000,0x1f,None,Stop::Descriptor(DescriptorError::Selector)),
        (0x18,0x7000,0x1e,None,Stop::Descriptor(DescriptorError::Limit)),
        (0x18,0xffffffe5,0x1f,None,Stop::Descriptor(DescriptorError::Address)),
        (0x18,0x9ffe5,0x1f,None,Stop::DescriptorRam(Fault::OutsideRam)),
        (0x18,0x7000,0x1f,Some((5,0x12)),shape), // Not present
        (0x18,0x7000,0x1f,Some((5,0xf2)),shape), // DPL 3
        (0x18,0x7000,0x1f,Some((5,0x96)),shape), // Expand-down
        (0x18,0x7000,0x1f,Some((5,0x90)),shape), // Not writable
        (0x18,0x7000,0x1f,Some((5,0x9a)),shape), // Code
        (0x18,0x7000,0x1f,Some((6,0x8f)),shape), // Default16
        (0x18,0x7000,0x1f,Some((7,1)),shape), // Not flat
    ];
    for (selector,base,limit,replace,expected) in invalid {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gdtr=(base,limit);
        owner.state.gpr[0]=selector;
        owner.state.rflags|=DF;
        let mut descriptor=[0xff,0xff,0,0,0,0x92,0xcf,0];
        if let Some((off,value))=replace { descriptor[off]=value; }
        owner.write(0x7018,&descriptor).unwrap();
        let before=owner.state();
        let cut=owner.run(8192);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.stop,cut.read,cut.written,cut.kernel_calls),
            (before.eip+1,2,1,expected,0,0,1));
        assert_eq!(owner.state(),ProtectedEntry { eip:before.eip+1,rflags:2, ..before });
        let mut found=[0;8];
        owner.read(0x7018,&mut found).unwrap();
        assert_eq!(found,descriptor);
    }
    let eip=0x01000000;
    for bytes in [[0x8e,0xc8],[0x8e,0xf0],[0x8e,0xf8],[0x8e,0x00],[0x66,0x8e]] {
        assert!(protected::lower(&bytes,eip,0x10,2).is_err());
    }
    let m=crate::compiler::x86::meaning(&[0x8e,0xd8],u64::from(eip)).unwrap();
    assert!(matches!(m.system,Some(crate::compiler::x86::SystemEffect::LoadSegment16 {..})));
    assert!(crate::compiler::x86::frontier_source(m).is_err());
}

#[test]
fn ss_shadow_survives_unfunded_unsupported_and_failed_effects_only() {
    let mut image=kernel();
    let code=[0x8e,0xd0,0x8e,0xd0,0x90,0xf4];
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[0]=0x18;
    let first=owner.run(1);
    assert_eq!((first.retired,first.ss_shadow,first.stop),(1,true,Stop::Budget));
    assert_eq!(owner.run(0).ss_shadow,true);
    let consecutive=owner.run(8192);
    assert_eq!((consecutive.used,consecutive.retired,consecutive.eip,consecutive.ss_shadow,consecutive.stop),
        (1,0,first.eip,true,Stop::OutsideInterruptShadow));
    owner.write(first.eip,&[0xf4]).unwrap();
    assert_eq!((owner.run(1).retired,owner.state().ss_shadow),(0,true));

    owner.write(first.eip,&[0x5f]).unwrap(); // POP EDI; first deny the physical read.
    owner.state.gpr[4]=0xa0000;
    let rejected=owner.run(1);
    assert_eq!((rejected.retired,rejected.ss_shadow,rejected.stop),(0,true,Stop::Stack(Fault::OutsideRam)));
    owner.state.gpr[4]=0x40000;
    owner.write(0x40000,&42u32.to_le_bytes()).unwrap();
    let pop=owner.run(1);
    assert_eq!((pop.retired,pop.ss_shadow,pop.stop,owner.state().gpr[7]),(1,false,Stop::Budget,42));
}

#[test]
fn one_committed_plain_instruction_between_ss_loads_expires_the_first_shadow() {
    let mut image=kernel();
    let code=[0x8e,0xd0,0x90,0x8e,0xd0,0x90,0xf4];
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    for split in 0..=2 {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gpr[0]=0x18;
        let first=owner.run(8192);
        assert_eq!((first.retired,first.ss_shadow),(1,true));
        let partial=owner.run(split);
        if split == 2 { assert_eq!((partial.retired,partial.ss_shadow),(2,true)); }
        else {
            assert_eq!(partial.ss_shadow,split==0);
            let second=owner.run(8192);
            assert_eq!((second.retired,second.ss_shadow),(2-split,true));
        }
        let last=owner.run(8192);
        assert_eq!((last.retired,last.total_retired,last.ss_shadow,last.stop),
            (1,4,false,Stop::OutsideOpcode{byte:0xf4}));
    }
}

#[test]
fn push_esp_and_signed_immediate_share_four_byte_stack_write_and_near_return() {
    let mut image=kernel();
    let body=[0x54,0x6a,0x80,0x58,0xc3]; // PUSH ESP; PUSH -128; POP EAX; RET
    image[5*512..5*512+body.len()].copy_from_slice(&body);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let before=owner.state();
    let esp=owner.run(8192);
    assert_eq!((esp.eip,esp.retired,esp.written,esp.stop),(before.eip+1,1,4,Stop::Memory));
    let signed=owner.run(8192);
    assert_eq!((signed.eip,signed.retired,signed.written,signed.stop),(before.eip+3,1,4,Stop::Memory));
    let mut frame=[0;8];
    owner.read(0x3fff8,&mut frame).unwrap();
    assert_eq!(frame,[0x80,0xff,0xff,0xff,0,0,4,0]);
    let pop=owner.run(1);
    assert_eq!((pop.eip,pop.retired,pop.read,owner.state().gpr[0]),(before.eip+4,1,4,0xffffff80));
    let ret=owner.run(8192);
    assert_eq!((ret.eip,ret.retired,ret.read,ret.written,ret.stop),(0x40000,1,4,0,Stop::Control));
    assert_eq!(owner.state().gpr[4],0x40000);
    assert_eq!(owner.state().segments,before.segments);
    assert_eq!(owner.state().rflags,before.rflags);

    let mut denied=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    denied.state.gpr[4]=2;
    let before=denied.state();
    let stop=denied.run(8192);
    assert_eq!((stop.eip,stop.used,stop.retired,stop.written,stop.stop),
        (before.eip,1,0,0,Stop::OutsideStackSegment));
    assert_eq!(denied.state(),before);
}

#[test]
fn far_return_consumes_two_words_caches_cs_and_does_not_fetch_target() {
    let mut image=kernel();
    image[5*512]=0xcb;
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[4]=0x3fffc;
    owner.write(0x7008,&[0xff,0xff,0,0,0,0x9a,0xcf,0]).unwrap();
    let target=0xa0000u32; // A valid flat offset, not authorized RAM for the next fetch.
    let bytes=[0,0,0x0a,0,8,0,0xef,0xbe];
    owner.write(0x3fffc,&bytes).unwrap();
    let before=owner.state();
    assert_eq!(owner.run(0).kernel_calls,0);
    assert_eq!(owner.state(),before);

    let ret=owner.run(8192);
    assert_eq!((ret.eip,ret.retired,ret.stop,ret.read,ret.written,ret.kernel_calls),
        (target,1,Stop::Control,16,1,1));
    let cs=owner.state().segments.get(SegmentRegister::Cs).unwrap();
    assert_eq!((cs.selector,cs.base,cs.limit,cs.access,cs.flags),(8,0,u32::MAX,0x9b,0xc0));
    assert_eq!((owner.state().gpr[4],owner.state().rflags),(0x40004,2));
    for r in [SegmentRegister::Es,SegmentRegister::Ds,SegmentRegister::Ss,SegmentRegister::Fs,SegmentRegister::Gs] {
        assert_eq!(owner.state().segments.get(r),before.segments.get(r));
    }

    let mut stack=[0;8];
    owner.read(0x3fffc,&mut stack).unwrap();
    assert_eq!(stack,bytes);
    let mut descriptor=[0;8];
    owner.read(0x7008,&mut descriptor).unwrap();
    assert_eq!(descriptor,[0xff,0xff,0,0,0,0x9b,0xcf,0]);
    let fetch=owner.run(1);
    assert_eq!((fetch.eip,fetch.used,fetch.retired,fetch.stop),(target,0,0,Stop::Fetch(Fault::OutsideRam)));
}

#[test]
fn far_return_denials_do_not_publish_stack_pointer_cs_or_accessed_bit() {
    let mut image=kernel();
    image[5*512..5*512+2].copy_from_slice(&[0xfc,0xcb]);
    for (esp,selector,limit,access,desc_flags,want) in [
        (0x9fffc,8,31,0x9a,0xcf,Stop::Stack(Fault::OutsideRam)),
        (0xfffffffc,8,31,0x9a,0xcf,Stop::OutsideStackSegment),
        (0x40000,0,31,0x9a,0xcf,Stop::Descriptor(DescriptorError::Selector)),
        (0x40000,0xb,31,0x9a,0xcf,Stop::Descriptor(DescriptorError::Selector)),
        (0x40000,8,14,0x9a,0xcf,Stop::Descriptor(DescriptorError::Limit)),
        (0x40000,8,31,0x92,0xcf,Stop::Descriptor(DescriptorError::Profile)),
        (0x40000,8,31,0x9a,0xaf,Stop::Descriptor(DescriptorError::Profile)),
        (0x40000,8,31,0x1a,0xcf,Stop::Descriptor(DescriptorError::Profile)),
    ] {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gpr[4]=esp;
        owner.state.rflags|=DF;
        owner.state.gdtr.1=limit;
        let descriptor=[0xff,0xff,0,0,0,access,desc_flags,0];
        owner.write(0x7008,&descriptor).unwrap();
        if esp==0x40000 { owner.write(esp,&[0x10,0,0,1,selector,0,0,0]).unwrap(); }
        let before=owner.state();
        let stop=owner.run(64);
        assert_eq!((stop.eip,stop.used,stop.retired,stop.stop,stop.written,stop.kernel_calls),
            (before.eip+1,2,1,want,0,1));
        assert_eq!(owner.state(),ProtectedEntry {eip:before.eip+1,rflags:2,..before});
        let mut after=[0;8];
        owner.read(0x7008,&mut after).unwrap();
        assert_eq!(after,descriptor);
    }
}

#[test]
fn homogeneous_scope_ends_at_the_first_incompatible_transfer_and_resumes_once() {
    let mut image=kernel();
    // LEA EAX,[EAX+1]; AND/OR EAX; MOV [EBX],EAX;
    // AND/OR ECX; MOV [EBX+4],ECX. The two store addresses differ in basis.
    let code=[0x8d,0x40,1,0x83,0xe0,0x0f,0x83,0xc8,0x20,0x89,3,
              0x83,0xe1,0x0f,0x83,0xc9,0x20,0x89,0x4b,4,0xf4];
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let plan=||boot::admit(&image,&INIT,CMD).unwrap();
    let mut owner=ProtectedOwner::attach(plan());
    (owner.state.gpr[0],owner.state.gpr[1],owner.state.gpr[3])=(0x2e,0x40,0x38000);
    let before=owner.state();
    for (offset,retired,basis,written,stop) in [
        (3,1,Algebra::Affine,0,Stop::AlgebraBoundary),
        (11,3,Algebra::BitLinear,4,Stop::Memory),
        (17,2,Algebra::BitLinear,0,Stop::AlgebraBoundary),
        (20,1,Algebra::Affine,4,Stop::Memory),
    ] {
        let got=owner.run(8192);
        assert_eq!((got.eip,got.used,got.retired,got.basis,got.written,got.stop,got.kernel_calls),
            (before.eip+offset,retired,retired,Some(basis),written,stop,1));
    }
    let outside=owner.run(8192);
    assert_eq!((outside.retired,outside.total_retired,outside.basis,outside.stop),
        (0,7,None,Stop::OutsideOpcode{byte:0xf4}));
    let mut split=ProtectedOwner::attach(plan());
    split.state=before;
    for offset in [3,6,9,11,14,17,20] {
        let one=split.run(1);
        assert_eq!((one.eip,one.retired,one.stop),(before.eip+offset,1,Stop::Budget));
    }
    assert_eq!(owner.state(),split.state());
    assert_eq!(owner.state().undefined_rflags,1<<4);
    for state in [&owner,&split] {
        let mut slots=[0;8];
        state.read(0x38000,&mut slots).unwrap();
        assert_eq!(slots,[0x2f,0,0,0,0x20,0,0,0]);
    }
}

#[test]
fn undefined_status_mask_is_independent_of_funding_and_clears_on_defined_write() {
    let mut image=kernel();
    // ADD EAX,1 defines AF=1. TEST ECX,ECX leaves AF undefined.
    // NOP must preserve that mask. CMP EAX,1 defines AF again.
    let code=[0x83,0xc0,1, 0x85,0xc9, 0x90, 0x83,0xf8,1];
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let plan=||boot::admit(&image,&INIT,CMD).unwrap();
    let mut whole=ProtectedOwner::attach(plan());
    whole.state.gpr[0]=15;
    let mut split=ProtectedOwner::attach(plan());
    split.state=whole.state();
    let cut=whole.run(2);
    assert_eq!((cut.retired,cut.basis,cut.flags&0x8d5,cut.undefined_rflags),
        (2,Some(Algebra::Affine),0x44,0x10));
    let add=split.run(1);
    assert_eq!((add.flags&0x10,add.undefined_rflags),(0x10,0));
    let test=split.run(1);
    assert_eq!((test.flags&0x8d5,test.undefined_rflags),(0x44,0x10));
    assert_eq!(whole.state(),split.state());
    let nop=split.run(1);
    assert_eq!(nop.undefined_rflags,0x10);
    let cmp=split.run(1);
    assert_eq!(cmp.flags&0x10,0x10);
    assert_eq!(cmp.undefined_rflags,0);
    let rest=whole.run(2);
    assert_eq!(rest.undefined_rflags,0);
    assert_eq!(whole.state(),split.state());
}

#[test]
fn nonclosed_algebra_is_distinct_from_a_denied_memory_observation() {
    let mut image=kernel();
    let code=[0x83,0xe0,0x0f,0x89,3,0x21,0xc8]; // AND EAX,15; MOV [EBX],EAX; AND EAX,ECX
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[0]=0x30;
    owner.state.gpr[3]=0xa0000;
    let initial=owner.state();
    let denied=owner.run(8192);
    assert_eq!((denied.eip,denied.used,denied.retired,denied.basis,denied.stop,
                denied.written,denied.undefined_rflags),
        (initial.eip+3,2,1,Some(Algebra::BitLinear),Stop::Data(Fault::OutsideRam),0,0x10));
    assert_eq!((owner.state().gpr[0],owner.private_pages()),(0,0));
    owner.state.gpr[3]=0x38000;
    let store=owner.run(8192);
    assert_eq!((store.retired,store.written,store.undefined_rflags),(1,4,0x10));
    let unsupported=owner.run(8192);
    assert_eq!((unsupported.eip,unsupported.used,unsupported.retired,unsupported.basis,unsupported.stop),
        (initial.eip+5,0,0,None,Stop::OutsideAlgebra{byte:0x21}));
}

#[test]
fn funded_pushfd_samples_postprefix_flags_and_only_four_cross_page_bytes() {
    let mut image=kernel();
    let code=[0x83,0xc0,1,0x9c,0x9d,0xf4]; // ADD EAX,1; PUSHFD; POPFD.
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let plan=||boot::admit(&image,&INIT,CMD).unwrap();
    let mut expected=None;
    for split in 0..=1 {
        let mut owner=ProtectedOwner::attach(plan());
        owner.state.gpr[0]=15;
        owner.state.gpr[4]=0x40002;
        owner.state.rflags|=DF;
        let initial=owner.state();
        let before=[0x71,0xff,0xff,0xff,0xff,0x83];
        owner.write(0x3fffd,&before).unwrap();
        let first=owner.run(split);
        assert_eq!((first.retired,first.written,owner.state().gpr[4]),(split,0,0x40002));
        let mut bytes=[0;6];
        owner.read(0x3fffd,&mut bytes).unwrap();
        assert_eq!(bytes,before);
        let pushed=owner.run(8192);
        assert_eq!((pushed.eip,pushed.used,pushed.retired,pushed.written,pushed.stop,pushed.flags),
            (initial.eip+4,2-split,2-split,4,Stop::Memory,0x412));
        assert_eq!(owner.state().gpr[4],0x3fffe);
        owner.read(0x3fffd,&mut bytes).unwrap();
        assert_eq!(bytes,[0x71,0x12,0x04,0,0,0x83]);
        let popped=owner.run(1);
        assert_eq!((popped.eip,popped.retired,popped.read,popped.stop,popped.flags),
            (initial.eip+5,1,4,Stop::Budget,0x412));
        assert_eq!(owner.state().gpr[4],0x40002);
        if let Some(whole)=expected { assert_eq!(owner.state(),whole); }
        expected=Some(owner.state());
    }
}

#[test]
fn a_popfd_word_defines_af_but_never_writes_reserved_or_virtual_flags() {
    let mut image=kernel();
    let code=[0x85,0xc9,0x9c,0x9d,0xf4]; // TEST ECX,ECX; PUSHFD; POPFD.
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let initial=owner.state();
    let push=owner.run(8192);
    assert_eq!((push.eip,push.retired,push.written,push.flags,push.undefined_rflags),
        (initial.eip+3,2,4,0x46,0x10));
    let mut stored=[0;4];
    owner.read(0x3fffc,&mut stored).unwrap();
    assert_eq!(stored,0x46u32.to_le_bytes());
    // Request every ignored flag and reserved bit, plus CF, AF, DF, IOPL=2 and AC.
    let ignored=0xffc0_0000u32 | 0x001b_8000 | 0x2a;
    let writable=0x0004_2411u32;
    owner.write(0x3fffc,&(ignored|writable).to_le_bytes()).unwrap();
    let popped=owner.run(1);
    assert_eq!((popped.retired,popped.read,popped.flags,popped.undefined_rflags), (1,4,0x42413,0));
    assert_eq!(owner.state().gpr,initial.gpr);
    assert_eq!(owner.state().segments,initial.segments);
}

#[test]
fn denied_popfd_leaves_esp_and_mask_at_the_quiet_prefix() {
    let mut image=kernel();
    let code=[0xfc,0x9d]; // CLD; POPFD.
    image[5*512..5*512+code.len()].copy_from_slice(&code);
    for (stack,value,want) in [
        (0x40000,1u32<<8,Stop::Flags(FlagsError::OutsideControl{bits:1<<8})),
        (0x40000,1<<9,Stop::Flags(FlagsError::OutsideControl{bits:1<<9})),
        (0x40000,1<<14,Stop::Flags(FlagsError::OutsideControl{bits:1<<14})),
        (0x40000,1<<21,Stop::Flags(FlagsError::OutsideIdChange)),
        (0x9fffe,0,Stop::Stack(Fault::OutsideRam)),
        (0xfffffffe,0,Stop::OutsideStackSegment),
    ] {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gpr[4]=stack;
        owner.state.rflags|=DF;
        owner.state.undefined_rflags=0x10;
        if stack==0x40000 {owner.write(stack,&value.to_le_bytes()).unwrap();}
        let before=owner.state();
        let cut=owner.run(8192);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.stop,cut.read,cut.written,cut.undefined_rflags),
            (before.eip+1,2,1,want,0,0,0x10));
        assert_eq!(owner.state(),ProtectedEntry{eip:before.eip+1,rflags:2,..before});
    }
}

#[test]
fn unfunded_and_wrong_width_flags_operations_never_publish() {
    let mut image=kernel();
    image[5*512]=0x9c;
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[4]=2;
    let before=owner.state();
    assert_eq!(owner.run(0).kernel_calls,0);
    let denied=owner.run(1);
    assert_eq!((denied.eip,denied.retired,denied.read,denied.written,denied.stop),
        (before.eip,0,0,0,Stop::OutsideStackSegment));
    assert_eq!(owner.state(),before);
    assert_eq!(owner.private_pages(),0);
    for opcode in [0x9c,0x9d] {
        assert!(protected::lower(&[0x66,opcode],before.eip,0x10,2).is_err());
        assert!(matches!(protected::lower(&[opcode],before.eip,0x13,2),Err(Outside::Privilege)));
        assert!(crate::compiler::x86::meaning(&[opcode],u64::from(before.eip)).is_err());
    }
}

#[test]
fn conditional_move_covers_all_conditions_and_observed_widths() {
    // An independent truth table over all 32 defined branch-status inputs.
    let mut checked=0;
    for cc in 0..16u8 {
        for word in [false,true] {
            for memory in [false,true] {
                let mut image=kernel();
                let mut body=Vec::new();
                if word {body.push(0x66);}
                body.extend([0x0f,0x40+cc,if memory {0x03} else {0xc1},0xf4]);
                image[5*512..5*512+body.len()].copy_from_slice(&body);
                let plan=||boot::admit(&image,&INIT,CMD).unwrap();
                for bits in 0..32u32 {
                    let [of,cf,zf,sf,pf]=[0,1,2,3,4].map(|i|bits&(1<<i)!=0);
                    let oracle=[of,!of,cf,!cf,zf,!zf,cf||zf,!cf&&!zf,sf,!sf,pf,!pf,
                        sf!=of,sf==of,zf||sf!=of,!zf&&sf==of][usize::from(cc)];
                    let mut owner=ProtectedOwner::attach(plan());
                    owner.state.rflags=2|(u32::from(of)<<11)|u32::from(cf)|(u32::from(zf)<<6)
                        |(u32::from(sf)<<7)|(u32::from(pf)<<2);
                    owner.state.undefined_rflags=0x10; // AF is not a condition input.
                    let previous=0xf1e2d3c4u32;
                    let source=0x1234babeu32;
                    owner.state.gpr[0]=previous;
                    owner.state.gpr[1]=source;
                    owner.state.gpr[3]=0x38000;
                    if memory {owner.write(0x38000,&source.to_le_bytes()).unwrap();}
                    let initial=owner.state();
                    let none=owner.run(0);
                    assert_eq!((none.retired,none.read,none.kernel_calls),(0,0,0));
                    let cut=owner.run(8192);
                    let want=if !oracle {previous}
                        else if word { (previous&0xffff0000)|(source&0xffff) } else {source};
                    let bytes=if memory {if word {2} else {4}} else {0};
                    assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.stop,cut.kernel_calls),
                        (initial.eip+body.len() as u32-1,1,1,bytes,0,Stop::Selection,1));
                    assert_eq!(owner.state().gpr[0],want,"cc={cc} bits={bits} word={word} memory={memory}");
                    assert_eq!((cut.flags,cut.undefined_rflags),(initial.rflags,0x10));
                    assert_eq!(&owner.state().gpr[1..],&initial.gpr[1..]);
                    checked+=1;
                }
            }
        }
    }
    assert_eq!(checked,2048);
}

#[test]
fn false_select_still_requires_exact_memory_authority_and_keeps_prior_prefix() {
    let mut image=kernel();
    let body=[0x85,0xc0,0x0f,0x44,0x03]; // TEST EAX,EAX; CMOVZ EAX,[EBX].
    image[5*512..5*512+body.len()].copy_from_slice(&body);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    owner.state.gpr[0]=1;
    owner.state.gpr[3]=0x9fffe;
    let initial=owner.state();
    let denied=owner.run(8192);
    assert_eq!((denied.eip,denied.used,denied.retired,denied.read,denied.stop,denied.kernel_calls),
        (initial.eip+2,2,1,0,Stop::Data(Fault::OutsideRam),1));
    assert_eq!((denied.flags,denied.undefined_rflags),(2,0x10));
    assert_eq!(owner.state().gpr,initial.gpr);
    assert_eq!(owner.private_pages(),0);
    owner.state.gpr[3]=0x38000;
    owner.write(0x38000,&0xffffabccu32.to_le_bytes()).unwrap();
    let false_but_read=owner.run(8192);
    assert_eq!((false_but_read.eip,false_but_read.retired,false_but_read.read,false_but_read.stop),
        (initial.eip+5,1,4,Stop::Selection));
    assert_eq!(owner.state().gpr[0],1);
}

#[test]
fn conditional_word_address_can_alias_destination_at_the_ram_end() {
    let mut image=kernel();
    let body=[0x66,0x0f,0x44,0x1b,0x0f,0x44,0x1b]; // CMOVZ BX,[EBX]; CMOVZ EBX,[EBX].
    image[5*512..5*512+body.len()].copy_from_slice(&body);
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let address=boot::RAM_TOP-2;
    owner.state.rflags|=1<<6; // ZF = true.
    owner.state.gpr[3]=address;
    owner.write(address,&[0x34,0x12]).unwrap();
    let initial=owner.state();
    let word=owner.run(8192);
    assert_eq!((word.eip,word.retired,word.read,word.stop,owner.state().gpr[3]),
        (initial.eip+4,1,2,Stop::Selection,(address&0xffff0000)|0x1234));
    owner.state.gpr[3]=address;
    let dword=owner.run(8192);
    assert_eq!((dword.eip,dword.retired,dword.read,dword.stop,owner.state().gpr[3]),
        (initial.eip+4,0,0,Stop::Data(Fault::OutsideRam),address));
    assert!(crate::compiler::x86::meaning(&[0x0f,0x44,0xc3],u64::from(initial.eip)).is_err());
}

#[test]
fn cx8_observes_exact_pairs_byte_ranges_and_flags_for_every_funding_split() {
    let old=0x1223_3445_5667_7889u64;
    let replace=0xaabb_ccdd_eeff_1011u64;
    let mut cases=0;
    for locked in [false,true] {
        let mut image=kernel();
        let mut body=vec![0x90]; // NOP may share the first cut.
        if locked {body.push(0xf0);}
        body.extend([0x0f,0xc7,0x0e,0xf4]); // /1, [ESI].
        image[5*512..5*512+body.len()].copy_from_slice(&body);
        for address in [0x39000,0x3fffc,0x7101] {
            for equal in [false,true] {
                let expected=if equal { old } else { old^(1<<63) };
                for split in 0..=2 {
                    let mut machine=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
                    machine.state.gpr[0]=expected as u32;
                    machine.state.gpr[2]=(expected>>32) as u32;
                    machine.state.gpr[3]=replace as u32;
                    machine.state.gpr[1]=(replace>>32) as u32;
                    machine.state.gpr[6]=address;
                    machine.state.rflags=0xc87|if equal {0} else {1<<6};
                    machine.state.undefined_rflags=0x10;
                    let before=machine.state();
                    machine.write(address-1,&[0x12]).unwrap();
                    machine.write(address,&old.to_le_bytes()).unwrap();
                    machine.write(address+8,&[0x81]).unwrap();
                    let first=machine.run(split);
                    let cut=if split==2 {first}
                        else {
                            assert_eq!((first.retired,first.read,first.written),(split,0,0));
                            let mut unchanged=[0;8];
                            machine.read(address,&mut unchanged).unwrap();
                            assert_eq!(unchanged,old.to_le_bytes());
                            machine.run(8192)
                        };
                    let retired=if split==2 {2} else {2-split};
                    assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.kernel_calls),
                        (before.eip+body.len() as u32-1,retired,retired,2,8,8,1));
                    assert_eq!(cut.stop,if split==2 {Stop::Budget} else {Stop::Memory});
                    let mut gpr=before.gpr;
                    if !equal {gpr[0]=old as u32;gpr[2]=(old>>32) as u32;}
                    let flags=(before.rflags&!(1<<6))|(u32::from(equal)<<6);
                    assert_eq!(machine.state(),ProtectedEntry {eip:cut.eip,gpr,rflags:flags,..before});
                    let mut after=[0;10];
                    machine.read(address-1,&mut after).unwrap();
                    assert_eq!((after[0],after[9]),(0x12,0x81));
                    let committed=if equal {replace} else {old};
                    assert_eq!(after[1..9],committed.to_le_bytes());
                    cases+=1;
                }
            }
        }
    }
    assert_eq!(cases,36);
}

#[test]
fn cx8_mismatch_still_writes_two_private_pages_and_preserves_another_owner() {
    let mut image=kernel();
    image[5*512..5*512+4].copy_from_slice(&[0xf0,0x0f,0xc7,0x08]); // LOCK CX8 [EAX]
    let plan=||boot::admit(&image,&INIT,CMD).unwrap();
    let mut owner=ProtectedOwner::attach(plan());
    let other=ProtectedOwner::attach(plan());
    owner.state.gpr[0]=0x3fffc; // Also the old low half of the compared pair.
    owner.state.gpr[2]=9;
    assert_eq!(owner.private_pages(),0);
    let cut=owner.run(8192);
    // Implicit zeros do not match the compare value. A write-back of those
    // zeros still materializes two owned RAM pages.
    assert_eq!((cut.retired,cut.read,cut.written,cut.flags&0x40,owner.private_pages()),(1,8,8,0,2));
    assert_eq!((owner.state().gpr[0],owner.state().gpr[2]),(0,0));
    let mut state=[1;8];
    owner.read(0x3fffc,&mut state).unwrap();
    assert_eq!(state,[0;8]);
    other.read(0x3fffc,&mut state).unwrap();
    assert_eq!((state,other.private_pages()),([0;8],0));
}

#[test]
fn denied_cx8_cannot_update_even_the_readable_part_or_either_register_half() {
    let mut image=kernel();
    let body=[0xfc,0xf0,0x0f,0xc7,0x0c,0x24]; // CLD; LOCK CX8 [ESP].
    image[5*512..5*512+body.len()].copy_from_slice(&body);
    for stack in [0x9fffc,0xfffffffc] {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.state.gpr[4]=stack;
        owner.state.gpr[0]=0x33343536;
        owner.state.gpr[2]=0x10203040;
        owner.state.rflags=2|DF|(1<<6);
        owner.write(0x9fffc,&[0xc1,0xd2,0xe3,0xf4]).unwrap();
        let before=owner.state();
        let want=if stack==0x9fffc {Stop::Stack(Fault::OutsideRam)} else {Stop::OutsideStackSegment};
        let cut=owner.run(8192);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.stop),
            (before.eip+1,2,1,0,0,want));
        assert_eq!(owner.state(),ProtectedEntry {eip:before.eip+1,rflags:0x42,..before});
        let mut found=[0;4];
        owner.read(0x9fffc,&mut found).unwrap();
        assert_eq!(found,[0xc1,0xd2,0xe3,0xf4]);
        assert_eq!(owner.private_pages(),1);
    }
}

#[test]
fn cx8_does_not_legalize_unrelated_lock_or_register_encodings() {
    for code in [&[0xf0,0x90][..],&[0xf0,0x0f,0x44,0xc1],&[0x0f,0xc7,0xc9],
        &[0x0f,0xc7,0x00],&[0xf0,0x0f,0xc7,0x3e],&[0x66,0x0f,0xc7,0x08]] {
        assert!(protected::decode(code,0x01000000,0x10,2,Layout::Narrow).is_err());
    }
    assert!(crate::compiler::x86::meaning(&[0x0f,0xc7,0x0e],0x400000).is_err());
}
