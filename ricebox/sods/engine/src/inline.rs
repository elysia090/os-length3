//! Bounded, allocation-free working sets, spilling once at N+1 live elements.
use core::mem::MaybeUninit;
use std::collections::VecDeque;

/// Numbered slots never move relative to one another across promotion. Future
/// users are the Copy node/rule stores; the current catalog record owns bytes.
#[allow(dead_code)]
pub(crate) struct InlineBuf<T, const N: usize> {
    len: usize,
    spilled: bool,
    inline: [MaybeUninit<T>; N],
    heap: Vec<T>,
}

impl<T, const N: usize> Default for InlineBuf<T,N> {
    fn default() -> Self {
        Self { len: 0, spilled: false, inline: [const {MaybeUninit::uninit()};N], heap: Vec::new() }
    }
}
#[allow(dead_code)]
impl<T, const N: usize> InlineBuf<T,N> {
    pub fn len(&self)->usize { self.len }
    #[inline]
    pub fn push(&mut self, x:T)->usize {
        let i=self.len;
        if !self.spilled && i<N {
            self.inline[i].write(x);self.len+=1;i
        } else { self.push_cold(x) }
    }
    #[cold] #[inline(never)]
    fn push_cold(&mut self,x:T)->usize {
        if !self.spilled {
            self.heap.reserve(N.saturating_add(1));
            // SAFETY: the initialized prefix has len live T; reserve made
            // room, buffers do not overlap. From now on only heap owns them.
            unsafe {
                core::ptr::copy_nonoverlapping(self.inline.as_ptr().cast::<T>(),self.heap.as_mut_ptr(),self.len);
                self.heap.set_len(self.len);
            }
            self.spilled=true;
        }
        let i=self.heap.len();self.heap.push(x);self.len=i+1;i
    }
    pub fn as_slice(&self)->&[T] {
        if self.spilled { &self.heap } else {
            // SAFETY: 0..len initialized; MaybeUninit<T> has T's alignment/layout.
            unsafe{core::slice::from_raw_parts(self.inline.as_ptr().cast(),self.len)}
        }
    }
    pub fn as_mut_slice(&mut self)->&mut [T] {
        if self.spilled { &mut self.heap } else {
            // SAFETY: same initialized prefix, exclusively borrowed via &mut self.
            unsafe{core::slice::from_raw_parts_mut(self.inline.as_mut_ptr().cast(),self.len)}
        }
    }
}

impl<T,const N:usize> core::ops::Deref for InlineBuf<T,N>{
    type Target=[T];
    #[inline] fn deref(&self)->&[T]{self.as_slice()}
}
impl<T,const N:usize> core::ops::DerefMut for InlineBuf<T,N>{
    #[inline] fn deref_mut(&mut self)->&mut [T]{self.as_mut_slice()}
}
impl<T,const N:usize> Drop for InlineBuf<T,N>{
    fn drop(&mut self){
        if core::mem::needs_drop::<T>() && !self.spilled {
            // SAFETY: slice is precisely the live inline prefix and the
            // MaybeUninit backing never invokes the contained destructors.
            unsafe{core::ptr::drop_in_place(self.as_mut_slice())};
        }
    }
}
impl<T:Copy,const N:usize> InlineBuf<T,N>{
    #[inline] pub fn insert(&mut self,at:usize,value:T){
        let old=self.len();assert!(at<=old);
        self.push(value);
        if at!=old {let live=self.as_mut_slice();live.copy_within(at..old,at+1);live[at]=value;}
    }
}
/// FIFO with 0..=N live elements held inline. Catalog events presently own
/// RuleRecord::bytes; occupied slots are relocated once and destroyed once.
pub(crate) struct SmallQueue<T,const N:usize> {
    head:usize,len:usize,spilled:bool,
    inline:[MaybeUninit<T>;N],
    heap:VecDeque<T>,
}
impl<T,const N:usize> Default for SmallQueue<T,N> {
    fn default()->Self {
        Self{head:0,len:0,spilled:false,inline:[const {MaybeUninit::uninit()};N],heap:VecDeque::new()}
    }
}
impl<T,const N:usize> SmallQueue<T,N> {
    #[inline]
    pub fn push_back(&mut self,value:T) {
        if !self.spilled && self.len<N {
            let room=N-self.head;
            let i=if self.len>=room {self.len-room} else {self.head+self.len};
            self.inline[i].write(value); self.len+=1;
        } else {self.push_back_cold(value)}
    }
    #[cold] #[inline(never)]
    fn push_back_cold(&mut self,value:T) {
        if !self.spilled {
            // Reserve first. No panic can strand a moved inline element.
            self.heap.reserve(N.saturating_add(1));
            while let Some(x)=self.pop_inline() {self.heap.push_back(x);}
            self.spilled=true;
        }
        self.heap.push_back(value);
    }
    pub fn is_empty(&self)->bool { if self.spilled {self.heap.is_empty()}else{self.len==0} }
    pub fn front(&self)->Option<&T> {
        if self.spilled {self.heap.front()} else if self.len==0 {None} else {
            // SAFETY: head belongs to the occupied ring whenever len!=0.
            Some(unsafe{self.inline[self.head].assume_init_ref()})
        }
    }
    fn pop_inline(&mut self)->Option<T> {
        if self.len==0{return None;}
        let i=self.head;self.len-=1;
        self.head=if i+1==N {0}else{i+1};
        // SAFETY: old head was live, and was removed from our ownership first.
        Some(unsafe{self.inline[i].assume_init_read()})
    }
    pub fn pop_front(&mut self)->Option<T> { if self.spilled {self.heap.pop_front()}else{self.pop_inline()} }
}
impl<T,const N:usize> Drop for SmallQueue<T,N> {
    fn drop(&mut self) {
        if core::mem::needs_drop::<T>() {
            while self.pop_inline().is_some() {}
        }
    }
}

#[cfg(test)]
mod tests {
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
}
