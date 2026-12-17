//! The original pinned ELF enters from e_entry by the owned public route.
//! The comparison here is an architectural projection, not a Linux register trace.
#![cfg(all(target_arch="x86_64",target_os="linux"))]

use std::{env,fs,num::NonZeroU64,process::Command};
use sods_verifieder::{
    compiler::{elf::Image,x86::word_cut::Limits},
    execution::{
        initial_stack::{AuxInputs,Request},
        linux_thread::{OutsideCurrent,Preparation,PreparedWords,TaskState,TaskStop,Tid,UserTask},
    },
};

const SHA:&str="b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f";
const BIAS:u64=0x400000;
const ENTRY:u64=0x41695f;
const CALL:u64=0x416970;
const AF:u64=1<<4;
const LIMITS:Limits=Limits{spans:10,terms:256};
const RETAINED:Limits=Limits{spans:0,terms:0};

fn launched(image:&Image)->UserTask<'_> {
    UserTask::prepare(image,Request{
        stack:0x7000_0000..0x7001_0000,argv:&[b"bash",b"--noprofile",b"--norc",b"-c",b":"],
        environment:&[],executable_name:b"/bin/bash",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]},
    },Tid::new(1).unwrap(),1,0).unwrap()
}

fn observe(owner:&UserTask<'_>,entry:TaskState,paid:usize) {
    let state=owner.state();
    let rsp=entry.gpr[4];
    assert_eq!(state.rip,ENTRY+[0,3,6,13,17][paid]);
    let mut gpr=entry.gpr;
    if paid>=1 {gpr[5]=0;}
    if paid>=2 {gpr[7]=rsp;}
    if paid>=3 {gpr[6]=0x58ed58;}
    if paid==4 {gpr[4]=rsp&!15;}
    assert_eq!(state.gpr,gpr);
    if paid==0 {
        assert_eq!(state,entry);
        return;
    }
    let parity=u64::from((gpr[4]as u8).count_ones()%2==0)<<2;
    let value=if paid<4 {0x246} else {0x202|parity};
    assert_eq!(state.rflags.known(),!AF);
    assert_eq!(state.rflags.read(!AF),Some(value));
    assert_eq!(state.rflags.read(AF),None);
    assert!(state.exact().is_none());
}

#[test]
#[ignore="requires the original pinned Bash ELF at SODS_BASH_ELF; only its four quiet entry cells run"]
fn pinned_bash_stops_before_call_without_any_manual_handoff() {
    let path=env::var_os("SODS_BASH_ELF").expect("set SODS_BASH_ELF");
    let sha=Command::new("sha256sum").arg(&path).output().unwrap();
    assert!(sha.status.success());
    assert_eq!(std::str::from_utf8(&sha.stdout).unwrap().split_whitespace().next(),Some(SHA));
    let blob=fs::read(&path).unwrap();
    let image=Image::parse_at(blob.clone(),Some(BIAS)).unwrap();
    assert_eq!((image.entry(),image.relative_relocations()),(ENTRY,3518));
    let initial=launched(&image).state();
    assert_eq!((initial.rip,initial.rflags.read(u64::MAX)),(ENTRY,Some(0x202)));
    let rsp=initial.gpr[4];
    assert_ne!(rsp,0);
    assert_eq!(rsp&15,0);
    let first_slot=BIAS+0x189dd0;
    let unsupported=TaskStop::Outside{rip:CALL,reason:OutsideCurrent::OtherEffect};
    let mut prepared:Option<PreparedWords>=None;
    let mut partitions=0;
    for horizon in 0usize..=5 {
        for split in 0..(1<<horizon.saturating_sub(1)) {
            partitions+=1;
            let mut owner=launched(&image);
            assert_eq!(owner.state(),initial);
            let canary=owner.memory().read::<8>(rsp-8).unwrap();
            assert_eq!(owner.memory().read::<8>(first_slot),Ok(0x16ce0u64.to_le_bytes()));
            let no=owner.grant_current(0,RETAINED);
            assert_eq!((no.used,no.retired,no.preparation,no.stop),
                (0,0,Preparation::default(),TaskStop::Budget));
            assert_eq!(no.work.wasm_calls,0);
            observe(&owner,initial,0);
            let mut before=0;
            for end in 1..=horizon {
                if end!=horizon && (split&(1<<(end-1)))==0 {continue;}
                let limit=if before==0 {LIMITS} else {RETAINED};
                let cut=owner.grant_current((end-before)as u64,limit);
                let count=(end.min(4)-before.min(4))as u64;
                assert_eq!((cut.used,cut.retired),(count,count));
                assert_eq!(cut.work.wasm_calls,if count==0 {0} else {1});
                assert_eq!(cut.stop,if end>4 {unsupported.clone()} else {TaskStop::Budget});
                if before==0 {
                    let words=cut.preparation.words.unwrap();
                    assert_eq!((cut.preparation.scanned_bytes,words.source_bytes,words.spans),(22,17,10));
                    assert_eq!(cut.preparation.syscall,None);
                    assert_eq!(*prepared.get_or_insert(words),words);
                } else {
                    assert_eq!(cut.preparation,Preparation::default());
                }
                observe(&owner,initial,end.min(4));
                assert!(owner.live_mut().is_none());
                assert_eq!(owner.memory().dirty_pages(),0);
                assert_eq!(owner.memory().read::<8>(rsp-8),Ok(canary));
                assert_eq!(owner.memory().read::<8>(first_slot),Ok(0x16ce0u64.to_le_bytes()));
                before=end;
            }
        }
    }
    assert_eq!(partitions,32);
    let mut owner=launched(&image);
    let unbounded=owner.grant_current(u64::MAX,LIMITS);
    assert_eq!((unbounded.used,unbounded.retired,unbounded.stop),(4,4,unsupported.clone()));
    assert_eq!(unbounded.work.wasm_calls,1);
    assert_eq!(owner.memory().dirty_pages(),0);
    let repeat=owner.grant_current(1,RETAINED);
    assert_eq!((repeat.used,repeat.retired,repeat.preparation,repeat.stop),
        (0,0,Preparation::default(),unsupported));
    observe(&owner,initial,4);
    assert_eq!(fs::read(path).unwrap(),blob);
    println!("fresh Bash: entry={ENTRY:#x}, next={CALL:#x}, all {partitions} partitions;              used=4 retired=4, scanned=22, cover={:?}, rsp={rsp:#x},              known={:#018x}, value={:#x}, dirty=0; native entry not observed",
             prepared,owner.state().rflags.known(),
             owner.state().rflags.read(!AF).unwrap());
}
