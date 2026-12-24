use super::*;
use crate::{
    mem::index::ByteSource,
    mem::{ExternalMemory, Fault, PAGE, READ, WRITE},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Sink {
    snapshot: bool,
    offers: Vec<(bool, u32, usize, Vec<u8>)>,
    reply: Option<i64>,
}
impl Sink {
    fn record(&mut self, copied: bool, fd: u32, bytes: &[u8]) -> i64 {
        self.offers.push((copied, fd, bytes.as_ptr() as usize, bytes.to_vec()));
        self.reply.unwrap_or(bytes.len() as i64)
    }
    fn copy(&mut self, fd: u32, bytes: &[u8]) -> i64 {
        self.record(true, fd, bytes)
    }
}
impl Io for Sink {
    fn write(&mut self, fd: u32, bytes: &[u8]) -> i64 {
        self.record(false, fd, bytes)
    }
    fn snapshot_sink(&self) -> Option<fn(&mut Self, u32, &[u8]) -> i64> {
        self.snapshot.then_some(Self::copy)
    }
}

#[test]
fn output_uses_current_authorized_mapping_and_only_certified_sink_gets_its_page() {
    let (mut memory, mut ix) = (Memory::default(), SpanIndex::new(16));
    let base = 0x1000u64 + (1 << 32);
    let bytes: Vec<_> = (0..PAGE).map(|i| (i % 239) as u8).collect();
    let first = memory.new_frame(&bytes);
    let second = memory.new_frame(&[77; PAGE]);
    memory.map(base, first, READ | WRITE, &mut ix).unwrap();
    memory.map(base + PAGE as u64, second, READ, &mut ix).unwrap();
    memory.map(base + 2 * PAGE as u64, first, WRITE, &mut ix).unwrap();
    memory.map(base & 0xffff_ffff, second, READ, &mut ix).unwrap();
    let mut copy = Sink { snapshot: true, ..Sink::default() };
    let mut raw = Sink::default();
    for (off, n) in [(0, PAGE), (1, 1), (17, 19), (4095, 1)] {
        // Existing public AddressView requires a registered logical range, but
        // the Linux read contract (bytes()) checks the ordinary page mapping.
        let offered = memory.output_slice(base + off as u64, n).unwrap().unwrap().as_ptr() as usize;
        let expected = &bytes[off..off+n];
        for (fast, io) in [(true, &mut copy), (false, &mut raw)] {
            assert_eq!(output_bytes(&memory, io, 2, base + off as u64, n), Ok(n as i64));
            let (did_copy, fd, p, data) = io.offers.pop().unwrap();
            assert_eq!((did_copy, fd), (fast, 2));
            assert_eq!(p == offered, fast);
            assert_eq!(data, expected);
        }
    }
    // A mapped alias without READ is denied, although its physical frame is readable at base.
    assert_eq!(output_bytes(&memory,&mut copy,1,base + 2*PAGE as u64,1),
               Err(Fault {address:base+2*PAGE as u64,access:READ,present:true}));
    assert!(copy.offers.is_empty());
    let next = base + PAGE as u64;
    assert_eq!(output_bytes(&memory,&mut copy,1,next-1,2),Ok(2));
    assert_eq!(copy.offers.last().unwrap().0,false);
    assert_eq!(copy.offers.pop().unwrap().3,[bytes[PAGE-1],77]);
    memory.protect(next,WRITE,&mut ix).unwrap();
    assert_eq!(output_bytes(&memory,&mut copy,1,next-1,2),
               Err(Fault{address:next,access:READ,present:true}));
    memory.unmap(next,&mut ix);
    assert_eq!(output_bytes(&memory,&mut copy,1,next-1,2),
               Err(Fault{address:next,access:READ,present:false}));
    assert!(copy.offers.is_empty());
    memory.address_hook(Some(1));
    assert_eq!(output_bytes(&memory,&mut copy,1,base,1),Ok(1));
    assert!(!copy.offers.pop().unwrap().0);
    assert_eq!(output_bytes(&memory,&mut copy,1,next,0),Ok(0));
    let (snap,_,_,empty)=copy.offers.pop().unwrap();assert!(!snap && empty.is_empty());
}

struct Source(Rc<RefCell<Vec<(u64,usize)>>>);
impl ExternalMemory for Source {
    fn read(&self, address:u64, bytes:&mut [u8])->Result<(),Fault> {
        self.0.borrow_mut().push((address,bytes.len()));
        if address==123 {return Err(Fault{address,access:READ,present:false})}
        bytes.fill(11); Ok(())
    }
    fn permits(&self,_:u64,_:usize,_:u8)->bool { panic!("extra observable permission probe") }
    fn fetch(&self,_:u64)->Result<(u8,ByteSource),Fault> { unreachable!() }
    fn write(&self,_:u64,_:&[u8])->Result<(),Fault> { unreachable!() }
    fn epoch(&self)->u64 { 0 }
    fn authorized(&self,_:u64,_:ByteSource)->bool { false }
}

#[test]
fn external_read_including_zero_stays_single_before_offer_and_preserves_error_priority() {
    let reads=Rc::new(RefCell::new(Vec::new()));
    let mut m=Memory::external(Box::new(Source(reads.clone())));
    let mut ix=SpanIndex::new(8);
    let mut p=LinuxProcessState::new(0x80000);
    let mut io=Sink{snapshot:true,..Sink::default()};
    let call=|io:&mut Sink,p:&mut LinuxProcessState,m:&mut Memory,ix:&mut SpanIndex,fd:u64,address:u64,len:u64|{
        let mut cpu=Cpu::default();cpu.registers[0]=1;cpu.registers[7]=fd;
        cpu.registers[6]=address;cpu.registers[2]=len;p.syscall(&mut cpu,m,ix,io)
    };
    assert!(matches!(call(&mut io,&mut p,&mut m,&mut ix,9,USER_END,u64::MAX),SyscallOutcome::Value(-9)));
    assert!(matches!(call(&mut io,&mut p,&mut m,&mut ix,1,USER_END,0),SyscallOutcome::Value(-14)));
    assert!(matches!(call(&mut io,&mut p,&mut m,&mut ix,1,USER_END-1,2),SyscallOutcome::Value(-14)));
    assert!(reads.borrow().is_empty() && io.offers.is_empty());
    // An empty write moves nothing, so Linux never touches its address.
    assert!(matches!(call(&mut io,&mut p,&mut m,&mut ix,1,123,0),SyscallOutcome::Value(0)));
    assert_eq!(reads.borrow().as_slice(),[(123,0)]);assert!(io.offers.is_empty());
    // A count above the transfer limit is capped and read a page at a time.
    assert!(matches!(call(&mut io,&mut p,&mut m,&mut ix,1,123,1<<31),SyscallOutcome::Value(-14)));
    assert_eq!(reads.borrow_mut().pop(),Some((123,PAGE)));assert!(io.offers.is_empty());
    assert!(matches!(call(&mut io,&mut p,&mut m,&mut ix,(1<<32)|2,34,0),SyscallOutcome::Value(0)));
    assert_eq!(io.offers.pop().map(|(s,fd,_,b)|(s,fd,b)),Some((false,2,vec![])));
    for &(reply,ok) in &[(i32::MIN as i64,true),(-1,true),(0,true),(2,true),(3,false),
                          (i32::MAX as i64+1,false),(i32::MIN as i64-1,false)] {
        io.reply=Some(reply);
        let out=call(&mut io,&mut p,&mut m,&mut ix,1,4095,2);
        match out {SyscallOutcome::Value(n)=>{assert!(ok);assert_eq!(n,reply);}
                   SyscallOutcome::Unsupported=>assert!(!ok),other=>panic!("{other:?}")}
        assert_eq!(io.offers.pop().map(|(s,fd,_,b)|(s,fd,b)),Some((false,1,vec![11,11])));
    }
    assert_eq!(reads.borrow().as_slice(),[(123,0),(34,0),(4095,2),(4095,2),
        (4095,2),(4095,2),(4095,2),(4095,2),(4095,2)]);
}

#[test]
fn crossing_output_borrows_only_a_fully_checked_contiguous_range() {
    let (mut memory, mut index) = (Memory::default(), SpanIndex::new(8));
    let base = 0x1_0000_1000;
    let step = PAGE as u64;
    let frames = memory.new_frame_run(&[&[1; PAGE], &[2; PAGE], &[3; PAGE], &[4; PAGE]]);
    for (i, frame) in frames.iter().copied().enumerate() {
        memory.map(base + i as u64 * step, frame, READ, &mut index).unwrap();
    }
    memory.address_range(base + 7, 4 * step - 16);
    let at = base + step - 3;
    let n = 2 * PAGE + 7;
    let expected = [&[1; 3][..], &[2; PAGE], &[3; PAGE], &[4; 4]].concat();
    let mut sink = Sink { snapshot: true, reply: Some(2), ..Sink::default() };
    assert_eq!(output_bytes(&memory, &mut sink, 1, at, n), Ok(2));
    let (borrowed, _, _, data) = sink.offers.pop().unwrap();
    assert!(borrowed);
    assert_eq!(data, expected);
    for (start, length) in [(base + 6, PAGE), (base + 2 * step, 2 * PAGE - 8)] {
        assert_eq!(output_bytes(&memory, &mut sink, 1, start, length), Ok(2));
        assert!(!sink.offers.pop().unwrap().0);
    }
    sink.snapshot = false;
    assert_eq!(output_bytes(&memory, &mut sink, 1, at, n), Ok(2));
    let (borrowed, _, _, data) = sink.offers.pop().unwrap();
    assert!(!borrowed);
    assert_eq!(data, expected);
    sink.snapshot = true;
    let changed = base + step;
    memory.protect(changed, WRITE, &mut index).unwrap();
    for present in [true, false] {
        assert_eq!(
            output_bytes(&memory, &mut sink, 1, at, n),
            Err(Fault { address: changed, access: READ, present })
        );
        assert!(sink.offers.is_empty());
        memory.unmap(changed, &mut index);
    }
    // An alias in the same allocation is not the next physical page.
    memory.map(changed, frames[2], READ, &mut index).unwrap();
    memory.address_range(base, 4 * step);
    assert_eq!(output_bytes(&memory, &mut sink, 1, at, n), Ok(2));
    let (borrowed, _, _, data) = sink.offers.pop().unwrap();
    assert!(!borrowed);
    assert_eq!(data, [&[1; 3][..], &[3; 2 * PAGE], &[4; 4]].concat());
}
