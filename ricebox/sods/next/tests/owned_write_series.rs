//! Store stripes through the ordinary task owner. Inputs are synthetic
//! ELFs and launch options; no memory or register state is injected.
use std::{num::NonZeroU64,ops::Range};
use sods_verifieder::{compiler::{self,elf::Image,x86::{self,word_cut::Limits}},verifieder,
    execution::{initial_stack::{AuxInputs,Request},linux_thread::{OutsideCurrent,Preparation,TaskStop,Tid,UserTask,WriteSeriesWork},
        memory::{Access,Fault,FaultCause,Memory},write_series::{self,BindError}}};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const PC:u64=0x401000;
const STACK:Range<u64>=0x7000_0000..0x7001_0000;
const PAGE:u64=4096;
const LIMITS:Limits=Limits{spans:64,terms:4096};
const PRESTORE:[u8;5]=[0xc6,0x44,0x24,0xf8,0x5a];
const LOWER_PRESTORE:[u8;8]=[0xc6,0x84,0x24,0x00,0xf0,0xff,0xff,0x5a];

fn image(address:u64,second_is_wide:bool,prefix_dirty:bool)->(Image,u64,u64) {
    counted_image(address,second_is_wide,prefix_dirty,1)
}

fn counted_image(address:u64,second_is_wide:bool,prefix_dirty:bool,visits:u32)->(Image,u64,u64) {
    source(address,second_is_wide,if prefix_dirty {&PRESTORE} else {&[]},visits)
}

fn source(address:u64,second_is_wide:bool,prestore:&[u8],visits:u32)->(Image,u64,u64) {
    source_with_first(address,second_is_wide,prestore,visits,0)
}

fn source_with_first(address:u64,second_is_wide:bool,prestore:&[u8],visits:u32,first:u32)->(Image,u64,u64) {
    let mut code=prestore.to_vec();
    code.extend_from_slice(&[0x48,0xbf]); // MOVABS RDI, the guest's intended destination
    code.extend_from_slice(&address.to_le_bytes());
    code.extend_from_slice(&[0x48,0xc7,0xc1]); // MOV RCX, guest iteration count
    code.extend_from_slice(&visits.to_le_bytes());
    let head=code.len();
    code.extend_from_slice(&[0xc7,0x07]); // first DWORD store
    code.extend_from_slice(&first.to_le_bytes());
    if second_is_wide {code.push(0x48);}
    code.extend_from_slice(&[0xc7,0x47,4,0,0,0,0]); // second store at +4
    let step=if second_is_wide {12} else {8};
    code.extend_from_slice(&[0x48,0x83,0xc7,step,0x48,0x83,0xe9,1]);
    let rel=-i8::try_from(code.len()+2-head).unwrap();
    code.extend_from_slice(&[0x75,rel as u8]); // decoded pure backedge
    (fixture(&code),PC+head as u64,PC+code.len() as u64)
}

fn request<'a>(env:&'a [&'a [u8]])->Request<'a> {
    Request{stack:STACK,argv:&[b"stripe"],environment:env,
        executable_name:b"/stripe",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[7;16]}}
}

fn owner<'a>(image:&'a Image, env:&[&[u8]])->UserTask<'a> {
    UserTask::prepare(image,request(env),Tid::new(1).unwrap(),1,0).unwrap()
}

fn dirty_owner(image:&Image)->UserTask<'_> {
    dirty_with(image,&PRESTORE,8,STACK.end-PAGE..STACK.end)
}

fn dirty_lower_owner(image:&Image)->UserTask<'_> {
    dirty_with(image,&LOWER_PRESTORE,PAGE,STACK.end-2*PAGE..STACK.end-PAGE)
}

fn dirty_with<'a>(image:&'a Image,prestore:&[u8],offset:u64,page:Range<u64>)->UserTask<'a> {
    let mut t=owner(image,&[]);
    assert_eq!(t.memory().dirty_pages(),0);
    let warm=t.state().gpr[4]-offset;
    assert!(page.contains(&warm));
    let code=image.entry_code(prestore.len()).unwrap();
    assert_eq!(code.bytes(),prestore);
    let meaning=x86::meaning(code.bytes(),image.entry()).unwrap();
    let candidate=compiler::compile(&x86::frontier_source(meaning).unwrap()).unwrap();
    let permit=verifieder::frontier::verify(image,image.entry(),prestore.len(),meaning,&candidate).unwrap();
    let result=t.grant_frontier(&permit,1).unwrap();
    assert_eq!((result.used,result.retired,result.written_bytes,t.memory().dirty_pages(),
        t.memory().read::<1>(warm).unwrap(),t.state().rip),(1,1,1,1,[0x5a],PC+prestore.len() as u64));
    t
}

fn first_zero(t:&UserTask<'_>,address:u64)->Option<u64> {
    let evidence=t.memory().first_indexed_zero(address,1).unwrap();
    assert_eq!(evidence.covered,1);
    evidence.first
}

#[test]
fn funded_whole_store_is_atomic_on_first_denial_with_one_already_owned_page() {
    let at=STACK.end-6;
    let last=STACK.end-8;
    let (image,head,_)=image(at,true,true);
    let fault=TaskStop::Memory{rip:head+6,fault:Fault{address:STACK.end,access:Access::Write,cause:FaultCause::Unmapped}};
    let mut whole=dirty_owner(&image);
    let before=whole.memory().read::<8>(last).unwrap();
    assert_eq!(before,[7;8]);
    assert_eq!(first_zero(&whole,last),None);
    let entry=whole.state();
    let z=whole.grant_current(0,Limits{spans:0,terms:0});
    assert_eq!((z.used,z.retired,z.stop,z.preparation,z.writes,whole.state()),
        (0,0,TaskStop::Budget,Preparation::default(),WriteSeriesWork::default(),entry));
    assert_eq!((whole.memory().dirty_pages(),first_zero(&whole,last)),(1,None));
    let result=whole.grant_current(4,LIMITS);
    let prep=result.preparation.writes.unwrap();
    assert_eq!((result.used,result.retired,&result.stop,result.writes.published_chunks,result.writes.published_bytes),
        (4,3,&fault,1,4));
    let seen=whole.memory().read::<8>(last).unwrap();
    assert_eq!(seen,[7,7,0,0,0,0,7,7]);
    assert_eq!(&seen[6..],&before[6..]); // allowed bytes of the denied 8B store
    assert_eq!((whole.memory().dirty_pages(),first_zero(&whole,last)),(1,None));
    let final_state=whole.state();
    for previous in 0..=3 {
        let mut t=dirty_owner(&image);
        let a=t.grant_current(previous,LIMITS);
        assert_eq!((a.used,a.retired,a.stop),(previous,previous,TaskStop::Budget));
        assert_eq!(t.memory().read::<8>(last).unwrap(),if previous==3 {seen} else {before});
        assert_eq!((a.writes.published_bytes,t.memory().dirty_pages(),first_zero(&t,last)),
            (if previous==3 {4} else {0},1,None));
        let b=t.grant_current(4-previous,LIMITS);
        assert_eq!((a.used+b.used,a.retired+b.retired,b.stop,a.writes.published_bytes+b.writes.published_bytes,t.state()),
            (4,3,fault.clone(),4,final_state.clone()));
        assert_eq!((t.memory().read::<8>(last).unwrap(),t.memory().dirty_pages(),first_zero(&t,last)),(seen,1,None));
    }
    println!("covered first denial: start={at:#x} first_denied_byte={:#x}, used={} retired={}, committed={} pages_before/after=1/1, static_bytes={}, kernel={}",
        STACK.end,result.used,result.retired,result.writes.published_bytes,prep.source_bytes,prep.wasm_bytes);
}

#[test]
fn partial_qword_remains_nonzero_until_the_same_owner_publishes_its_other_half() {
    let last=STACK.end-8;
    let (image,head,exit)=image(last,false,true);
    let mut whole=dirty_owner(&image);
    let all=whole.grant_current(4,LIMITS); // two quiet, then two DWORD writes
    assert_eq!((all.used,all.retired,all.stop,all.writes.published_bytes,whole.memory().dirty_pages()),
        (4,4,TaskStop::Budget,8,1));
    assert_eq!((whole.memory().read::<8>(last).unwrap(),first_zero(&whole,last)),([0;8],Some(0)));
    let mut t=dirty_owner(&image);
    let one=t.grant_current(3,LIMITS);
    assert_eq!((one.used,one.retired,one.stop,t.state().rip),(3,3,TaskStop::Budget,head+6));
    assert_eq!((t.memory().read::<8>(last).unwrap(),first_zero(&t,last)),([0,0,0,0,7,7,7,7],None));
    let next=t.grant_current(1,LIMITS);
    assert_eq!((next.used,next.retired,next.stop,next.preparation,t.state()),(1,1,TaskStop::Budget,Preparation::default(),whole.state()));
    assert_eq!((t.memory().read::<8>(last).unwrap(),first_zero(&t,last),t.memory().dirty_pages()),([0;8],Some(0),1));
    let exit_cut=t.grant_current(3,LIMITS);
    assert_eq!((exit_cut.used,exit_cut.retired,exit_cut.stop,exit_cut.writes,t.state().rip),
        (3,3,TaskStop::Budget,WriteSeriesWork::default(),exit));
}

#[test]
fn existing_raw_capacity_refusal_is_not_a_guest_fault_and_split_differs() {
    let near=STACK.end-PAGE;
    let (image,head,exit)=image(near-4,true,false);
    let env=vec![b'X';PAGE as usize*2];
    let options=[env.as_slice()];
    let mut start=owner(&image,&options);
    assert_eq!(start.grant_current(2,LIMITS).retired,2);
    let state=start.state().exact().unwrap(); // actual checked prelude, not injected registers
    let code=image.executable(head,(exit-head) as usize).unwrap();
    let artifact=x86::write_series::compile(code.bytes(),head).unwrap();
    let permit=verifieder::write_series::verify(&image,head,code.bytes().len(),&artifact).unwrap();
    let mut m=Memory::prepare(&image,request(&options),1).unwrap();
    let (mut full,mut split)=(state.clone(),state.clone());
    let original=m.read::<12>(near-4).unwrap();
    let first=m.first_indexed_zero(near-8,1).unwrap();
    let second=m.first_indexed_zero(near,1).unwrap();
    assert_eq!(write_series::grant(&permit,&mut m,&mut full,2),Err(BindError::Capacity));
    assert_eq!((full,m.dirty_pages(),m.read::<12>(near-4).unwrap(),m.first_indexed_zero(near-8,1).unwrap(),m.first_indexed_zero(near,1).unwrap()),
        (state,0,original,first,second));
    let prefix=write_series::grant(&permit,&mut m,&mut split,1).unwrap();
    assert_eq!((prefix.used,prefix.retired,prefix.published_bytes,m.dirty_pages()),(1,1,4,1));
    let before=split.clone();
    assert_eq!(write_series::grant(&permit,&mut m,&mut split,1),Err(BindError::Capacity));
    let mut expected=original;
    expected[..4].fill(0);
    assert_eq!((split,m.dirty_pages(),m.read::<12>(near-4).unwrap(),m.first_indexed_zero(near,1).unwrap()),
        (before,1,expected,second));
}

#[test]
fn earlier_unbacked_store_beats_a_later_write_fault_but_not_its_own_fault() {
    let at=STACK.end-6;
    let (img,head,_)=image(at,true,false);
    let mut t=owner(&img,&[]);
    let last=STACK.end-8;
    let original=t.memory().read::<8>(last).unwrap();
    let a=t.grant_current(4,LIMITS);
    let stop=TaskStop::Outside{rip:head,reason:OutsideCurrent::WriteSeriesUnbacked{address:at}};
    assert_eq!((a.used,a.retired,a.stop,a.writes.checked_spans,a.writes.backing_pages,a.writes.published_bytes),
        (2,2,stop.clone(),1,1,0));
    assert_eq!((t.memory().dirty_pages(),t.memory().read::<8>(last).unwrap(),first_zero(&t,last)),(0,original,None));
    for s in 0..=2 {
        let mut split=owner(&img,&[]);
        let p=split.grant_current(s,LIMITS);
        assert_eq!((p.used,p.retired,p.writes),(s,s,WriteSeriesWork::default()));
        let q=split.grant_current(4-s,LIMITS);
        assert_eq!((p.used+q.used,p.retired+q.retired,q.stop,split.state(),split.memory().dirty_pages()),
            (2,2,stop.clone(),t.state(),0));
    }

    let (img,head,_)=image(STACK.end-2,true,false); // first store itself spans into denied bytes
    let mut t=owner(&img,&[]);
    let a=t.grant_current(3,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,a.writes.checked_spans,a.writes.backing_pages,t.memory().dirty_pages()),
        (3,2,TaskStop::Memory{rip:head,fault:Fault{address:STACK.end,access:Access::Write,cause:FaultCause::Unmapped}},
            1,0,0));
    assert_eq!(t.memory().read::<8>(last).unwrap(),original);
}

#[test]
fn backed_half_of_cross_page_store_remains_unchanged_on_resource_stop() {
    let next=STACK.end-PAGE;
    let (img,head,_)=source_with_first(next-2,true,&LOWER_PRESTORE,1,0x3131_3131);
    let mut t=dirty_lower_owner(&img);
    let before=t.memory().read::<4>(next-2).unwrap();
    assert_ne!(before,[0x31;4]);
    let a=t.grant_current(3,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,a.writes.checked_spans,a.writes.backing_pages,a.writes.published_chunks),
        (2,2,TaskStop::Outside{rip:head,reason:OutsideCurrent::WriteSeriesUnbacked{address:next}},1,2,0));
    assert_eq!((t.memory().read::<4>(next-2).unwrap(),t.memory().dirty_pages()),(before,1));
}

#[test]
fn resource_stop_publishes_only_preceding_stores_with_partition_invariant_debit() {
    let next=STACK.end-PAGE;
    let at=next-4;
    let (img,head,_)=source_with_first(at,true,&LOWER_PRESTORE,1,0x3131_3131);
    // We only compare covered earlier bytes and their count. The following
    // unbacked 8B store is never started or charged as a guest fault.
    let mut t=dirty_lower_owner(&img);
    let old=t.memory().read::<12>(at).unwrap();
    let a=t.grant_current(4,LIMITS);
    let out=TaskStop::Outside{rip:head+6,reason:OutsideCurrent::WriteSeriesUnbacked{address:next}};
    assert_eq!((a.used,a.retired,a.stop,a.writes),
        (3,3,out.clone(),WriteSeriesWork{checked_spans:1,backing_pages:2,published_chunks:1,published_bytes:4}));
    let mut expected=old;
    expected[..4].fill(0x31);
    assert_ne!(old,expected);
    assert_eq!((t.memory().read::<12>(at).unwrap(),t.memory().dirty_pages()),(expected,1));
    for s in 0..=3 {
        let mut split=dirty_lower_owner(&img);
        let p=split.grant_current(s,LIMITS);
        assert_eq!((p.used,p.retired,p.stop),(s,s,TaskStop::Budget));
        assert_eq!(p.writes.backing_pages,u128::from(s==3)); // next page is unfunded
        let q=split.grant_current(4-s,LIMITS);
        assert_eq!((p.used+q.used,p.retired+q.retired,q.stop,p.writes.published_bytes+q.writes.published_bytes,
            split.state(),split.memory().read::<12>(at).unwrap(),split.memory().dirty_pages()),
            (3,3,out.clone(),4,t.state(),expected,1));
    }
}

#[test]
fn standalone_verified_store_keeps_its_normal_allocation_contract() {
    let img=fixture(&PRESTORE);
    let mut t=owner(&img,&[]);
    let outside=t.grant_current(1,LIMITS);
    assert_eq!((outside.used,outside.retired,outside.stop,outside.writes,t.memory().dirty_pages()),
        (0,0,TaskStop::Outside{rip:PC,reason:OutsideCurrent::OtherEffect},WriteSeriesWork::default(),0));
    let meaning=x86::meaning(&PRESTORE,PC).unwrap();
    let candidate=compiler::compile(&x86::frontier_source(meaning).unwrap()).unwrap();
    let permit=verifieder::frontier::verify(&img,PC,PRESTORE.len(),meaning,&candidate).unwrap();
    let c=t.grant_frontier(&permit,1).unwrap();
    assert_eq!((c.used,c.retired,c.written_bytes,t.memory().dirty_pages()),(1,1,1,1));
}

#[test]
fn one_owner_publishes_a_powered_multi_lap_stripe_without_new_pages() {
    let at=STACK.end-512;
    let n=37;
    let len=(12*n) as usize;
    let (image,head,exit)=counted_image(at,true,true,n);
    let mut t=dirty_owner(&image);
    let low=t.memory().read::<1>(at-1).unwrap();
    let high=t.memory().read::<1>(at+len as u64).unwrap();
    assert!((STACK.end-PAGE..STACK.end).contains(&at));
    assert!(at+len as u64<=STACK.end);
    let pre=t.grant_current(2,LIMITS);
    assert_eq!((pre.retired,t.state().rip),(2,head));
    let paid=5*u64::from(n);
    let a=t.grant_current(paid,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,a.writes,a.work.wasm_calls,a.work.root_solves,t.state().rip),
        (paid,paid,TaskStop::Budget,WriteSeriesWork{checked_spans:1,backing_pages:1,published_chunks:1,published_bytes:len as u128},
            n.count_ones() as u128,1,exit));
    let mut expected=vec![0xff;len];
    t.memory().read_into(at,&mut expected).unwrap();
    assert_eq!(expected,vec![0;len]);
    assert_eq!((t.memory().dirty_pages(),t.memory().read::<1>(at-1).unwrap(),t.memory().read::<1>(at+len as u64).unwrap()),
        (1,low,high));
    let final_state=t.state();
    for s in [0,1,2,4,5,84,paid-1,paid] {
        let mut j=dirty_owner(&image);
        assert_eq!(j.grant_current(2,LIMITS).retired,2);
        let h=j.grant_current(s,LIMITS);
        let k=j.grant_current(paid-s,LIMITS);
        let mut bytes=vec![0xff;len];
        j.memory().read_into(at,&mut bytes).unwrap();
        assert_eq!((h.retired+k.retired,h.writes.published_bytes+k.writes.published_bytes,j.state(),bytes,j.memory().dirty_pages()),
            (paid,len as u128,final_state.clone(),expected.clone(),1));
    }
    let after=t.grant_current(1,LIMITS);
    assert!(matches!(after.stop,TaskStop::Outside{rip,reason:OutsideCurrent::Code(_)} if rip==exit));
    assert_eq!((after.used,after.retired,after.writes,t.state()),(0,0,WriteSeriesWork::default(),final_state));
    println!("powered stripe: L=5 n={n} retired={paid} bytes={len} permission_queries={} chunks={} transfers={} roots={} dirty=1",
        a.writes.checked_spans,a.writes.published_chunks,a.work.wasm_calls,a.work.root_solves);
}
