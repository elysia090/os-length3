use super::*;
#[test]
fn inline_ids_and_spill(){
    let mut v=InlineBuf::<u64,16>::default();
    for n in 0..16 {assert_eq!(v.push(n),n as usize);}
    assert!(!v.spilled); assert_eq!(v.heap.capacity(),0);
    v.as_mut_slice()[8]=888;
    for n in 16..80 {assert_eq!(v.push(n),n as usize);}
    assert_eq!(v.len(),80);assert_eq!(v.as_slice()[8],888);assert_eq!(v.as_slice()[63],63);
    let mut z=InlineBuf::<u8,0>::default();assert_eq!(z.push(4),0);assert_eq!(z.as_slice(),&[4]);
}
#[test]
fn noncopy_prefix_and_heap_drop_once(){
    use std::{rc::Rc,cell::Cell};
    struct Watch(u32,Rc<Cell<u32>>);
    impl Drop for Watch{fn drop(&mut self){self.1.set(self.1.get()+1);}}
    for n in [0,8,16,17,65,120] {let drops=Rc::new(Cell::new(0));{
        let mut a=InlineBuf::<Watch,16>::default();for i in 0..n {assert_eq!(a.push(Watch(i,drops.clone())),i as usize);}
        assert_eq!(drops.get(),0);assert!(a.iter().enumerate().all(|(i,x)|i==x.0 as usize));
    }assert_eq!(drops.get(),n);}
    let mut v=InlineBuf::<u32,8>::default();for i in 0..256 {v.insert(0,i);}
    assert_eq!(v.as_slice(),&(0..256).rev().collect::<Vec<_>>());
}
#[test]
fn queue_recycles_partial_head_and_spills_with_true_live_count(){
    let mut q=SmallQueue::<usize,16>::default();
    for n in 0..16 {q.push_back(n);}
    for n in 0..257 {assert_eq!(q.front(),Some(&n));assert_eq!(q.pop_front(),Some(n));q.push_back(n+16);}
    assert!(!q.spilled);assert_eq!(q.heap.capacity(),0);
    q.push_back(273);assert!(q.spilled);
    for n in 257..=273 {assert_eq!(q.pop_front(),Some(n));}
    assert!(q.is_empty());assert_eq!(q.front(),None);
    let mut z=SmallQueue::<Box<i32>,0>::default();z.push_back(Box::new(3));assert_eq!(z.pop_front().map(|a|*a),Some(3));
}
#[test]
fn owned_records_release_exactly_once_inline_or_spilled(){
    use std::{rc::Rc,cell::Cell};
    struct Watch(Rc<Cell<u32>>);
    impl Drop for Watch{fn drop(&mut self){self.0.set(self.0.get()+1);}}
    for count in [0,8,16,17,80] {let c=Rc::new(Cell::new(0)); {
        let mut q=SmallQueue::<Watch,16>::default();for _ in 0..count {q.push_back(Watch(c.clone()));}
        if count>0 {drop(q.pop_front());assert_eq!(c.get(),1);}
    }assert_eq!(c.get(),count);}
}
