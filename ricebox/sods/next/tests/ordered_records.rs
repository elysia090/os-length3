mod ordered_records_fixture;
mod x86_reference;
use x86_reference::flags;
use ordered_records_fixture::{CODE,HEAD,LO,TABLE,image};
use sods_verifieder::{
    compiler::{elf::Image,x86::ordered_records as source},
    execution::{
        initial_stack::{AuxInputs,Request},memory::{Access,Fault,FaultCause,Memory,WriteError},
        ordered_records::{self as run,Cut,DataScope,Stop},x86::State,
    },
    verifieder::ordered_records as check,
};
use std::num::NonZeroU64;
const SINK:u64=0x70000200;
const BIAS:u64=0x400000;

fn owner(image:&Image)->Memory<'_> {
    Memory::prepare(image,Request{stack:0x70000000..0x70002000,argv:&[b"r"],
        environment:&[],executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}
fn verified<'a>(image:&'a Image,wire:&[u8])->check::Checked<'a> {
    let a=source::compile(wire,LO,HEAD).unwrap();
    check::verify(image,LO,wire.len(),HEAD,&a).unwrap()
}
fn start(table:u64,n:u64)->State {
    let mut x=State{rip:HEAD,gpr:[0xdeadcafe;16],rflags:0xad7};
    x.gpr[0]=24*n;x.gpr[10]=table+24*n;x.gpr[2]=BIAS;x
}

fn reference(mem:&mut Memory<'_>, state:&mut State,fuel:u64)->Cut {
    let mut r=Cut{used:0,retired:0,records:0,reads:0,writes:0,unique_writes:0,
        work:Default::default(),stop:Stop::Budget,undefined_rflags:0};
    let mut addresses=std::collections::BTreeSet::new();
    while r.used<fuel {
        let x=&mut *state;
        r.used+=1;
        let mut read=|address|{r.reads+=1;mem.read::<8>(address).map(u64::from_le_bytes)};
        let fault=match x.rip-LO {
            0=>{
                x.rflags=flags(x.rflags,x.gpr[0],24,64,true,false);r.undefined_rflags=0;
                x.gpr[0]=x.gpr[0].wrapping_sub(24);r.records+=1;x.rip=HEAD;None
            }
            4=>{x.rflags=flags(x.rflags,x.gpr[0],x.gpr[0],64,false,true);r.undefined_rflags=16;x.rip+=3;None}
            7=>{if x.rflags&64!=0 {r.stop=Stop::ScopeEnd;x.rip=LO+47;}else{x.rip+=2;}None}
            9=>{x.gpr[6]=x.gpr[10];x.rip+=3;None}
            12=>{x.rflags=flags(x.rflags,x.gpr[6],x.gpr[0],64,true,false);r.undefined_rflags=0;
                x.gpr[6]=x.gpr[6].wrapping_sub(x.gpr[0]);x.rip+=3;None}
            15=>match read(x.gpr[6]+8) {Ok(v)=>{x.gpr[1]=v;x.rip+=4;None},Err(f)=>Some(f)},
            19=>{x.rflags=flags(x.rflags,x.gpr[1],0x7fff_ffff,32,false,true);r.undefined_rflags=16;
                x.gpr[1]&=0x7fff_ffff;x.rip+=6;None}
            25=>{x.rflags=flags(x.rflags,x.gpr[1],8,64,true,false);r.undefined_rflags=0;x.rip+=4;None}
            29=>{x.rip=if x.rflags&64!=0 {x.rip+2} else {LO};None}
            31=>match read(x.gpr[6]+16) {Ok(v)=>{x.gpr[11]=v;x.rip+=4;None},Err(f)=>Some(f)},
            35=>match read(x.gpr[6]) {Ok(v)=>{x.gpr[1]=v;x.rip+=3;None},Err(f)=>Some(f)},
            38=>{x.rflags=flags(x.rflags,x.gpr[11],x.gpr[2],64,false,false);r.undefined_rflags=0;
                x.gpr[11]=x.gpr[11].wrapping_add(x.gpr[2]);x.rip+=3;None}
            41=>{let address=x.gpr[1].wrapping_add(x.gpr[2]);
                match mem.write_exact(address,&x.gpr[11].to_le_bytes()) {
                    Ok(())=>{r.writes+=1;addresses.insert(address);x.rip+=4;None},
                    Err(WriteError::Fault(f))=>Some(f),_=>panic!("fixture capacity"),
                }}
            45=>{x.rip=LO;None}
            _=>panic!("unexpected RIP"),
        };
        if let Some(f)=fault {r.stop=Stop::Memory(f);break;}
        r.retired+=1;
        if r.stop==Stop::ScopeEnd {break;}
    }
    r.unique_writes=addresses.len();
    r
}

fn compare(plan:&check::Checked<'_>,image:&Image,initial:State,fuel:u64) {
    let mut expected=owner(image);
    let mut actual=owner(image);
    let mut a=initial.clone();let mut b=initial;
    let want=reference(&mut expected,&mut a,fuel);
    let got=run::grant(plan,&mut actual,&mut b,fuel).unwrap();
    assert_eq!(Cut{work:Default::default(),..got},want,"at fuel {fuel}");
    a.rflags&=!want.undefined_rflags;b.rflags&=!want.undefined_rflags;
    assert_eq!(a,b,"at fuel {fuel}");
    assert_eq!(expected.read::<64>(SINK),actual.read::<64>(SINK),"at fuel {fuel}");
}

fn init(table:u64,rows:&[[u64;3]])->Vec<(u64,u64)> {
    rows.iter().flatten().copied().enumerate().map(|(i,v)|(table+i as u64*8,v)).collect()
}

#[test]
fn mixed_weighted_cuts_restore_latest_live_lanes_and_ordered_memory() {
    for rows in [
        [[SINK-BIAS,9,0x10],[SINK-BIAS+4,8,0x20],[SINK-BIAS,8,0x30],[SINK-BIAS+4,0x1_0000_0008,0x40]],
        [[SINK-BIAS,8,0x10],[SINK-BIAS,9,0x20],[SINK-BIAS+4,8,0x30],[SINK-BIAS+8,0x7fff_ffff,0x40]],
        [[SINK-BIAS,9,0x10],[SINK-BIAS,9,0x20],[SINK-BIAS,9,0x30],[SINK-BIAS,9,0x40]],
    ] {
        let image=image(&CODE,&init(TABLE,&rows));
        let p=verified(&image,&CODE);
        for n in 0..=4 {
            for fuel in 0..=62 {compare(&p,&image,start(TABLE,n),fuel);}
        }
    }
}

#[test]
fn first_funded_fault_keeps_earlier_updates_and_unfunded_acts_are_silent() {
    let rows=[[SINK-BIAS,8,0x10],[TABLE-BIAS,8,0x20],[SINK-BIAS,8,0x30]];
    let fixture=image(&CODE,&init(TABLE,&rows));
    let p=verified(&fixture,&CODE);
    for fuel in 20..=30 {compare(&p,&fixture,start(TABLE,3),fuel);}
    let tail=TABLE+4096-16;
    let fixture=image(&CODE,&[(tail,SINK-BIAS),(tail+8,8)]);
    let p=verified(&fixture,&CODE);
    for fuel in 0..=16 {compare(&p,&fixture,start(tail,1),fuel);}
    let mut m=owner(&fixture);let mut x=start(tail,1);
    let c=run::grant(&p,&mut m,&mut x,9).unwrap();
    assert_eq!((c.used,c.retired,c.reads,c.writes,x.rip,c.stop),
        (9,8,2,0,LO+31,Stop::Memory(Fault{address:TABLE+4096,access:Access::Read,cause:FaultCause::Unmapped})));
}

#[test]
fn a_prior_sticky_dependency_and_writable_source_are_certificate_failures() {
    let mut altered=CODE;altered[31]=0x48; // RBX receives the loaded word instead of R11
    assert!(matches!(source::compile(&altered,LO,HEAD),
        Err(source::Error::CoupledLiveLane{lane:11,input:11})));
    let image=image(&CODE,&[]);
    let p=verified(&image,&CODE);
    let mut mem=owner(&image);
    let mut x=start(SINK,2);let before=x.clone();
    assert_eq!(run::grant(&p,&mut mem,&mut x,5),
        Err(run::Error::Data(DataScope::WritableSource(SINK+8))));
    assert_eq!(x,before);
    let c=run::grant(&p,&mut mem,&mut x,4).unwrap();
    assert_eq!((c.used,c.retired,c.stop,c.reads,x.rip),(4,4,Stop::Budget,0,LO+15));
    assert_eq!(run::grant(&p,&mut mem,&mut x,1),Err(run::Error::OutsideEntry{rip:LO+15}));
}
