use super::*;

const STOCK_AT:u32=0x01000215;
const STOCK_READ:[u8;8]=[0x8b,0x86,0x30,0x02,0,0,0xff,0xc8];
const LOW_BASE:u64=0x9000;
const HIGH_BASE:u64=0x1_0000_9000;
const DATA_A:u32=0xc00000;
const DATA_B:u32=0xd00000;
const NEGATIVE:u64=0xffff8000_0000_2000;
const NEG_TABLES:[u32;3]=[0x25000,0x26000,0x27000];

fn entry(table:u32,linear:u64,shift:u32)->u32 {
    table+8*((linear>>shift)&511) as u32
}

fn map_data(owner:&mut ProtectedOwner<'_>,linear:u64,tables:[u32;3],physical:u32)->u32 {
    assert_eq!(linear%u64::from(PAGE),0);
    for (at,base) in [ROOT,tables[0],tables[1]].into_iter()
        .zip([39,30,21]).zip(tables).map(|((t,s),b)|(entry(t,linear,s),b))
    {
        let old=get(owner,at);
        if old==0 {set(owner,at,u64::from(base)|1);}
        else {assert_eq!(old & !0xfff,u64::from(base));}
    }
    let leaf=entry(tables[2],linear,12);
    set(owner,leaf,u64::from(physical)|1); // Both data pages are read-only.
    leaf
}

fn mov_abs(code:&mut Vec<u8>,r:u8,word:u64) {
    code.extend_from_slice(&[0x48,0xb8|r]);
    code.extend_from_slice(&word.to_le_bytes());
}

fn distinct_pages(owner:&mut ProtectedOwner<'_>)->[u32;2] {
    let low=map_data(owner,LOW_BASE,[DIRECTORY_PTR,DIRECTORY,LOW_TABLE],DATA_A);
    let high=map_data(owner,HIGH_BASE,[DIRECTORY_PTR,0x21000,0x22000],DATA_B);
    owner.write(DATA_A+0x230,&0xfedc_ba98u32.to_le_bytes()).unwrap();
    owner.write(DATA_B+0x230,&0x1234_5678u32.to_le_bytes()).unwrap();
    [low,high]
}

#[test]
fn same_protected_esi_projects_to_two_legal_canonical_reads_not_one_completion() {
    let image=setup();
    let mut unknown=into_long(&image,STOCK_AT,&STOCK_READ);
    let [u0,u1]=distinct_pages(&mut unknown);
    assert_eq!(unknown.long_registers().unwrap()[6],KnownWord {low_bits:32,value:LOW_BASE});
    assert_eq!(LOW_BASE as u32,HIGH_BASE as u32);
    let saved=unknown.state();
    let before=[get(&unknown,u0),get(&unknown,u1)];
    let cut=unknown.run(1);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.read,cut.stop),
        (STOCK_AT,0,0,0,0,Stop::OutsideLongProjection {byte:0x8b}));
    assert_eq!(unknown.state(),saved);
    assert_eq!([get(&unknown,u0),get(&unknown,u1)],before);

    // Independent synthetic paths. Each architectural Long64 MOV sets
    // the whole RSI before the otherwise identical stock instruction.
    for (choice,base,value) in [(0,LOW_BASE,0xfedc_ba98),(1,HIGH_BASE,0x1234_5678)] {
        let mut code=vec![];
        if choice==0 {
            code.push(0xbe); // MOV ESI,imm32 also defines RSI[63:32].
            code.extend_from_slice(&(base as u32).to_le_bytes());
        } else {
            mov_abs(&mut code,6,base);
        }
        let at=STOCK_AT-code.len() as u32;
        code.extend_from_slice(&STOCK_READ);
        for start in [0,1,2] {
            let mut owner=into_long(&image,at,&code);
            let leaves=distinct_pages(&mut owner);
            let first=owner.run(start);
            if start<2 {assert_eq!(first.read,0);}
            let loaded=if start==2 {first} else {owner.run(8192)};
            assert_eq!((loaded.eip,loaded.total_retired,loaded.kernel_calls,loaded.read,loaded.written),
                (STOCK_AT+6,13,1,4,0));
            assert_eq!(loaded.retired,if start==1 {1} else {2});
            assert_eq!(owner.long_registers().unwrap()[6],KnownWord {low_bits:64,value:base});
            assert_eq!(owner.long_registers().unwrap()[0],KnownWord {low_bits:64,value});
            assert_eq!(owner.state().gpr[0],value as u32);
            assert_eq!(owner.state().rflags,saved.rflags);
            for (i,leaf) in leaves.into_iter().enumerate() {
                assert_eq!(get(&owner,leaf)&0x60,if i==choice {0x20} else {0});
            }
            let next=owner.run(1);
            assert_eq!((next.eip,next.retired,next.stop),(0x0100021b,0,Stop::OutsideOpcode {byte:0xff}));
        }
    }
    println!("same ESI=9000, distinct effective addresses 9230/100009230: fedcba98/12345678; unknown stopped before either walk");
}

const WORD:u64=0x8fed_cba9_7654_3210;
const SEED:u64=0x9999_aaa1_bbb2_ccc3;

#[test]
fn exact_width_and_destination_merge_across_both_nonidentity_pages() {
    let image=setup();
    let forms:[(usize,&[u8],&[u8]);3]=[
        (2,&[0x66,0x8b,0x06],&[0x66,0x44,0x8b,0x06]),
        (4,&[0x8b,0x06],&[0x44,0x8b,0x06]),
        (8,&[0x48,0x8b,0x06],&[0x4c,0x8b,0x06]),
    ];
    for (size,rax,r8) in forms {
        let mask=u64::MAX>>(64-8*size);
        for (dst,load) in [(0,rax),(8,r8)] {
            for off in [0, PAGE as usize-size, PAGE as usize-size+1, PAGE as usize-1] {
                let mut code=vec![];
                mov_abs(&mut code,6,NEGATIVE+off as u64);
                mov_abs(&mut code,0,SEED);
                code.extend_from_slice(load);
                let mut owner=into_long(&image,TARGET,&code);
                let left=map_data(&mut owner,NEGATIVE,NEG_TABLES,DATA_A);
                let right=map_data(&mut owner,NEGATIVE+u64::from(PAGE),NEG_TABLES,DATA_B);
                let bytes=WORD.to_le_bytes();
                let count=(PAGE as usize-off).min(size);
                owner.write(DATA_A+off as u32,&bytes[..count]).unwrap();
                if count<size {owner.write(DATA_B,&bytes[count..size]).unwrap();}
                let before=owner.state();
                let first=owner.run(2);
                assert_eq!((first.retired,first.read,first.stop),(2,0,Stop::Budget));
                assert_eq!(get(&owner,left)&0x60,0);
                assert_eq!(get(&owner,right)&0x60,0);
                let cut=owner.run(1);
                assert_eq!((cut.eip,cut.retired,cut.read,cut.written,cut.stop),
                    (TARGET+code.len() as u32,1,size as u8,0,Stop::Budget));
                assert_eq!(cut.flags,before.rflags);
                let actual=owner.long_registers().unwrap();
                let known=if size==2 && dst==8 {16} else {64};
                let keep=if size==2 && dst==0 {SEED & !mask} else {0};
                assert_eq!(actual[dst],KnownWord {low_bits:known,value:(WORD&mask)|keep});
                assert_eq!(actual[6],KnownWord {low_bits:64,value:NEGATIVE+off as u64});
                assert_eq!(get(&owner,left)&0x60,0x20);
                assert_eq!(get(&owner,right)&0x60,if count<size {0x20} else {0});
            }
        }
    }
}

#[test]
fn address_basis_also_accepts_scaled_index_rip_and_two_subpages_of_one_large_leaf() {
    let image=setup();
    // SIB address: RSI + RCX*4 + 1 crosses a 4KiB boundary under one 2MiB leaf.
    let linear=0x200000u64;
    let mut code=vec![];
    mov_abs(&mut code,6,linear+0xfe0);
    code.extend_from_slice(&[0xb9,7,0,0,0,0x48,0x8b,0x5c,0x8e,1]);
    let mut owner=into_long(&image,TARGET,&code);
    let leaf=entry(DIRECTORY,linear,21);
    set(&mut owner,leaf,u64::from(DATA_A)|0x81);
    owner.write(DATA_A+0xffd,&WORD.to_le_bytes()).unwrap();
    let cut=owner.run(3);
    assert_eq!((cut.eip,cut.retired,cut.read,cut.written),
        (TARGET+code.len() as u32,3,8,0));
    assert_eq!(owner.long_registers().unwrap()[3],KnownWord {low_bits:64,value:WORD});
    assert_eq!(get(&owner,leaf),u64::from(DATA_A)|0xa1);

    // RIP-relative read is copied from the decoded next-PC expression,
    // not an address derived from the Wasm module or host backing pointer.
    let place=0x60000u32;
    let mut code=vec![0x8b,0x05];
    code.extend_from_slice(&place.wrapping_sub(TARGET+6).to_le_bytes());
    let mut owner=into_long(&image,TARGET,&code);
    let leaf=map_data(&mut owner,u64::from(place),[DIRECTORY_PTR,DIRECTORY,LOW_TABLE],DATA_B);
    owner.write(DATA_B,&(WORD as u32).to_le_bytes()).unwrap();
    let cut=owner.run(1);
    assert_eq!((cut.eip,cut.retired,cut.read),(TARGET+6,1,4));
    assert_eq!(owner.long_registers().unwrap()[0],KnownWord {low_bits:64,value:WORD as u32 as u64});
    assert_eq!(get(&owner,leaf)&0x60,0x20);
}

#[test]
fn no_failed_read_publishes_a_destination_or_staged_data_page_marks() {
    use PagedOperandError::{Extent,Map};
    let image=setup();
    for case in 0..6 {
        let start=match case {
            2=>0x0000_8000_0000_0000,
            3=>u64::MAX-2,
            4=>0x0000_7fff_ffff_fffe,
            _=>NEGATIVE+u64::from(PAGE)-2,
        };
        let mut code=vec![];
        mov_abs(&mut code,6,start);
        code.extend_from_slice(&[0x48,0x8b,0x06]);
        let mut owner=into_long(&image,TARGET,&code);
        let tail=NEGATIVE+u64::from(PAGE);
        let p0=map_data(&mut owner,NEGATIVE,NEG_TABLES,DATA_A);
        let p1=map_data(&mut owner,tail,NEG_TABLES,DATA_B);
        let cap=map_data(&mut owner,0x0000_7fff_ffff_f000,[0x23000,0x24000,0x28000],DATA_A);
        let why=match case {
            0=>{
                set(&mut owner,p1,0);
                Map {address:tail,reason:PageError::NotPresent {level:PageLevel::Pt,address:u64::from(p1)}}
            }
            1=>{
                set(&mut owner,p1,0xa0001);
                Map {address:tail,reason:PageError::TargetRam(0xa0000)}
            }
            2=>Map {address:start,reason:PageError::Noncanonical(start)},
            3=>Extent {address:start,bytes:8},
            4=>Map {address:start+2,reason:PageError::Noncanonical(start+2)},
            5=>{
                set(&mut owner,p1,u64::from(NEG_TABLES[2])|1);
                Map {address:tail,reason:PageError::DataAliasesTable(NEG_TABLES[2])}
            }
            _=>unreachable!(),
        };
        let points=[p0,p1,cap,entry(ROOT,NEGATIVE,39),entry(ROOT,0x0000_7fff_ffff_f000,39)];
        let marks=points.map(|x|get(&owner,x));
        let before=owner.long_registers().unwrap();
        let denied=owner.run(8192);
        assert_eq!((denied.eip,denied.used,denied.retired,denied.read,denied.written,denied.stop),
            (TARGET+10,2,1,0,0,Stop::LongRead(why)));
        let mut expected=before;
        expected[6]=KnownWord {low_bits:64,value:start};
        assert_eq!(owner.long_registers().unwrap(),expected);
        assert_eq!(points.map(|x|get(&owner,x)),marks);
        let again=owner.run(1);
        assert_eq!((again.eip,again.used,again.retired,again.stop),(TARGET+10,1,0,denied.stop));
    }
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn native_unaligned_x86_operand_width_and_preserved_upper_word_match() {
    // This is an ordinary local native allocation, not a guest mapping.
    let mut bytes=[0u8;16];
    bytes[3..11].copy_from_slice(&WORD.to_le_bytes());
    let ptr=bytes[3..].as_ptr();
    let (mut word,mut dword,mut qword)=(SEED,SEED,SEED);
    unsafe { std::arch::asm!(
        "mov {word:x}, word ptr [{ptr}]", "mov {dword:e}, dword ptr [{ptr}]",
        "mov {qword}, qword ptr [{ptr}]",
        word=inout(reg) word, dword=inout(reg) dword, qword=inout(reg) qword, ptr=in(reg) ptr,
        options(readonly,nostack,preserves_flags),
    ); }
    assert_eq!((word,dword,qword),((SEED&!0xffff)|(WORD&0xffff),u64::from(WORD as u32),WORD));
}
