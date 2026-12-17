use std::{num::NonZeroU64, ops::Range};

use sods_verifieder::{
    compiler::{compile,elf::Image,x86::{self,Flow}},
    execution::{
        initial_stack::{AuxInputs,Request},
        memory::{Access,Fault,FaultCause,Memory},
        x86::{FrontierGrantError,FrontierStop,grant_frontier},
    },
    verifieder::frontier::{self,FrontierError},
};

mod scan_fixture;
use scan_fixture::{ENTRY,SCAN_BYTES,fixture};
const TARGET:u64=0x404000;
const STACK:Range<u64>=0x7000_0000..0x7000_2000;
const CALL:[u8;5]=[0xe8,0xfb,0x2f,0,0];


fn request()->Request<'static> {
    Request {stack:STACK,argv:&[b"test"],environment:&[],executable_name:b"test",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}}
}

fn checked(image:&Image,n:usize)->frontier::Checked<'_> {
    let m=x86::meaning(image.entry_code(n).unwrap().bytes(),ENTRY).unwrap();
    let art=compile(&x86::frontier_source(m).unwrap()).unwrap();
    frontier::verify(image,ENTRY,n,m,&art).unwrap()
}

#[test]
fn call_commits_one_funded_effect_without_prefetching_its_destination() {
    let image=fixture(&CALL);
    let action=checked(&image,CALL.len());
    assert_eq!(action.meaning().successor(0),Some(TARGET));
    assert!(action.wasm_bytes().starts_with(b"\0asm"));
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    assert_eq!(memory.check(TARGET,1,Access::Execute).unwrap_err().cause,FaultCause::Unmapped);
    let mut state=memory.initial_state();
    state.gpr[0]=0x33445566;
    state.rflags=0x8d7;
    let old=state.clone();
    let zero=grant_frontier(&action,&mut memory,&mut state,0).unwrap();
    assert_eq!((zero.stop,zero.used,zero.retired,zero.work.wasm_calls),(FrontierStop::Budget,0,0,0));
    assert_eq!(state,old);
    assert_eq!(memory.dirty_pages(),0);
    let funded=grant_frontier(&action,&mut memory,&mut state,1).unwrap();
    assert_eq!((funded.stop,funded.used,funded.retired,funded.work.wasm_calls),
        (FrontierStop::Continue,1,1,1));
    assert_eq!(u64::from_le_bytes(memory.read::<8>(old.gpr[4]-8).unwrap()),ENTRY+5);
    let mut expect=old;
    expect.rip=TARGET;
    expect.gpr[4]-=8;
    assert_eq!(state,expect);
    assert_eq!(grant_frontier(&action,&mut memory,&mut state,1),
        Err(FrontierGrantError::WrongRip{expected:ENTRY,actual:TARGET}));
}

#[test]
fn fault_precedes_publication_and_capacity_is_not_a_guest_fault() {
    let image=fixture(&CALL);
    let call=checked(&image,CALL.len());
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    memory.write_exact(STACK.end-4,&[7,8,9,10]).unwrap();
    let mut state=memory.initial_state();
    state.gpr[4]=STACK.end+4;
    let original=state.clone();
    let cut=grant_frontier(&call,&mut memory,&mut state,1).unwrap();
    assert_eq!((cut.stop,cut.used,cut.retired,cut.work.wasm_calls),
        (FrontierStop::Memory(Fault{address:STACK.end,access:Access::Write,cause:FaultCause::Unmapped}),1,0,1));
    assert_eq!(state,original);
    assert_eq!(memory.read::<4>(STACK.end-4).unwrap(),[7,8,9,10]);
    let mut limited=Memory::prepare(&image,request(),0).unwrap();
    let mut state=limited.initial_state();
    let original=state.clone();
    assert_eq!(grant_frontier(&call,&mut limited,&mut state,1),Err(FrontierGrantError::Capacity));
    assert_eq!(state,original);
    assert_eq!(limited.dirty_pages(),0);
}

#[test]
fn exact_bytes_artifact_and_owner_are_checked_before_any_mutation() {
    let image=fixture(&CALL);
    let other=fixture(&CALL);
    let mut other_mem=Memory::prepare(&other,request(),2).unwrap();
    let mut state=other_mem.initial_state();
    let call=checked(&image,CALL.len());
    assert_eq!(grant_frontier(&call,&mut other_mem,&mut state,1),Err(FrontierGrantError::WrongCodeOwner));
    assert_eq!(other_mem.dirty_pages(),0);
    let m=call.meaning();
    let art=compile(&x86::frontier_source(m).unwrap()).unwrap();
    let changed=x86::Meaning {flow:Flow::Direct(TARGET+1),..m};
    assert!(matches!(frontier::verify(&image,ENTRY,CALL.len(),changed,&art),Err(FrontierError::Candidate)));
    let mut corrupt=art;
    corrupt.kernel.extend_from_slice(&[0,2,1,120]); // Valid inert custom section, not the checked code.
    assert!(matches!(frontier::verify(&image,ENTRY,CALL.len(),m,&corrupt),Err(FrontierError::Transfer(_))));
}

#[test]
fn jump_uses_the_same_transfer_and_neither_reads_nor_writes_stack() {
    let image=fixture(&[0xeb,0xfe]);
    let j=checked(&image,2);
    let mut memory=Memory::prepare(&image,request(),0).unwrap();
    let mut state=memory.initial_state();
    state.gpr[4]=u64::MAX; // It is not used by a jump.
    let before=state.clone();
    let cut=grant_frontier(&j,&mut memory,&mut state,1).unwrap();
    assert_eq!((cut.stop,cut.used,cut.retired,cut.work.wasm_calls),(FrontierStop::Continue,1,1,1));
    assert_eq!(state,before);
    assert_eq!(memory.dirty_pages(),0);
}

#[test]
fn mov_uses_the_current_owner_response_at_each_width_and_never_reuses_old_read() {
    for (wire,width) in [(&[0x66,0x8b,0x07][..],16),(&[0x8b,0x07],32),(&[0x48,0x8b,0x07],64)] {
        let image=fixture(wire);
        let load=checked(&image,wire.len());
        let mut memory=Memory::prepare(&image,request(),2).unwrap();
        let address=STACK.start+401;
        for input in [0xf00d_face_0123_4567u64,0x9876_abc0_ffff_0000] {
            memory.write_exact(address,&input.to_le_bytes()).unwrap();
            let mut state=memory.initial_state();
            let old=0xdeaf_dead_beef_feedu64;
            state.gpr[0]=old;
            state.gpr[7]=address;
            state.rflags=0xa07;
            let before=state.clone();
            let x=grant_frontier(&load,&mut memory,&mut state,1).unwrap();
            assert_eq!((x.used,x.retired,x.read_bytes,x.written_bytes,x.work.wasm_calls),
                (1,1,width/8,0,2));
            let mut expect=before;
            expect.rip+=wire.len() as u64;
            expect.gpr[0]=match width {
                16=>(old&!0xffff)|(input&0xffff),
                32=>input&0xffffffff,
                64=>input,
                _=>unreachable!(),
            };
            assert_eq!(state,expect);
        }
    }
}

#[test]
fn failed_read_commits_neither_destination_nor_result_projection() {
    let image=fixture(&[0x8b,0x07]);
    let load=checked(&image,2);
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    let mut state=memory.initial_state();
    state.gpr[7]=STACK.end-2;
    state.gpr[0]=0xfeed_abcd;
    let before=state.clone();
    let x=grant_frontier(&load,&mut memory,&mut state,1).unwrap();
    assert_eq!((x.stop,x.used,x.retired,x.read_bytes,x.work.wasm_calls),
        (FrontierStop::Memory(Fault{address:STACK.end,access:Access::Read,cause:FaultCause::Unmapped}),
            1,0,0,1));
    assert_eq!(state,before);
}

#[test]
fn store_projects_prestate_alias_and_only_writes_authorized_width() {
    let cases=[
        (&[0x66,0x89,0x00][..],0u64,2usize,true),
        (&[0x89,0x00],0,4,true),
        (&[0x48,0x89,0x00],0,8,true),
        (&[0x48,0xc7,0x00,0x00,0x00,0x00,0x80],0xffff_ffff_8000_0000,8,false),
    ];
    for (wire,data,width,alias) in cases {
        let image=fixture(wire);
        let store=checked(&image,wire.len());
        let mut memory=Memory::prepare(&image,request(),2).unwrap();
        let address=STACK.start+153;
        memory.write_exact(address-1,&[0x5a;10]).unwrap();
        let mut state=memory.initial_state();
        state.gpr[0]=address;
        let before=state.clone();
        let x=grant_frontier(&store,&mut memory,&mut state,1).unwrap();
        assert_eq!((x.used,x.retired,x.read_bytes,x.written_bytes,x.work.wasm_calls),
            (1,1,0,width as u8,1));
        let data=if alias {address} else {data};
        let got=memory.read::<10>(address-1).unwrap();
        assert_eq!(&got[1..1+width],&data.to_le_bytes()[..width]);
        assert!(got[..1].iter().chain(&got[1+width..]).all(|&b|b==0x5a));
        assert_eq!((state.rip,state.gpr,state.rflags),(ENTRY+wire.len() as u64,before.gpr,before.rflags));
    }
}

#[test]
fn live_flag_conditions_select_exact_control_without_speculative_fetch() {
    for condition in 0..16u8 {
        for wire in [vec![0x70+condition,0x22],vec![0x0f,0x80+condition,0x22,0,0,0]] {
            let image=fixture(&wire);
            let branch=checked(&image,wire.len());
            assert!(matches!(branch.meaning().flow,Flow::Conditional{..}));
            let mut memory=Memory::prepare(&image,request(),0).unwrap();
            for mask in 0..32u64 {
                let (cf,zf,of,sf,pf)=(mask&1!=0,mask&2!=0,mask&4!=0,mask&8!=0,mask&16!=0);
                let mut state=memory.initial_state();
                state.rflags=2|u64::from(cf)|(u64::from(pf)<<2)|(u64::from(zf)<<6)
                    |(u64::from(sf)<<7)|(u64::from(of)<<11)|((mask&1)<<4);
                let wanted=match condition {
                    0=>of,1=>!of,2=>cf,3=>!cf,4=>zf,5=>!zf,6=>cf||zf,7=>!cf&&!zf,
                    8=>sf,9=>!sf,10=>pf,11=>!pf,
                    12=>sf!=of,13=>sf==of,14=>zf||sf!=of,15=>!zf&&sf==of,_=>unreachable!(),
                };
                let mut expect=state.clone();
                let zero=grant_frontier(&branch,&mut memory,&mut state,0).unwrap();
                assert_eq!((zero.used,zero.retired,zero.stop),(0,0,FrontierStop::Budget));
                assert_eq!(state,expect);
                let cut=grant_frontier(&branch,&mut memory,&mut state,1).unwrap();
                expect.rip+=wire.len() as u64+if wanted {0x22} else {0};
                assert_eq!((cut.used,cut.retired,cut.stop,cut.read_bytes,cut.written_bytes),
                    (1,1,FrontierStop::Continue,0,0));
                assert_eq!(state,expect);
                assert_eq!(memory.dirty_pages(),0);
            }
        }
    }
}

const SCAN_PC:[u64;6]=[ENTRY,ENTRY+5,ENTRY+8,ENTRY+12,ENTRY+15,ENTRY+17];

fn checked_scan<'a>(image:&'a Image,bytes:&[u8])->sods_verifieder::verifieder::read_series::Checked<'a> {
    use sods_verifieder::verifieder::read_series;
    let artifact=x86::read_series::compile(bytes,ENTRY).unwrap();
    read_series::verify(image,ENTRY,bytes.len(),&artifact).unwrap()
}

fn ref_scan(
    memory:&Memory<'_>,state:&mut sods_verifieder::execution::x86::State,fuel:u64,
)->(u64,u64,u64,sods_verifieder::execution::read_series::Stop) {
    use sods_verifieder::execution::read_series::Stop;
    let mut probes=0;
    for retire in 0..fuel {
        let mut j=SCAN_PC.iter().position(|&x|x==state.rip).unwrap();
        match j {
            0=>{
                let address=state.gpr[7].wrapping_add(state.gpr[0].wrapping_mul(8)).wrapping_add(8);
                probes+=1;
                match memory.read::<8>(address) {
                    Err(fault)=>return (retire+1,retire,probes,Stop::Memory(fault)),
                    Ok(bytes)=>state.gpr[8]=u64::from_le_bytes(bytes),
                }
            }
            1=>state.gpr[2]=state.gpr[0],
            2=>{
                let before=state.gpr[0];
                let r=before.wrapping_add(1);
                state.gpr[0]=r;
                state.rflags=(state.rflags&!0x8d5)|u64::from(before==u64::MAX)
                    |(u64::from((r as u8).count_ones()%2==0)<<2)
                    |(u64::from(before&15==15)<<4)|(u64::from(r==0)<<6)
                    |((r>>63)<<7)|(u64::from(before==i64::MAX as u64)<<11);
            }
            3=>{
                let r=state.gpr[8];
                state.rflags=(state.rflags&!0x8c5)|(u64::from((r as u8).count_ones()%2==0)<<2)
                    |(u64::from(r==0)<<6)|((r>>63)<<7);
            }
            4 if state.rflags&64==0=>j=usize::MAX,
            4=>{
                state.rip=SCAN_PC[5];
                return (retire+1,retire+1,probes,Stop::Fallthrough);
            }
            _=>unreachable!(),
        }
        state.rip=SCAN_PC[j.wrapping_add(1)];
    }
    (fuel,fuel,probes,Stop::Budget)
}

#[test]
fn derived_read_series_preserves_first_stop_every_cut_and_interior_rebind() {
    use sods_verifieder::execution::read_series::{self,Stop};
    let image=fixture(&SCAN_BYTES);
    let checked=checked_scan(&image,&SCAN_BYTES);
    assert_eq!(checked.stride(),8);
    for memory_words in [
        [0,2,9,0,1], [3,5,0,0,2], [0x8000000000000000,3,1,9,0], [1,3,8,7,0],
    ] {
        let mut memory=Memory::prepare(&image,request(),2).unwrap();
        let base=STACK.end-40;
        for (i,word) in memory_words.into_iter().enumerate() {
            memory.write_exact(base+8*i as u64,&u64::to_le_bytes(word)).unwrap();
        }
        for entry in 0..5 {
            for fuel in 0..=30u64 {
                for zf in [0,64] {
                    let mut state=memory.initial_state();
                    state.rip=SCAN_PC[entry];
                    state.gpr[0]=0;
                    state.gpr[7]=base-8;
                    state.gpr[8]=0xdead;
                    state.rflags|=zf;
                    let mut want=state.clone();
                    let reference=ref_scan(&memory,&mut want,fuel);
                    let out=read_series::grant(&checked,&memory,&mut state,fuel).unwrap();
                    assert_eq!((out.used,out.retired,out.probes,out.stop),reference,"entry={entry},fuel={fuel}");
                    assert_eq!(state.rip,want.rip);
                    assert_eq!(state.gpr,want.gpr);
                    assert_eq!(state.rflags&!out.undefined_rflags,want.rflags&!out.undefined_rflags);
                    if fuel==0 {assert_eq!(out.work.wasm_calls,0);}
                    if out.stop==Stop::Fallthrough {assert!(out.used<=fuel);}
                }
            }
        }
    }
}

#[test]
fn exact_first_denial_and_large_scan_count_only_data_probes() {
    use sods_verifieder::execution::read_series::{self,Stop};
    let image=fixture(&SCAN_BYTES);
    let checked=checked_scan(&image,&SCAN_BYTES);
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    memory.write_exact(STACK.end-16,&[0xff;16]).unwrap();
    let mut fault=memory.initial_state();
    fault.gpr[7]=STACK.end-24;
    let mut want=fault.clone();
    let expected=ref_scan(&memory,&mut want,40);
    let out=read_series::grant(&checked,&memory,&mut fault,40).unwrap();
    assert_eq!((out.used,out.retired,out.probes,out.stop),expected);
    assert_eq!((out.used,out.retired,out.probes),(11,10,3));
    assert_eq!(fault.rip,ENTRY);
    assert_eq!(fault.gpr,want.gpr);
    let mut words=vec![0xff;511*8];
    words.extend([0;8]);
    memory.write_exact(STACK.start+32,&words).unwrap();
    let mut state=memory.initial_state();
    state.gpr[7]=STACK.start+24;
    let out=read_series::grant(&checked,&memory,&mut state,u64::MAX).unwrap();
    assert_eq!((out.used,out.retired,out.probes,out.stop),(2560,2560,512,Stop::Fallthrough));
    assert_eq!((state.rip,state.gpr[0],state.gpr[2],state.gpr[8]),(ENTRY+17,512,511,0));
    assert!(out.work.wasm_calls<=3); // one power, one response insertion
}

#[test]
fn two_coefficient_failures_are_not_mislabeled_as_hardware_faults() {
    use sods_verifieder::verifieder::read_series::{self,SeriesError};
    for (middle,address) in [([0x4c,0x89,0xc0],true),([0x4c,0x01,0xc2],false)] {
        let mut bytes=SCAN_BYTES;
        bytes[5..8].copy_from_slice(&middle);
        let image=fixture(&bytes);
        let a=x86::read_series::compile(&bytes,ENTRY).unwrap();
        let failed=read_series::verify(&image,ENTRY,bytes.len(),&a).err().unwrap();
        if address {
            assert_eq!(failed,SeriesError::AddressDependsOnReply{coefficient:8});
        } else {
            assert_eq!(failed,SeriesError::LastReadEscapes{lane:2,coefficient:1});
        }
    }
}

#[test]
fn exact_stack_index_removed_probes_not_retirements_and_tracks_live_writes() {
    use sods_verifieder::execution::read_series::{self,Stop};
    let image=fixture(&SCAN_BYTES);
    let checked=checked_scan(&image,&SCAN_BYTES);
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    let begin=memory.initial_state().gpr[4];
    let mut bytes=[0xab;64];
    bytes[24..32].fill(0);
    bytes[48..56].fill(0);
    memory.write_exact(begin,&bytes).unwrap();
    let mut start=memory.initial_state();
    start.gpr[7]=begin-8;
    for (zero,fuel) in [(3,16),(3,20),(3,22),(3,u64::MAX),(6,31),(6,35),(6,u64::MAX)] {
        if zero==6 {memory.write_exact(begin+24,&1u64.to_le_bytes()).unwrap();}
        let mut want=start.clone();
        let expected=ref_scan(&memory,&mut want,fuel);
        let mut got=start.clone();
        let cut=read_series::grant(&checked,&memory,&mut got,fuel).unwrap();
        assert_eq!((cut.used,cut.retired,cut.probes,cut.stop),expected);
        assert_eq!(got.gpr,want.gpr);
        assert_eq!(got.rip,want.rip);
        assert_eq!(got.rflags&!cut.undefined_rflags,want.rflags&!cut.undefined_rflags);
        assert_eq!(cut.data.index_queries,1);
        assert_eq!(cut.data.indexed_words,zero+1);
        assert_eq!(cut.data.owner_reads,u64::from(cut.stop==Stop::Budget));
    }
}

mod write_fixture;
use write_fixture::WRITE_BYTES;
const WRITE_PC:[u64;6]=[ENTRY,ENTRY+7,ENTRY+11,ENTRY+19,ENTRY+22,ENTRY+24];

fn checked_writer(image:&Image)->sods_verifieder::verifieder::write_series::Checked<'_> {
    let candidate=x86::write_series::compile(&WRITE_BYTES,ENTRY).unwrap();
    sods_verifieder::verifieder::write_series::verify(image,ENTRY,WRITE_BYTES.len(),&candidate).unwrap()
}

fn ref_writer(
    m:&mut Memory<'_>,state:&mut sods_verifieder::execution::x86::State,budget:u64,
)->(u64,u64,u64,sods_verifieder::execution::write_series::Stop) {
    use sods_verifieder::execution::write_series::Stop;
    let mut written=0;
    let flags=|entry:u64,a:u64,b:u64,r:u64,sub:bool|{
        let carry=if sub {a<b} else {r<a};
        let aux=if sub {a&15<b&15} else {(a&15)+(b&15)>=16};
        let overflow=if sub {((a as i64) as i128-(b as i64) as i128)!=((r as i64) as i128)}
            else {((a as i64) as i128+(b as i64) as i128)!=((r as i64) as i128)};
        (entry&!0x8d5)|u64::from(carry)|(u64::from((r as u8).count_ones()%2==0)<<2)
            |(u64::from(aux)<<4)|(u64::from(r==0)<<6)|((r>>63)<<7)|(u64::from(overflow)<<11)
    };
    for paid in 0..budget {
        let mut j=WRITE_PC.iter().position(|&p|p==state.rip).unwrap();
        match j {
            0|2=>{
                let address=state.gpr[2].wrapping_sub(if j==2 {8} else {0});
                match m.write_exact(address,&[0;8]) {
                    Ok(())=>written+=8,
                    Err(sods_verifieder::execution::memory::WriteError::Fault(fault))=>
                        return (paid+1,paid,written,Stop::Memory(fault)),
                    Err(e)=>panic!("test fixture had capacity: {e:?}"),
                }
            }
            1=>{
                let a=state.gpr[2];
                let r=a.wrapping_add(16);
                state.gpr[2]=r;
                state.rflags=flags(state.rflags,a,16,r,false);
            }
            3=>{
                let a=state.gpr[2];
                let b=state.gpr[0];
                state.rflags=flags(state.rflags,a,b,a.wrapping_sub(b),true);
            }
            4 if state.rflags&64==0=>j=usize::MAX,
            4=>{
                state.rip=WRITE_PC[5];
                return (paid+1,paid+1,written,Stop::Fallthrough);
            }
            _=>unreachable!(),
        }
        state.rip=WRITE_PC[j.wrapping_add(1)];
    }
    (budget,budget,written,Stop::Budget)
}

#[test]
fn write_stripe_keeps_actual_bytes_every_cut_and_arbitrary_interiors() {
    use sods_verifieder::execution::write_series;
    let image=fixture(&WRITE_BYTES);
    let plan=checked_writer(&image);
    assert_eq!(plan.stripe(),Some(&[0;16][..]));
    for p in [STACK.start+40,STACK.end-28,STACK.end-4] {
        for first in 0..5 {
            for budget in 0..=26 {
                let mut actual=Memory::prepare(&image,request(),2).unwrap();
                let mut reference=Memory::prepare(&image,request(),2).unwrap();
                for m in [&mut actual,&mut reference] {
                    m.write_exact(STACK.start,&[0x7a;192]).unwrap();
                    m.write_exact(STACK.end-128,&[0x7a;128]).unwrap();
                }
                let mut state=actual.initial_state();
                state.rip=WRITE_PC[first];
                state.gpr[2]=p;
                state.gpr[0]=p+48;
                state.rflags=0x203;
                let mut want=state.clone();
                let expected=ref_writer(&mut reference,&mut want,budget);
                let got=write_series::grant(&plan,&mut actual,&mut state,budget).unwrap();
                assert_eq!((got.used,got.retired,got.published_bytes,got.stop),expected,
                    "address={p:#x}, entry={first}, budget={budget}");
                assert_eq!(state,want);
                assert_eq!(actual.read::<192>(STACK.start).unwrap(),reference.read::<192>(STACK.start).unwrap());
                assert_eq!(actual.read::<128>(STACK.end-128).unwrap(),reference.read::<128>(STACK.end-128).unwrap());
                if first==0 {assert!(got.published_chunks<=1&&got.checked_spans<=1);}
            }
        }
    }
}

#[test]
fn write_series_huge_fuel_does_not_materialize_guest_trip_and_denied_store_is_whole() {
    use sods_verifieder::execution::write_series::{self,Stop};
    let image=fixture(&WRITE_BYTES);
    let plan=checked_writer(&image);
    let base=STACK.end-20;
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    memory.write_exact(base,&[0x55;20]).unwrap();
    let mut state=memory.initial_state();
    state.gpr[2]=base;
    state.gpr[0]=base+1; // No root of the +16 guard; memory is first.
    let out=write_series::grant(&plan,&mut memory,&mut state,u64::MAX).unwrap();
    assert_eq!((out.used,out.retired,out.published_bytes,out.published_chunks,out.checked_spans),(6,5,16,1,1));
    assert_eq!(out.stop,Stop::Memory(Fault{address:STACK.end,access:Access::Write,cause:FaultCause::Unmapped}));
    let bytes=memory.read::<20>(base).unwrap();
    assert!(bytes[..16].iter().all(|&x|x==0));
    assert_eq!(bytes[16..],[0x55;4]);
    assert_eq!((state.rip,state.gpr[2]),(ENTRY,base+16));
}

#[test]
fn write_series_broad_candidate_rejects_wrong_geometry_and_capacity_is_atomic() {
    use sods_verifieder::{execution::write_series,verifieder::write_series::{self as proof,SeriesError}};
    let mut overlapping=WRITE_BYTES;
    overlapping[14]=0xf0; // Two writes cover same bytes; not this contiguous representation.
    let image=fixture(&overlapping);
    let artifact=x86::write_series::compile(&overlapping,ENTRY).unwrap();
    assert!(matches!(proof::verify(&image,ENTRY,overlapping.len(),&artifact),
        Err(SeriesError::NonContiguous{at:2,..})));
    let image=fixture(&WRITE_BYTES);
    let plan=checked_writer(&image);
    let mut memory=Memory::prepare(&image,request(),0).unwrap();
    let mut state=memory.initial_state();
    state.gpr[2]=STACK.start+16;
    state.gpr[0]=STACK.start+32;
    let before=state.clone();
    assert_eq!(write_series::grant(&plan,&mut memory,&mut state,5),Err(write_series::BindError::Capacity));
    assert_eq!(state,before);
    assert_eq!(memory.dirty_pages(),0);
}

#[test]
fn indirect_target_is_projected_from_the_live_operand_without_destination_fetch() {
    for (wire,register) in [(&[0xff,0xe0][..],Some(0)),(&[0x41,0xff,0xe4],Some(12)),(&[0xff,0x27],None)] {
        let image=fixture(wire);
        let jump=checked(&image,wire.len());
        assert_eq!(jump.meaning().successor(0),None);
        let mut mem=Memory::prepare(&image,request(),2).unwrap();
        let data=STACK.start+0x300;
        let mut live=mem.initial_state();
        live.rflags=0xad7;
        live.gpr[7]=data;
        live.gpr[4]=u64::MAX;
        for target in [0x408110,0x500101,ENTRY] {
            let mut x=live.clone();
            if let Some(reg)=register {x.gpr[reg]=target;}
            else {mem.write_exact(data,&target.to_le_bytes()).unwrap();}
            let before=x.clone();
            let c=grant_frontier(&jump,&mut mem,&mut x,0).unwrap();
            assert_eq!((c.used,c.retired,c.read_bytes,c.work.wasm_calls),(0,0,0,0));
            assert_eq!(x,before);
            let c=grant_frontier(&jump,&mut mem,&mut x,1).unwrap();
            assert_eq!((c.used,c.retired,c.read_bytes,c.written_bytes,c.stop),
                (1,1,if register.is_some(){0}else{8},0,FrontierStop::Continue));
            assert_eq!(x,sods_verifieder::execution::x86::State{rip:target,..before});
        }
        let mut x=live.clone();
        if let Some(reg)=register {x.gpr[reg]=1<<63;}
        else {mem.write_exact(data,&(1u64<<63).to_le_bytes()).unwrap();}
        let before=x.clone();
        assert_eq!(grant_frontier(&jump,&mut mem,&mut x,1),
            Err(FrontierGrantError::OutsideControlTarget{rip:1<<63}));
        assert_eq!(x,before);
        if register.is_none() {
            x.gpr[7]=STACK.end-4;
            let before=x.clone();
            let fault=grant_frontier(&jump,&mut mem,&mut x,1).unwrap();
            assert_eq!((fault.stop,fault.used,fault.retired,fault.read_bytes),
                (FrontierStop::Memory(Fault{address:STACK.end,access:Access::Read,cause:FaultCause::Unmapped}),1,0,0));
            assert_eq!(x,before);
        }
    }
}

#[test]
fn stack_source_and_update_observe_one_prestate_even_when_they_alias() {
    let code=[0x54,0x5c,0x41,0x50,0x41,0x59]; // PUSH RSP; POP RSP; PUSH R8; POP R9
    let image=fixture(&code);
    let checked_at=|off:usize,size:usize|{
        let pc=ENTRY+off as u64;
        let m=x86::meaning(&code[off..off+size],pc).unwrap();
        let artifact=compile(&x86::frontier_source(m).unwrap()).unwrap();
        frontier::verify(&image,pc,size,m,&artifact).unwrap()
    };
    let mut mem=Memory::prepare(&image,request(),2).unwrap();
    let mut state=mem.initial_state();
    let base=STACK.start+0x400;
    state.gpr[4]=base;
    state.gpr[8]=0xfedcba98_76543210;
    state.rflags=0xad7;
    let push=checked_at(0,1);
    let pop=checked_at(1,1);
    let push8=checked_at(2,2);
    let pop9=checked_at(4,2);
    let before=state.clone();
    let once=grant_frontier(&push,&mut mem,&mut state,1).unwrap();
    assert_eq!((once.used,once.retired,once.written_bytes,state.gpr[4]),(1,1,8,base-8));
    assert_eq!(u64::from_le_bytes(mem.read::<8>(base-8).unwrap()),base);
    let new=base+0x27;
    mem.write_exact(base-8,&new.to_le_bytes()).unwrap();
    let twice=grant_frontier(&pop,&mut mem,&mut state,1).unwrap();
    assert_eq!((twice.used,twice.retired,twice.read_bytes,state.gpr[4]),(1,1,8,new));
    let p8=grant_frontier(&push8,&mut mem,&mut state,1).unwrap();
    assert_eq!((p8.written_bytes,state.gpr[4]),(8,new-8));
    assert_eq!(u64::from_le_bytes(mem.read::<8>(new-8).unwrap()),before.gpr[8]);
    let p9=grant_frontier(&pop9,&mut mem,&mut state,1).unwrap();
    assert_eq!((p9.read_bytes,state.gpr[4],state.gpr[9]),(8,new,before.gpr[8]));
    assert_eq!((state.rip,state.rflags),(ENTRY+6,before.rflags));
    let mut x=before;
    x.rip=ENTRY+1;x.gpr[4]=STACK.end-4;
    let before=x.clone();
    let fault=grant_frontier(&pop,&mut mem,&mut x,1).unwrap();
    assert_eq!((fault.stop,fault.used,fault.retired),
        (FrontierStop::Memory(Fault{address:STACK.end,access:Access::Read,cause:FaultCause::Unmapped}),1,0));
    assert_eq!(x,before);
}
