use super::*;
#[test]
fn a_denied_second_page_commits_only_the_prefix_and_preserves_watcher_order() {
    for second in [None, Some(READ), Some(READ | WRITE)] {
        let mut m = Memory::default();
        let mut ix = SpanIndex::new(2);
        let frame = m.new_frame(&[0; PAGE]);
        m.map(0x1000, frame, READ | WRITE | EXECUTE, &mut ix).unwrap();
        if let Some(p) = second {
            let other=m.new_frame(&[0; PAGE]); m.map(0x2000, other, p, &mut ix).unwrap();
        }
        let src1=m.fetch(0x1ffe).unwrap().1;let src2=m.fetch(0x1fff).unwrap().1;
        let a=ix.insert(0x1ffe,1,&[src1,src2]).unwrap();
        let b=ix.insert(0x1fff,2,&[src2]).unwrap();
        assert_eq!(m.write_file_prefix(0x1ffe,&[1,2,3,4],&mut ix),if second==Some(READ|WRITE){4}else{2});
        assert_eq!(m.read(0x1ffe,2).unwrap(),513);
        if let Some(p)=second {assert_eq!(m.read(0x2000,2).unwrap(),if p==READ{0}else{1027});}
        assert!(ix.get(a).is_none()&&ix.get(b).is_none());
        assert_eq!(ix.work().invalidated,2);
        assert_eq!(ix.work().evictions,0);
        assert_eq!(m.write_file_prefix(0x3000,&[1],&mut ix),0);
        assert_eq!(m.write_file_prefix(0x3000,&[],&mut ix),0);
    }
}
#[test]
fn an_external_provider_sees_one_request_per_attempted_byte_including_the_fault() {
    struct M(Rc<std::cell::RefCell<Vec<(u64,Vec<u8>)>>>);
    impl ExternalMemory for M {
        fn read(&self,_:u64,_:&mut[u8])->Result<(),Fault>{unreachable!()}
        fn write(&self,a:u64,buf:&[u8])->Result<(),Fault>{
            self.0.borrow_mut().push((a,buf.to_vec()));
            if a==7 {Err(Fault{address:a,access:WRITE,present:true})}else{Ok(())}
        }
        fn permits(&self,_:u64,_:usize,_:u8)->bool{unreachable!()}
        fn fetch(&self,_:u64)->Result<(u8,ByteSource),Fault>{unreachable!()}
        fn epoch(&self)->u64{0}
        fn authorized(&self,_:u64,_:ByteSource)->bool{unreachable!()}
    }
    let calls=Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut m=Memory::external(Box::new(M(calls.clone())));
    let mut ix=SpanIndex::new(2);
    assert_eq!(m.write_file_prefix(5,&[11,12,13,14],&mut ix),2);
    assert_eq!(m.write_file_prefix(7,&[],&mut ix),0);
    assert_eq!(*calls.borrow(),vec![(5,vec![11]),(6,vec![12]),(7,vec![13])]);
}
