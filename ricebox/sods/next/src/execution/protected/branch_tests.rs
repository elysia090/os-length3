use super::*;
use boot::tests::{CMD,INIT,kernel};

const START:u32=0x0100_0000;
const BITS:[u32;5]=[1,1<<2,1<<6,1<<7,1<<11];
const STATUS:u32=0x8c5;

fn encoded(condition:u8,near:bool,offset:i32)->Vec<u8> {
    if near {
        let mut bytes=vec![0x0f,0x80|condition];
        bytes.extend(offset.to_le_bytes());
        bytes
    } else {
        vec![0x70|condition,i8::try_from(offset).unwrap() as u8]
    }
}

fn attach(image:&[u8])->ProtectedOwner<'_> {
    ProtectedOwner::attach(boot::admit(image,&INIT,CMD).unwrap())
}

fn expanded(word:u32)->u32 {
    BITS.into_iter().enumerate().filter(|(i,_)|word&(1<<i)!=0).map(|(_,bit)|bit).sum()
}

#[cfg(target_arch="x86_64")]
fn native_jcc(condition:u8,flags:u32)->bool {
    macro_rules! run {
        ($jcc:literal)=>{
            {
                let out:u32;
                // Preserve non-status bits and restore the caller's flags.
                // This executes an ordinary native ring-3 Jcc as an oracle.
                unsafe {
                    core::arch::asm!(
                        "pushfq","pop r10","mov r11,r10","and r11,-2246",
                        "or r11,{input}","push r11","popfq","mov {output:e},0",
                        concat!($jcc," 2f"),"jmp 3f","2:","mov {output:e},1","3:",
                        "push r10","popfq",
                        input=in(reg) u64::from(flags&STATUS),output=lateout(reg) out,
                        out("r10") _,out("r11") _,
                    )
                }
                out==1
            }
        };
    }
    match condition {
        0=>run!("jo"), 1=>run!("jno"), 2=>run!("jb"), 3=>run!("jae"),
        4=>run!("jz"), 5=>run!("jnz"), 6=>run!("jbe"), 7=>run!("ja"),
        8=>run!("js"), 9=>run!("jns"), 10=>run!("jp"), 11=>run!("jnp"),
        12=>run!("jl"), 13=>run!("jge"), 14=>run!("jle"), 15=>run!("jg"),
        _=>unreachable!(),
    }
}

#[cfg(not(target_arch="x86_64"))]
fn native_jcc(condition:u8,flags:u32)->bool {
    let (c,p,z,s,o)=(flags&1!=0,flags&4!=0,flags&0x40!=0,flags&0x80!=0,flags&0x800!=0);
    [o,!o,c,!c,z,!z,c||z,!c&&!z,s,!s,p,!p,s!=o,s==o,z||s!=o,!z&&s==o][condition as usize]
}

#[test]
fn both_branch_widths_and_directions_match_all_native_flag_assignments() {
    let image=kernel();
    for cc in 0..16 {
        let mut owner=attach(&image);
        let start=START+64;
        for near in [false,true] {
            for disp in [-21,43] {
                let bytes=encoded(cc,near,disp);
                let fallthrough=start+bytes.len() as u32;
                owner.write(start,&bytes).unwrap();
                for raw in 0..32 {
                    let flags=expanded(raw);
                    owner.state.eip=start;
                    owner.state.rflags=flags|2;
                    owner.state.undefined_rflags=0x10; // AF is not read by any Jcc.
                    let before=owner.state();
                    let target=if native_jcc(cc,flags) {fallthrough.wrapping_add_signed(disp)} else {fallthrough};
                    let cut=owner.run(8192);
                    assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.kernel_calls,cut.stop),
                        (target,1,1,0,0,1,Stop::Control),"condition {cc}, flags {flags:#x}");
                    assert_eq!(owner.state(),ProtectedEntry {eip:target,..before});
                }
            }
        }
    }
}

#[test]
fn partial_flags_admit_exactly_the_uniform_successors_and_return_two_witnesses_otherwise() {
    let image=kernel();
    let full:[u32;32]=std::array::from_fn(|raw|expanded(raw as u32)|2);
    for cc in 0..16 {
        let mut owner=attach(&image);
        let pcs=[START+2,START+19];
        owner.write(START,&encoded(cc,false,17)).unwrap();
        let tested=full.map(|flags|native_jcc(cc,flags));
        for mut input in 0..243 {
            let (mut flags,mut unknown)=(2,0x10);
            for bit in BITS {
                match input%3 {
                    1=>flags|=bit,
                    2=>unknown|=bit,
                    _=>{}
                }
                input/=3;
            }
            owner.state.eip=START;
            owner.state.rflags=flags;
            owner.state.undefined_rflags=unknown;
            let original=owner.state();
            let can=[false,true].map(|b|full.iter().zip(tested).any(|(&f,actual)|
                actual==b && (f^flags)&!unknown==0));
            let cut=owner.run(1);
            if can==[true,true] {
                let Stop::ConditionUndetermined {false_flags,true_flags}=cut.stop else {panic!("{cut:?}")};
                assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written),(START,1,0,0,0));
                for (f,want) in [(false_flags,false),(true_flags,true)] {
                    assert_eq!((f^flags)&!unknown,0);
                    assert_eq!(native_jcc(cc,f),want);
                }
                assert_eq!(owner.state(),original);
            } else {
                assert_ne!(can,[false,false]);
                let target=pcs[usize::from(can[1])];
                assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.stop),
                    (target,1,1,0,0,Stop::Budget));
                assert_eq!(owner.state(),ProtectedEntry {eip:target,..original});
            }
        }
    }
}

#[test]
fn equal_successors_require_no_condition_and_unfunded_targets_are_never_read() {
    let image=kernel();
    let mut owner=attach(&image);
    let start=START;
    owner.write(start,&[0x74,0,0xf4]).unwrap(); // JZ +0: both EIPs equal.
    owner.state.undefined_rflags=0x40;
    let old=owner.state();
    assert_eq!((owner.run(0).retired,owner.state()),(0,old));
    let cut=owner.run(1);
    assert_eq!((cut.eip,cut.retired,cut.undefined_rflags,cut.stop),(start+2,1,0x40,Stop::Budget));
    let next=owner.run(1);
    assert_eq!((next.eip,next.retired,next.stop),(start+2,0,Stop::OutsideOpcode {byte:0xf4}));

    let mut wrapped=attach(&image);
    wrapped.write(start,&encoded(3,true,i32::MIN)).unwrap(); // JAE with incoming CF=0.
    let funded=wrapped.run(8192);
    assert_eq!((funded.eip,funded.used,funded.retired,funded.stop),(0x81000006,1,1,Stop::Control));
    let pending=wrapped.run(0);
    assert_eq!((pending.eip,pending.kernel_calls,pending.stop),(0x81000006,0,Stop::Budget));
    let failure=wrapped.run(1);
    assert_eq!((failure.eip,failure.used,failure.retired,failure.stop),
        (0x81000006,0,0,Stop::Fetch(Fault::OutsideRam)));
}

#[test]
fn projected_comparison_selects_the_branch_in_the_same_or_split_grant() {
    let image=kernel();
    for value in [0,1,2,u32::MAX] {
        let mut state=None;
        let target=if value==0 {START+15} else {START+5};
        for initial_fuel in [0,1,2,8192] {
            let mut owner=attach(&image);
            owner.write(START,&[0x83,0xf8,1,0x72,10]).unwrap(); // CMP EAX,1; JB +10.
            owner.state.gpr[0]=value;
            owner.state.undefined_rflags=1;
            let first=owner.run(initial_fuel);
            let last=if initial_fuel>=2 {first} else {
                assert_eq!((first.eip,first.retired,first.stop),(START+3*initial_fuel,initial_fuel,Stop::Budget));
                owner.run(8192)
            };
            assert_eq!((last.eip,last.total_retired,last.undefined_rflags,last.read,last.written),(target,2,0,0,0));
            if let Some(old)=state {assert_eq!(owner.state(),old);} else {state=Some(owner.state());}
        }
    }
}
