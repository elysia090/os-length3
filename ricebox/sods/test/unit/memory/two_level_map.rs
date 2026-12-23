use super::*;
#[test]
fn first_eight_and_overflow_share_one_authority_and_order(){
    let mut m=Memory::default();let mut index=SpanIndex::new(32);
    for key in [8u64,2,6,4,10,12,14,0,1,3,5,7,9,11,13] {
        let f=m.new_frame(&[key as u8]);m.map(key<<12,f,READ|WRITE|EXECUTE,&mut index).unwrap();
    }
    {let mut tab=m.maps.borrow_mut();assert_eq!(tab.len,8);assert_eq!(tab.tree.len(),7);
        assert_eq!(tab.keys,[0,2,4,6,8,10,12,14]);
        let mut seen=Vec::new();tab.for_each_ordered(1,13,|entry|seen.push(entry.frame.slot));
        let a=(1..=13).map(|key|tab.get(&key).unwrap().frame.slot).collect::<Vec<_>>();
        assert_eq!(seen,a);assert!(tab.overlaps(13,14));assert!(!tab.overlaps(15,18));}
    m.address_range(0,15*4096);let view=m.address_view();assert!(view.resolve(0,1,WRITE).is_some());
    for key in [0u64,1,2,3,14,13]{let addr=key<<12;let before=m.fetch(addr).unwrap().1;let h=index.insert(addr,4,&[before]).unwrap();
        m.protect(addr,READ,&mut index).unwrap();assert!(index.get(h).is_none());assert!(view.resolve(addr,1,WRITE).is_none());
        assert!(m.fetch(addr).unwrap_err().present);assert_eq!(m.read(addr,1).unwrap(),key);
        let new=m.new_frame(&[0x90]);m.map(addr,new,READ|EXECUTE,&mut index).unwrap();
        assert_eq!(m.fetch(addr).unwrap().0,0x90);assert!(view.resolve(addr,1,READ).is_none());m.unmap(addr,&mut index);
        assert!(!m.fetch(addr).unwrap_err().present);
        let tab=m.maps.borrow();assert!(tab.get(&key).is_none());assert!(!tab.tree.contains_key(&key));
    }
    drop(m);assert!(view.resolve(4*4096,1,READ).is_none());
}
#[test]
fn an_external_single_byte_grant_never_becomes_a_page_grant(){
    struct Ext(Rc<RefCell<Vec<u64>>>);
    impl ExternalMemory for Ext {
        fn fetch(&self,a:u64)->Result<(u8,ByteSource),Fault>{self.0.borrow_mut().push(a);
            if a==0x1002{Ok((0xb8,ByteSource{frame:1,offset:2,mapping:7}))}
            else {Err(Fault{address:a,access:EXECUTE,present:true})}}
        fn read(&self,_:u64,_:&mut[u8])->Result<(),Fault>{unreachable!()}
        fn write(&self,_:u64,_:&[u8])->Result<(),Fault>{unreachable!()}
        fn permits(&self,_:u64,_:usize,_:u8)->bool{false}
        fn epoch(&self)->u64{4}
        fn authorized(&self,_:u64,_:ByteSource)->bool{false}
    }
    use crate::execution::instruction_rules::{RuleStore,Work,DecodeError};
    let calls=Rc::new(RefCell::new(Vec::new()));let m=Memory::external(Box::new(Ext(calls.clone())));
    let mut w=Work::default();let mut r=RuleStore::default();
    let err=r.resolve(&m,0x1002,&mut w).err().unwrap();
    assert_eq!(err,DecodeError::Fault(Fault{address:0x1003,access:EXECUTE,present:true}));
    assert_eq!(&*calls.borrow(),&[0x1002,0x1003]);assert_eq!(w.fetched,1);
}
#[test]
fn max_length_does_not_probe_the_sixteenth_byte(){
    use crate::execution::instruction_rules::{RuleStore,Work,DecodeError};
    let mut m=Memory::default();let mut idx=SpanIndex::new(8);let mut body=[0u8;4096];
    body[4081..].fill(0x66);let f=m.new_frame(&body);m.map(0,f,READ|EXECUTE,&mut idx).unwrap();
    let mut r=RuleStore::default();let mut w=Work::default();
    assert_eq!(r.resolve(&m,4081,&mut w).err().unwrap(),DecodeError::TooLong);assert_eq!(w.fetched,15);
}
