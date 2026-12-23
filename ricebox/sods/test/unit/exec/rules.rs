// Tests of the actual product decoder, trie, catalog transport and resident CPU.
use super::*;
use crate::{
    mem::index::SpanIndex,
    arch::x86::fetch::{EXECUTE, Fault},
    cache::preparation_records::{MAX_RULES, read_record, record_bytes},
    mem::{ExternalMemory, READ},
    exec::{Engine, Io, Stop},
    arch::x86::decode::{Address, Operand, Register, StringOp, Width, RULE_CTRL, RULE_REP_MOVS, RULE_SEQ, RULE_STATIC_FORBIDDEN, RULE_STRING, RULE_SYSCALL},
};
use std::{cell::RefCell, rc::Rc};

const FIRST: [u8; 24] = [
    0xb8,1,0,0,0, 0xbf,1,0,0,0, 0x48,0x8d,0x35,0xef,0x0f,0,0, 0xba,1,0,0,0, 0x0f,5,
];
const STARTS: [u64; 5] = [0,5,10,17,22];
fn mapped(bytes: &[u8]) -> Memory {
    let mut m = Memory::default();
    let frame = m.new_frame(bytes);
    m.map(0, frame, READ | EXECUTE, &mut SpanIndex::new(1)).unwrap();
    m
}
fn reg(i: u8) -> Register { Register { index: i, high: false } }
fn mov(n: u32, dst: u8) -> Instruction {
    Instruction::Mov(Width::Dword, Operand::Register(reg(dst)), Operand::Immediate(n.into()))
}
fn record(raw: &[u8], instruction: Instruction) -> RuleRecord {
    RuleRecord { rule: Rule::new(instruction, raw.len() as u8), bytes: RuleBytes::from_slice(raw) }
}
fn resolve(store: &mut RuleStore, m: &Memory, pc: u64, w: &mut Work) -> Resolved {
    store.resolve(m, pc, w).unwrap()
}
fn error(store: &mut RuleStore, m: &Memory, pc: u64, w: &mut Work) -> DecodeError {
    store.resolve(m, pc, w).err().unwrap()
}
#[test]
fn first_five_use_five_terminals_and_imported_and_decoded_ids_match() {
    fn copy_type<T: Copy>() {}
    copy_type::<Node>(); copy_type::<RuleRecord>();
    assert_eq!(core::mem::size_of::<Node>(),12);
    assert_eq!(core::mem::size_of::<RuleBytes>(),16);
    let memory = mapped(&FIRST);
    let (mut a, mut b) = (RuleStore::default(), RuleStore::default());
    let (mut wa, mut wb) = (Work::default(), Work::default());
    for (i,pc) in STARTS.into_iter().enumerate() {
        let r = resolve(&mut a,&memory,pc,&mut wa);
        assert_eq!(r.id,i as u32);
        assert!(r.contiguous);
        let len = [5,5,7,5,2][i];
        assert_eq!(r.length,len);
        let record = a.record_copy(r.id);
        let raw = &FIRST[pc as usize..pc as usize+len as usize];
        assert_eq!(record.bytes.as_slice(),raw);
        // Only the canonical prefix is serialized, not 15 bytes or hint flags.
        let transport = record_bytes(&record);
        assert_eq!(transport[0],0x40|len);
        let mut prior = transport.clone();
        prior[0] = 0x30 | len;
        assert!(read_record(&prior).is_none());
        assert_eq!(&transport[1..1+raw.len()],raw);
        let parsed = read_record(&transport).unwrap();
        assert_eq!(parsed,record);
        assert_eq!(b.learn_id(parsed),Some(r.id));
        assert_eq!(b.learn_id(parsed),Some(r.id));
        let rr = resolve(&mut b,&memory,pc,&mut wb);
        assert_eq!((rr.id,rr.length,rr.sources,rr.contiguous),(r.id,r.length,r.sources,true));
        let witness = a.local_decode(pc, r.id).unwrap();
        assert_eq!(witness.pc(), pc);
        assert_eq!(witness.record(), &record);
        assert!(b.local_decode(pc, rr.id).is_none(), "an imported rule is not a decoder witness");
    }
    assert_eq!(a.nodes.len(),5);assert_eq!(a.rules.len(),5);assert!(a.forks.is_empty());
    assert_eq!(a.root,b.root);assert_eq!(a.root.iter().filter(|&&i|i!=0).count(),5);
    assert_eq!(a.root[0xb8],1);assert_eq!(a.root[0x0f],5);
    assert_eq!((wa.fetched,wa.decoded,wa.rule_hits),(24,5,0));
    assert_eq!((wb.fetched,wb.decoded,wb.rule_hits),(24,0,5));
}
#[test]
fn all_256_branches_share_one_fork_and_cross_both_inline_limits() {
    let mut raw = Vec::new();
    // Starts are visited in deliberately scrambled byte order (permutation).
    for i in 0..=255u8 { raw.extend([0xb8,i,0,0,0]); }
    let m = mapped(&raw);
    let (mut store,mut w)=(RuleStore::default(),Work::default());
    let mut ids=[0;256];
    for n in 0..=255u8 {
        let v = n.wrapping_mul(73).wrapping_add(249);
        let r=resolve(&mut store,&m,u64::from(v)*5,&mut w);
        assert_eq!(store.rule(r.id),Rule::new(mov(v.into(),0),5));
        ids[usize::from(v)]=r.id;
    }
    assert_eq!(store.nodes.len(),1+256);
    assert_eq!(store.rules.len(),256);assert_eq!(store.forks.len(),1);
    assert!(store.forks[0].iter().all(|&id| id != 0));
    let n=store.nodes[(store.root[0xb8]-1) as usize];
    assert_eq!((n.row,n.end),(1,1));
    for v in 0..=255u8 {
        let r=resolve(&mut store,&m,u64::from(v)*5,&mut w);
        assert_eq!(r.id,ids[usize::from(v)]);
        assert_eq!(store.learn_id(record(&[0xb8,v,0,0,0],mov(v.into(),0))),Some(r.id));
    }
    assert_eq!((w.fetched,w.decoded,w.rule_hits),(2560,256,256));
}
#[test]
fn import_is_prefix_free_but_fresh_shorter_actual_decode_interns_only_consumed_bytes() {
    for (hint,actual,prefetched) in [
        (&[0x90,0x24][..], &[0x90,0x33][..],2),
        (&[0x90,0x24,0x25][..], &[0x90,0x24,0x33][..],3),
    ] {
        let mut store=RuleStore::default();
        let long=record(hint,Instruction::Nop);
        assert_eq!(store.learn_id(long),Some(0));
        assert_eq!(store.learn_id(record(&[0x90],Instruction::Nop)),None);
        assert_eq!(store.learn_id(record(hint,Instruction::Syscall)),None);
        let mut longer=hint.to_vec();longer.push(0x80);
        assert_eq!(store.learn_id(record(&longer,Instruction::Nop)),None);
        assert_eq!((store.rules.len(),store.nodes.len()),(1,1));
        let mut w=Work::default();
        let m=mapped(actual);
        let r=resolve(&mut store,&m,0,&mut w);
        assert_eq!((r.id,r.length,w.fetched,w.decoded),(1,1,prefetched,1));
        assert_eq!(store.record_copy(1),record(&[0x90],Instruction::Nop));
        let rr=resolve(&mut store,&m,0,&mut w);
        assert_eq!((rr.id,rr.length,w.fetched,w.rule_hits),(1,1,prefetched+1,1));
        let mut idx=SpanIndex::new(1);let h=idx.insert_fast(0,&r).unwrap();
        let s=r.sources[0];idx.write(s.frame,s.offset+1,1);assert_eq!(idx.get(h),Some(1));
        idx.write(s.frame,s.offset,1);assert_eq!(idx.get(h),None);
    }
}
#[test]
fn full_import_cap_accepts_an_exact_duplicate_but_does_not_gate_real_decode() {
    let mut store=RuleStore::default();
    let raw=|v:u32| [0xb8,v as u8,(v>>8) as u8,(v>>16) as u8,(v>>24) as u8];
    for v in 0..MAX_RULES as u32 {
        assert_eq!(store.learn_id(record(&raw(v),mov(v,0))),Some(v));
    }
    for v in [0,257,0xffff] {
        assert_eq!(store.learn_id(record(&raw(v),mov(v,0))),Some(v));
    }
    let n=store.nodes.len();let count=store.rules.len();
    let later=record(&raw(0x10000),mov(0x10000,0));
    assert_eq!(store.learn_id(later),None);
    assert_eq!(store.learn_id(record(&[0x90],Instruction::Nop)),None);
    assert_eq!((store.nodes.len(),store.rules.len(),store.root[0x90]),(n,count,0));
    let mut w=Work::default();
    let r=resolve(&mut store,&mapped(later.bytes.as_slice()),0,&mut w);
    assert_eq!(r.id,MAX_RULES as u32);assert_eq!(store.record_copy(r.id),later);
    assert_eq!(store.learn_id(later),Some(r.id));
}
#[test]
fn rex_legacy_order_high_registers_disp_sign_rep_lock_and_control_flags() {
    let lea=|w,r,disp|Instruction::Lea(w,reg(r),Address{base:None,index:None,scale:0,displacement:disp,rip:true,segment:crate::arch::x86::decode::Segment::Flat,narrow:false});
    let high=Instruction::Mov(Width::Byte,Operand::Register(Register{index:0,high:true}),Operand::Immediate(19));
    let low=Instruction::Mov(Width::Byte,Operand::Register(reg(4)),Operand::Immediate(19));
    let word=Instruction::Mov(Width::Word,Operand::Register(reg(0)),Operand::Immediate(0x1234));
    let qword=Instruction::Mov(Width::Qword,Operand::Register(reg(8)),Operand::Immediate(1));
    let rep=|repeat|Instruction::String{op:StringOp::Move,width:Width::Byte,repeat,narrow:false,segment:crate::arch::x86::decode::Segment::Flat};
    let addr=Address{base:Some(0),index:None,scale:0,displacement:0,rip:false,segment:crate::arch::x86::decode::Segment::Flat,narrow:true};
    let exact:&[(&[u8],Instruction,u8)]=&[
        (&[0x41,0xbf,0xff,0xff,0xff,0xff],mov(u32::MAX,15),RULE_SEQ),
        (&[0x4c,0x8d,0x3d,0xff,0xff,0xff,0x80],lea(Width::Qword,15,0x80ffffffu32 as i32),RULE_SEQ),
        (&[0x8d,5,0xff,0xff,0xff,0xff],lea(Width::Dword,0,-1),RULE_SEQ),
        (&[0x48,0x66,0xb8,0x34,0x12],word,RULE_SEQ),
        (&[0x66,0x49,0xb8,1,0,0,0,0,0,0,0],qword,RULE_SEQ),
        (&[0x48,0x41,0xb8,9,0,0,0],mov(9,8),RULE_SEQ),
        (&[0x40,0x65,0x90],Instruction::Nop,RULE_SEQ),
        (&[0x65,0x90],Instruction::Nop,RULE_SEQ),
        (&[0x64,0x65,0x67,0x8b,0],Instruction::Mov(Width::Dword,Operand::Register(reg(0)),Operand::Memory(Address{segment:crate::arch::x86::decode::Segment::Gs,..addr})),RULE_SEQ),
        (&[0x40,0x2e,0xb4,19],high,RULE_SEQ),(&[0x2e,0x40,0xb4,19],low,RULE_SEQ),
        (&[0xf2,0xf3,0xa4],rep(0xf3),RULE_STRING|RULE_REP_MOVS),
        (&[0xf3,0xf2,0xa4],rep(0xf2),RULE_STRING),
        (&[0x67,0xff,0x30],Instruction::Push(Width::Qword,Operand::Memory(addr)),RULE_SEQ|RULE_STATIC_FORBIDDEN),
        (&[0x66,0x58],Instruction::Pop(Width::Word,Operand::Register(reg(0))),RULE_SEQ|RULE_STATIC_FORBIDDEN),
        (&[0x0f,0x05],Instruction::Syscall,RULE_SYSCALL),
        (&[0x0f,0x84,1,0,0,0],Instruction::Branch(4,1),RULE_CTRL),
        (&[0xe8,0xff,0xff,0xff,0xff],Instruction::Call(-1),RULE_CTRL),
        (&[0xc3],Instruction::Return(0),RULE_CTRL),
    ];
    for &(raw,instruction,flags) in exact {
        let mut s=RuleStore::default();let mut w=Work::default();
        let r=resolve(&mut s,&mapped(raw),0,&mut w);
        assert_eq!(s.rule(r.id).instruction,instruction,"{raw:x?}");
        assert_eq!(s.rule(r.id).flags,flags);assert_eq!(w.fetched,raw.len() as u64);
        let imported=read_record(&record_bytes(&s.record_copy(r.id))).unwrap();
        assert_eq!(imported.rule.flags,flags);
    }
    for (raw,n) in [(&[0x40,0x65,0x8d,0xc0][..],4),(&[0x65,0x8d,0xc0][..],3),
        (&[0xf0,0xb8,1,2,3,4][..],6),(&[0x48,0xf0,0x0f,5][..],4),
        (&[0x8d,0xc0][..],2)] {
        let mut s=RuleStore::default();let mut w=Work::default();
        assert_eq!(error(&mut s,&mapped(raw),0,&mut w),DecodeError::Unsupported);
        assert_eq!((w.fetched,w.decoded,s.nodes.len()),(n,0,0));
    }
}
#[test]
fn each_truncated_fast_and_cold_encoding_faults_at_first_missing_byte_with_no_publication() {
    for raw in [&[0xb8,1,2,3,4][..],&[0x4c,0x8d,0x3d,0xff,0xff,0xff,0xff],
        &[0x0f,5], &[0x48,0x66,0xb8,1,2], &[0x0f,0x84,1,2,3,4],
        &[0x48,0x8d,0x84,0x24,1,2,3,4], &[0xf0,0xb8,1,2,3,4]] {
        // LOCK MOV rejects only after its complete operands are decoded.
        for n in 0..raw.len() {
            let pc=4096-n;
            let mut bytes=[0;4096];bytes[pc..].copy_from_slice(&raw[..n]);
            let m=mapped(&bytes);let mut w=Work::default();let mut s=RuleStore::default();
            assert_eq!(error(&mut s,&m,pc as u64,&mut w),DecodeError::Fault(Fault{address:4096,access:EXECUTE,present:false}),"{raw:x?} / {n}");
            assert_eq!((w.fetched,w.decoded,w.rule_hits,s.rules.len(),s.nodes.len()),(n as u64,0,0,0,0));
        }
    }
    let mut bytes = [0x66;15];bytes[14]=0x90;
    let mut s=RuleStore::default();let mut w=Work::default();
    let r=resolve(&mut s,&mapped(&bytes),0,&mut w);assert_eq!(r.length,15);
    assert_eq!(error(&mut s,&mapped(&[0x66;15]),0,&mut w),DecodeError::TooLong);
    assert_eq!((w.fetched,w.decoded,s.rules.len()),(30,1,1));
}
#[test]
fn contiguous_certificate_cannot_cross_the_first_page_or_an_external_grant() {
    let mut idx=SpanIndex::new(8);
    let mut m=Memory::default();let mut left=[0u8;4096];left[4095]=0xb8;
    let a=m.new_frame(&left);m.map(0,a,READ|EXECUTE,&mut idx).unwrap();
    let b=m.new_frame(&[1,2,3,4]);m.map(4096,b,READ|EXECUTE,&mut idx).unwrap();
    let mut s=RuleStore::default();let mut w=Work::default();
    let r=resolve(&mut s,&m,4095,&mut w);assert!(!r.contiguous);
    assert_ne!(r.sources[0].mapping,r.sources[1].mapping);
    let h=idx.insert_fast(4095,&r).unwrap();assert_eq!(idx.get(h),Some(r.id));
    idx.write(r.sources[1].frame,4,1);assert_eq!(idx.get(h),Some(r.id));
    m.protect(4096,READ,&mut idx).unwrap();assert_eq!(idx.get(h),None);
    assert_eq!(error(&mut s,&m,4095,&mut w),DecodeError::Fault(Fault{address:4096,access:EXECUTE,present:true}));
    assert_eq!((w.fetched,w.decoded,w.rule_hits),(6,1,0));
    struct Ext(Rc<RefCell<Vec<u64>>>);
    impl ExternalMemory for Ext {
        fn fetch(&self,a:u64)->Result<(u8,ByteSource),Fault> {
            self.0.borrow_mut().push(a);
            let raw=[0xb8,0x11,0x22,0x33,0x44];
            let src=[(1,93,2),(17,8,9),(1,97,2),(1,99,2),(17,310,9)];
            let i=usize::try_from(a).unwrap();
            let &(frame,offset,mapping)=src.get(i).ok_or(Fault{address:a,access:EXECUTE,present:false})?;
            Ok((raw[i],ByteSource{frame,offset,mapping}))
        }
        fn read(&self,_:u64,_:&mut[u8])->Result<(),Fault>{unreachable!()}
        fn write(&self,_:u64,_:&[u8])->Result<(),Fault>{unreachable!()}
        fn permits(&self,_:u64,_:usize,_:u8)->bool{false}
        fn epoch(&self)->u64{0}
        fn authorized(&self,_:u64,_:ByteSource)->bool{false}
    }
    let calls=Rc::new(RefCell::new(Vec::new()));
    let ext=Memory::external(Box::new(Ext(calls.clone())));
    let mut w=Work::default();let r=resolve(&mut s,&ext,0,&mut w);assert!(!r.contiguous);
    assert_eq!(&*calls.borrow(),&[0,1,2,3,4]);assert_eq!(w.fetched,5);
    let h=idx.insert_fast(0,&r).unwrap();idx.write(1,96,1);assert_eq!(idx.get(h),Some(r.id));
    idx.write(17,8,1);assert_eq!(idx.get(h),None);
    let h=idx.insert_fast(0,&r).unwrap();idx.remap(9);assert_eq!(idx.get(h),None);
}
struct Out(Vec<(u32,Vec<u8>)>);
impl Io for Out {
    fn write(&mut self,fd:u32,bytes:&[u8])->i64 {self.0.push((fd,bytes.to_vec()));bytes.len() as i64}
}
#[test]
fn real_budget_observe_only_order_counters_and_first_write() {
    let mut body=FIRST.to_vec();
    body.extend([0xbf,37,0,0,0,0xb8,60,0,0,0,0x0f,5]);
    let mut e=Engine::new(0x400000,0x3000);
    let c=e.new_frame(&body);e.map(0x401000,c,READ|EXECUTE).unwrap();
    let d=e.new_frame(b"A");e.map(0x402000,d,READ).unwrap();
    e.cpu.pc=0x401000;
    assert!(e.observe_learning(false));
    let mut out=Out(Vec::new());
    assert_eq!(e.run(0,&mut out),Stop::Budget);assert_eq!(e.work,Work::default());assert!(e.catalog_export().is_empty());
    for i in 0..5 {
        assert_eq!(e.run(1,&mut out),Stop::Budget);
        assert_eq!((e.work.fetched,e.work.decoded,e.work.retired,e.work.units,e.work.unique_starts),
                   ([5,10,17,22,24][i],(i+1) as u64,(i+1) as u64,(i+1) as u64,(i+1) as u64));
        if i<4 {assert!(out.0.is_empty());}
    }
    assert_eq!(out.0,[(1,b"A".to_vec())]);
    let events=e.catalog_export();assert_eq!(&events[..9],b"SDLEARN1\x03");
    let u32_at=|i|u32::from_le_bytes(events[i..i+4].try_into().unwrap());
    assert_eq!(u32_at(9),5);
    let mut pos=13;for (i,off) in STARTS.into_iter().enumerate() {
        assert_eq!(u32_at(pos),0x1000+off as u32);
        let len=u32_at(pos+4) as usize;pos+=8;
        let record=read_record(&events[pos..pos+len]).unwrap();
        assert_eq!(record.rule.length,[5,5,7,5,2][i]);
        assert_eq!(record.bytes.as_slice(),&FIRST[off as usize..off as usize+record.rule.length as usize]);
        pos+=len;
    }
    assert_eq!(pos,events.len());assert!(e.catalog_export().is_empty());
    assert_eq!(e.run(3,&mut out),Stop::Exit(37));
    assert_eq!((e.work.fetched,e.work.decoded,e.work.rule_hits,e.work.retired,e.work.units,e.work.unique_starts),(36,7,1,8,8,8));
    assert_eq!(out.0.len(),1);
}
#[test]
fn static_forbidden_keeps_the_original_observation_and_error_order() {
    for (raw,len) in [(&[0x66,0x50][..],2),(&[0x67,0xff,0x30][..],3)] {
        let mut e=Engine::new(0,4096);let frame=e.new_frame(raw);
        e.map(0,frame,READ|EXECUTE).unwrap();e.static_process();assert!(e.observe_learning(false));
        let mut io=Out(Vec::new());
        assert_eq!(e.run(1,&mut io),Stop::Unsupported);
        assert_eq!((e.work.fetched,e.work.decoded,e.work.units,e.work.retired,e.work.unique_starts),(len,1,0,0,1));
        let events=e.catalog_export();assert_eq!(&events[..9],b"SDLEARN1\x03");
        assert_eq!(u32::from_le_bytes(events[9..13].try_into().unwrap()),1);
        assert_eq!(e.run(1,&mut io),Stop::Unsupported);
        assert_eq!(e.work.placement_hits,1);assert!(e.catalog_export().is_empty());
    }
}

#[test]
fn compressed_prefixes_split_on_the_first_new_byte_in_any_order() {
    // A single mov prefix, then splits both before and below earlier forks.
    let values = [0x12345678u32, 0x22345678, 0x12341178, 0x12335678, 0x12345677, 0x12341177];
    let mut raw = Vec::new();
    for v in values { raw.push(0xb8); raw.extend_from_slice(&v.to_le_bytes()); }
    let memory = mapped(&raw);
    for first in 0..values.len() {
        let mut s = RuleStore::default();
        let mut w = Work::default();
        let mut ids = [0; 6];
        for step in 0..values.len() {
            let i = (step + first) % values.len();
            ids[i] = resolve(&mut s, &memory, (5*i) as u64, &mut w).id;
            for prior in 0..=step {
                let j = (prior + first) % values.len();
                let r = resolve(&mut s, &memory, (5*j) as u64, &mut w);
                assert_eq!((r.id, r.length, s.rule(r.id).instruction), (ids[j], 5, mov(values[j], 0)));
                assert_eq!(s.learn_id(record(&raw[j*5..j*5+5], mov(values[j], 0))), Some(ids[j]));
            }
            assert!(s.forks.len() <= step);
            assert_eq!(s.nodes.len(), s.rules.len() + s.forks.len());
        }
        assert_eq!(w.decoded, values.len() as u64);
    }
}

#[test]
fn a_shorter_local_decode_replaces_an_entire_imported_fork() {
    let mut s = RuleStore::default();
    for k in 1..=3 {
        assert!(s.learn(record(&[0x90, 7, k], Instruction::Nop)));
    }
    let mut w = Work::default();
    let m = mapped(&[0x90, 7, 0]);
    let actual = resolve(&mut s, &m, 0, &mut w);
    assert_eq!((actual.length, w.fetched), (1, 3));
    let other = mapped(&[0x90, 7, 2]);
    assert_eq!(resolve(&mut s, &other, 0, &mut w).id, actual.id);
    assert_eq!((w.fetched, w.decoded, w.rule_hits), (4, 1, 1));
    assert!(!s.learn(record(&[0x90, 7, 2], Instruction::Nop)));
}

#[test]
fn placement_preserves_every_owner_prefix_across_replay_and_rule_hits() {
    struct Prefixes(u16);
    impl ExternalMemory for Prefixes {
        fn fetch_prefix(&self, at: u64, dst: &mut [u8]) -> Result<(ByteSource, usize), Fault> {
            let raw = [0xb8, 1, 2, 3, 4];
            let i = at as usize;
            assert_ne!(self.0 & (1 << i), 0);
            let end = (i + 1..raw.len()).find(|j| self.0 & (1 << j) != 0).unwrap_or(raw.len());
            dst[..end - i].copy_from_slice(&raw[i..end]);
            Ok((ByteSource { frame: i as u32, mapping: 30 + (i as u32 % 2), offset: 17 }, end - i))
        }
        fn fetch(&self, _: u64) -> Result<(u8, ByteSource), Fault> { unreachable!() }
        fn read(&self, _: u64, _: &mut [u8]) -> Result<(), Fault> { unreachable!() }
        fn write(&self, _: u64, _: &[u8]) -> Result<(), Fault> { unreachable!() }
        fn permits(&self, _: u64, _: usize, _: u8) -> bool { false }
        fn epoch(&self) -> u64 { 0 }
        fn authorized(&self, _: u64, _: ByteSource) -> bool { false }
    }
    for mask in (1..32u16).step_by(2) {
        let mem = Memory::external(Box::new(Prefixes(mask)));
        let mut rules = RuleStore::default();
        let mut w = Work::default();
        let packed = rules.resolve_for_placement(&mem, 0, &mut w).unwrap();
        assert_eq!(packed.contiguous, mask == 1);
        let dense = rules.resolve(&mem, 0, &mut w).unwrap();
        let mut index = SpanIndex::new(4);
        let h = index.insert_fast(0, &packed).unwrap();
        let mut n = 0;
        assert!(index.authorize(h, |pc, source| {
            let i = pc as usize;
            let start = (0..=i).rev().find(|j| mask & (1 << j) != 0).unwrap();
            assert_eq!(source, ByteSource {
                frame: start as u32, mapping: 30 + (start as u32 % 2), offset: 17 + (i - start) as u16,
            });
            assert_eq!(dense.sources[i], source);
            n += 1;
            true
        }));
        assert_eq!((n, w.fetched, w.decoded, w.rule_hits), (5, 10, 1, 1));
    }
}
