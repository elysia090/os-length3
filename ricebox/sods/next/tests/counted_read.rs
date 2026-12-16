mod counted_read_fixture;
use counted_read_fixture::{CODE,PC,fixture};
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{compile,elf::Image,x86::{self,counted_read as compiler}},
    execution::{
        counted_read::{self as run,Stop},initial_stack::{AuxInputs,Request},
        memory::{Access,Fault,FaultCause,Memory},x86::{FrontierStop,State,grant_frontier},
    },
    verifieder::{counted_read as verifier,frontier},
};
const STACK:u64=0x7000_0000;
const TOP:u64=STACK+8192;
const START:u64=STACK+2048;
const PCS:[u64;7]=[PC,PC+3,PC+5,PC+8,PC+10,PC+14,PC+17];

fn owner(image:&Image)->Memory<'_> {
    Memory::prepare(image,Request{stack:STACK..TOP,argv:&[b"counted"],environment:&[],
        executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}
fn checked<'a>(image:&'a Image,wire:&[u8])->verifier::Checked<'a> {
    let candidate=compiler::compile(wire,PC).unwrap();
    verifier::verify(image,PC,wire.len(),&candidate).unwrap()
}

fn flags(old:u64,l:u64,r:u64,width:u32,sub:bool,logic:bool)->u64 {
    let modulus=1u128<<width;
    let a=u128::from(l)&(modulus-1);
    let b=u128::from(r)&(modulus-1);
    let raw=if logic {a&b} else if sub {modulus+a-b} else {a+b};
    let result=raw&(modulus-1);
    let msb=modulus/2;
    let signed=|a:u128|if a<msb {a as i128} else {a as i128-modulus as i128};
    let true_signed=if sub {signed(a)-signed(b)} else {signed(a)+signed(b)};
    let carry=if sub {a<b} else {raw>=modulus};
    let aux=if sub {a%16<b%16} else {a%16+b%16>=16};
    (old&!if logic {0x8c5} else {0x8d5})
        |u64::from(!logic&&carry)
        |(u64::from((result as u8).count_ones()%2==0)<<2)
        |(u64::from(!logic&&aux)<<4)
        |(u64::from(result==0)<<6)
        |(u64::from(result>=msb)<<7)
        |(u64::from(!logic&&!( -(msb as i128)..msb as i128).contains(&true_signed))<<11)
}

// Architectural test oracle independent of the generated affine plan.
fn reference(owner:&Memory<'_>,mut x:State,budget:u64)->(State,u64,u64,u64,u128,Stop,u64) {
    let mut used=0;let mut retired=0;let mut probes=0;let mut bytes=0;let mut undefined=0;
    let mut stop=Stop::Budget;
    while used<budget {
        let at=PCS.iter().position(|&pc|pc==x.rip).unwrap();
        used+=1;
        let mut next=PCS[(at+1)%PCS.len()];
        match at {
            0=>{x.rflags=flags(x.rflags,x.gpr[2],x.gpr[2],64,false,true);undefined=16;}
            1=>{if x.rflags&64!=0 {next=PC+28;stop=Stop::Exhausted;}}
            2=>{
                probes+=1;
                match owner.read::<4>(x.gpr[0]) {
                    Err(f)=>{stop=Stop::Memory(f);break;}
                    Ok(v)=>{bytes+=4;x.rflags=flags(x.rflags,u32::from_le_bytes(v) as u64,2,32,true,false);undefined=0;}
                }
            }
            3=>{if x.rflags&64!=0 {next=PC+19;stop=Stop::Found;}}
            4=>{x.rflags=flags(x.rflags,x.gpr[2],1,64,true,false);x.gpr[2]=x.gpr[2].wrapping_sub(1);undefined=0;}
            5=>{x.rflags=flags(x.rflags,x.gpr[0],x.gpr[1],64,false,false);
                x.gpr[0]=x.gpr[0].wrapping_add(x.gpr[1]);undefined=0;}
            6=>(),
            _=>unreachable!(),
        }
        x.rip=next;
        retired+=1;
        if stop!=Stop::Budget {break;}
    }
    (x,used,retired,probes,bytes,stop,undefined)
}
fn comparison(plan:&verifier::Checked<'_>,mem:&Memory<'_>,initial:State,budget:u64) {
    let (mut want,use_,retire,probes,bytes,stop,undef)=reference(mem,initial.clone(),budget);
    let mut actual=initial.clone();
    let out=run::grant(plan,mem,&mut actual,budget).unwrap();
    actual.rflags&=!undef;
    want.rflags&=!undef;
    assert_eq!((actual,out.used,out.retired,out.read_attempts,out.read_bytes,out.stop,out.undefined_rflags),
        (want.clone(),use_,retire,probes,bytes,stop,undef),"initial {initial:?} / {budget}");
    for first in [0,budget/2,budget] {
        let mut split=initial.clone();
        let a=run::grant(plan,mem,&mut split,first).unwrap();
        let b=(a.stop==Stop::Budget).then(||run::grant(plan,mem,&mut split,budget-first).unwrap());
        split.rflags&=!undef;
        assert_eq!(split,want,"split {first} / {budget}");
        assert_eq!((a.used+b.map_or(0,|x|x.used),a.retired+b.map_or(0,|x|x.retired),
                   a.read_attempts+b.map_or(0,|x|x.read_attempts),b.map_or(a.stop,|x|x.stop)),
            (use_,retire,probes,stop));
    }
}

#[test]
fn full_loop_any_entry_and_budget_uses_the_live_counter_stride_and_flags() {
    let image=fixture(&CODE);let plan=checked(&image,&CODE);
    let mut mem=owner(&image);
    mem.write_exact(START,&[0,0,0,0,1,0,0,0,2,0,0,0,4,0,0,0]).unwrap();
    mem.write_exact(START+56*3,&2u32.to_le_bytes()).unwrap();
    for pc in PCS {
        for count in [0,1,3,8] {
            for (first,width) in [(START,4),(START,56),(START,0),(START+8,u64::MAX-3),
                                  (TOP-4,4),(TOP-2,4)] {
                for preset in [2,0x8d7] {
                    let mut initial=State{rip:pc,gpr:[0x1234;16],rflags:preset};
                    initial.gpr[0]=first;initial.gpr[1]=width;initial.gpr[2]=count;
                    for fuel in 0..=33 {comparison(&plan,&mem,initial.clone(),fuel);}
                }
            }
        }
    }
}

#[test]
fn repeated_owned_address_retains_logical_receipts_without_redundant_probes() {
    let image=fixture(&CODE); let plan=checked(&image,&CODE);let mem=owner(&image);
    let n=1u64<<50;
    let mut x=State{rip:PC,gpr:[0;16],rflags:2};x.gpr[0]=START;x.gpr[2]=n;
    let c=run::grant(&plan,&mem,&mut x,u64::MAX).unwrap();
    assert_eq!((x.rip,x.gpr[0],x.gpr[2],c.stop),(PC+28,START,0,Stop::Exhausted));
    assert_eq!((c.used,c.retired,c.read_attempts,c.owner_reads,c.read_bytes),(7*n+2,7*n+2,n,1,4*n as u128));
    assert!(c.work.wasm_calls<=3);
}

#[test]
fn opposite_data_branch_derives_the_same_laws_not_a_mnemonic_fixture() {
    let mut wire=CODE;wire[8]=0x75;
    let image=fixture(&wire);let plan=checked(&image,&wire);
    let mut mem=owner(&image);
    mem.write_exact(START,&[2,0,0,0,3,0,0,0]).unwrap();
    let mut state=State{rip:PC,gpr:[0;16],rflags:2};
    state.gpr[0]=START;state.gpr[1]=4;state.gpr[2]=20;
    let cut=run::grant(&plan,&mem,&mut state,99).unwrap();
    assert_eq!((cut.stop,cut.retired,cut.read_attempts,state.rip,state.gpr[0],state.gpr[2]),
        (Stop::Found,11,2,PC+19,START+4,19));
}

#[test]
fn count_witness_candidate_tamper_and_foreign_owner_are_not_guest_faults() {
    let mut wrong=CODE;wrong[13]=2; // a legal SUB, but count drops by two
    let image=fixture(&wrong);
    let candidate=compiler::compile(&wrong,PC).unwrap();
    assert_eq!(verifier::verify(&image,PC,wrong.len(),&candidate).err().unwrap(),
        verifier::Error::Difference{law:verifier::Law::Count,lane:20,coefficient:u64::MAX});
    let trusted=fixture(&CODE);
    assert!(matches!(verifier::verify(&trusted,PC,CODE.len(),&candidate),Err(verifier::Error::Transfer(_))));
    let v=checked(&trusted,&CODE);
    let foreign=fixture(&CODE);let mem=owner(&foreign);
    let mut x=State{rip:PC,gpr:[0;16],rflags:2};
    assert_eq!(run::grant(&v,&mem,&mut x,1),Err(run::Error::WrongOwner));
}

#[test]
fn read_only_alu_both_operand_orders_preserve_source_and_exact_defined_flags() {
    for (raw,bytes,reg,left,right,does_sub,width) in [
        (&[0x48,0x2b,0x70,0x10][..],8,6,3,7,true,64),
        (&[0x39,0x30][..],4,6,7,3,false,32),
        (&[0x3b,0x30][..],4,6,3,7,false,32),
        (&[0x66,0x83,0x38,0xff][..],2,6,7,u64::MAX,false,16),
    ] {
        let image=fixture(raw);let mut owner=owner(&image);
        let m=x86::meaning(raw,PC).unwrap();
        let candidate=compile(&x86::frontier_source(m).unwrap()).unwrap();
        let check=frontier::verify(&image,PC,raw.len(),m,&candidate).unwrap();
        let mut initial=State{rip:PC,gpr:[0;16],rflags:0xad3};
        let offset=if does_sub {16} else {0};
        initial.gpr[0]=START-offset;initial.gpr[reg]=3;
        owner.write_exact(START,&7u64.to_le_bytes()).unwrap();
        let mut x=initial.clone();
        assert_eq!(grant_frontier(&check,&mut owner,&mut x,0).unwrap().read_bytes,0);
        assert_eq!(x,initial);
        let c=grant_frontier(&check,&mut owner,&mut x,1).unwrap();
        assert_eq!((c.used,c.retired,c.read_bytes,c.written_bytes,c.undefined_rflags),(1,1,bytes,0,0));
        assert_eq!((x.rip,x.gpr[reg],x.rflags),(PC+raw.len() as u64,
            if does_sub {3u64.wrapping_sub(7)} else {3},
            flags(initial.rflags,left,right,width,true,false)));
        assert_eq!(owner.read::<8>(START).unwrap(),7u64.to_le_bytes());
        let mut x=initial;x.gpr[0]=TOP-offset-1;
        let former=x.clone();
        let c=grant_frontier(&check,&mut owner,&mut x,1).unwrap();
        assert_eq!((c.used,c.retired,c.read_bytes,c.written_bytes),(1,0,0,0));
        assert_eq!(c.stop,FrontierStop::Memory(Fault{address:TOP,access:Access::Read,cause:FaultCause::Unmapped}));
        assert_eq!(x,former);
    }
}
