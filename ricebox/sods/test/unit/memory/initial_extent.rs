use super::*;
use super::byte_stream::{Miss, Transfer};
use super::initial_extent::RetiredPages;

const VA: u64 = 0x401000;
const P: u64 = PAGE as u64;

fn image(compact: bool, perms: u8) -> (Memory, SpanIndex, Vec<FrameHandle>) {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(128);
    let frames = memory.new_frame_run(&[&[][..]; 21]);
    memory.map(VA, frames[0], perms, &mut index).unwrap();
    let end = VA + 21 * P;
    if compact {
        memory.register_load_tail((VA >> 12) + 1, &frames[1..], perms, VA + 16, end);
    } else {
        for (i, &f) in frames.iter().enumerate().skip(1) {
            memory.map(VA + i as u64 * P, f, perms, &mut index).unwrap();
        }
    }
    memory.address_range(VA + 16, end - (VA + 16));
    (memory, index, frames)
}

#[test]
fn range_identity_and_byte_authority_survive_materialization_and_remap() {
    for compact in [false, true] {
        let (mut m, mut ix, frames) = image(compact, READ | WRITE | EXECUTE);
        let end = VA + 21 * P;
        let av = m.address_view();
        let ptr = av.resolve(VA + 16, end - VA - 16, READ).unwrap();
        assert_eq!(av.resolve(end - 1, 1, WRITE), Some(ptr + (end - VA - 17) as usize));
        assert_eq!(av.resolve(VA + 15, 2, READ), None);
        assert_eq!(av.resolve(end - 1, 2, READ), None);
        let q = m.fetch(VA + 5 * P + 8).unwrap().1;
        let a = ix.insert(VA + 5 * P + 8, 88, &[q]).unwrap();
        assert_eq!((q.frame, q.mapping, q.offset), (5, 5, 8));
        m.map(0xa00000, frames[5], READ | WRITE | EXECUTE, &mut ix).unwrap();
        let qalias = m.fetch(0xa00008).unwrap().1;
        let b = ix.insert(0xa00008, 89, &[qalias]).unwrap();
        let qnext = m.fetch(VA + 6 * P + 8).unwrap().1;
        let c = ix.insert(VA + 6 * P + 8, 90, &[qnext]).unwrap();
        m.protect(VA + 5 * P, READ | EXECUTE, &mut ix).unwrap();
        assert_eq!((ix.get(a), ix.get(b), ix.get(c)), (None, Some(89), Some(90)));
        assert!(av.resolve(VA + 5 * P - 1, 2, WRITE).is_none());
        assert!(av.resolve(VA + 5 * P - 1, 2, READ).is_some());
        m.write(0xa00008, 1, 77, &mut ix).unwrap();
        assert_eq!(ix.get(b), None);
        assert_eq!(m.read(VA + 5 * P + 8, 1), Ok(77));
        m.unmap(VA + 6 * P, &mut ix);
        assert_eq!(ix.get(c), None);
        assert!(!m.mapped(VA + 6 * P));
        assert!(av.resolve(VA + 6 * P - 1, 2, READ).is_none());
        m.unmap(VA + 5 * P, &mut ix);
        assert!(m.mapped(0xa00000));
        let fresh = m.new_frame(&[3; 64]);
        m.map(VA + 5 * P, fresh, READ | EXECUTE, &mut ix).unwrap();
        let now = m.fetch(VA + 5 * P + 8).unwrap().1;
        assert_ne!(now.mapping, q.mapping);
        assert_eq!(m.read(VA + 5 * P + 8, 1), Ok(3));
        assert!(av.resolve(VA + 5 * P + 8, 1, READ).is_none());
        m.address_range(VA + 5 * P, P);
        assert!(av.resolve(VA + 5 * P + 8, 1, READ).is_some());
        m.address_range(VA + 8 * P + 32, 32);
        assert!(av.resolve(VA + 8 * P + 32, 32, READ).is_some());
        assert!(av.resolve(VA + 8 * P - 1, 40, READ).is_some());
        for i in 0..21 { m.unmap(VA + i * P, &mut ix); }
        assert!(!m.maps.borrow().overlaps(VA >> 12, end >> 12));
        assert_eq!(m.read(0xa00008, 1), Ok(77));
    }
}

#[test]
fn explicit_and_original_rows_have_the_same_limits_at_every_page_boundary() {
    let mut samples = Vec::new();
    for compact in [false, true] {
        let (mut m, mut ix, _) = image(compact, READ | WRITE);
        let av = m.address_view();
        let base = av.resolve(VA + 16, 1, READ).unwrap();
        m.protect(VA + 10 * P, READ, &mut ix).unwrap();
        m.unmap(VA + 12 * P, &mut ix);
        let mut out = Vec::new();
        for i in 0..=21 {
            for address in [VA + i * P - 1, VA + i * P, VA + i * P + 1] {
                for width in [1,2,4,8,16,4095,4096,4097] {
                    for access in [READ, WRITE, EXECUTE] {
                        out.push(av.resolve(address,width,access).map(|p|p as i64-base as i64));
                    }
                }
            }
        }
        samples.push(out);
    }
    assert_eq!(samples[0], samples[1]);
}

#[test]
fn streaming_copy_uses_implicit_source_destination_and_stops_at_nul() {
    for compact in [false, true] {
        for (src, dst) in [(VA + 200, VA + 7*P), (VA + 7*P, VA + 200), (VA + 7*P, VA + 8*P)] {
            let (mut m, mut ix, _) = image(compact, READ | WRITE);
            for (i,&v) in [70u8,71,72,0,99].iter().enumerate() {
                m.write(src+i as u64, 1, v as u64, &mut ix).unwrap();
                m.write(dst+i as u64, 1, 0xcc, &mut ix).unwrap();
            }
            {
                let mut streams = m.byte_streams(&ix, true).unwrap();
                assert!(matches!(streams.transfer(src, dst, 1), Transfer::Loaded(70, None)));
                assert!(matches!(streams.transfer(src, dst, 48), Transfer::Written {count:4,last:0}));
            }
            assert_eq!(m.bytes(dst,5).unwrap(),[70,71,72,0,0xcc]);
        }
    }
}

#[test]
fn stream_distinguishes_unmapped_protected_and_exhausted_budget_in_order() {
    for compact in [false, true] {
        let (mut m, mut ix, _) = image(compact, READ | WRITE);
        let src=VA+2*P; let dst=VA+3*P;
        m.write(src,1,77,&mut ix).unwrap();
        m.protect(dst,READ,&mut ix).unwrap();
        {
            let mut s=m.byte_streams(&ix,true).unwrap();
            assert!(matches!(s.transfer(src,dst,1),Transfer::Loaded(77,None)));
            assert!(matches!(s.transfer(src,dst,12),Transfer::Loaded(77,Some(Miss::Fault(Fault{address,access:WRITE,present:true}))) if address==dst));
        }
        m.unmap(src,&mut ix);
        assert!(matches!(m.byte_streams(&ix,true).unwrap().transfer(src,dst,12),
            Transfer::BeforeLoad(Miss::Fault(Fault{address,access:READ,present:false})) if address==src));
        assert_eq!(m.read(dst,1),Ok(0));
    }
}

#[test]
fn repeated_move_both_directions_uses_page_and_logical_end_without_fallback() {
    for compact in [false,true] {
        for width in [1,2,4,8] {
            for backward in [false,true] {
                for (s,d) in [(0u64,2u64),(3,0),(3,4)] {
                    let (mut m, mut ix, _) = image(compact,READ | WRITE);
                    let src=VA+s*P+64;let dst=VA+d*P+128;
                    let len=8*width;
                    let want=(0..len).map(|i|(31+i*11) as u8).collect::<Vec<_>>();
                    for (i,&v) in want.iter().enumerate(){m.write(src+i as u64,1,v as u64,&mut ix).unwrap();}
                    let off=if backward {(len-width) as u64}else{0};
                    assert_eq!(m.repeated_move(src+off,dst+off,width,backward,8,true),Ok(8));
                    assert_eq!(m.bytes(dst,len).unwrap(),want);
                    m.protect(dst & !4095,READ,&mut ix).unwrap();
                    assert_eq!(m.repeated_move(src+off,dst+off,width,backward,8,true),Err(1));
                }
            }
        }
    }
}

#[test]
fn retired_run_union_is_identical_to_a_page_bitmap_for_all_short_patterns() {
    for mask in 0u16..256 {
        for reversed in [false, true] {
            let mut r=RetiredPages::new(0, 8);
            for j in 0..8 {
                let i=if reversed {7-j}else{j};
                if mask & (1<<i)!=0 {r.retire(i);r.retire(i);}
            }
            for a in 0..8 {
                for z in a+1..=8 {
                    let expected=(a..z).all(|i| (mask & (1<<i))!=0);
                    assert_eq!(r.covers(a,z),expected);
                }
            }
            let mut last=None;
            for (a,z) in r.intervals(){
                assert!(a<z);if let Some(p)=last {assert!(p<a);} last=Some(z);
            }
        }
    }
}

#[test]
fn long_retired_query_needs_only_the_maximal_interval_containing_its_start() {
    for n in [16u64,128,1024] {
        let mut r=RetiredPages::new(0, n as usize);
        for k in (0..n).rev().filter(|&k|k!=n/2) {r.retire(k);}
        assert_eq!(r.intervals().len(),2);
        for _ in 0..64 {assert!(!r.covers(0,n));assert!(r.covers(n/2+1,n));}
        r.retire(n/2);assert_eq!(r.intervals().len(),1);assert!(r.covers(0,n));
    }
}

#[test]
fn retired_page_summaries_cover_word_boundaries_without_reviving_a_page() {
    let first = 0x7fff_9000;
    for n in [1usize,16,63,64,65,127,128,129,1536,4095,4096,4097,65535,65536] {
        let mut set = RetiredPages::new(first, n);
        assert_eq!(set.word_count(), 0);
        let mut present = vec![false; n];
        let mut edges = vec![0,1,n/2,n/2+1,n-1,n];
        for center in [63,64,127,128,4095,4096,8192] {
            for k in [center-1,center,center+1] { if k<=n {edges.push(k);} }
        }
        edges.sort_unstable(); edges.dedup();
        for stage in 0..4 {
            if stage==1 {
                for k in (0..n).step_by(2) {
                    set.retire(first+k as u64);
                    present[k]=true;
                }
            } else if stage==2 {
                for k in (0..n).rev().filter(|&k| k!=n/2 && k%2==1) {
                    set.retire(first+k as u64);present[k]=true;
                }
            } else if stage==3 {
                for (k,p) in present.iter_mut().enumerate() {set.retire(first+k as u64);*p=true;}
            }
            let mut prefix = vec![0; n+1];
            for (i, &p) in present.iter().enumerate(){prefix[i+1]=prefix[i]+usize::from(p);}
            for &a in &edges {for &z in &edges {if a<z {
                assert_eq!(set.covers(first+a as u64,first+z as u64),prefix[z]-prefix[a]==z-a,
                    "count={n} stage={stage} [{a},{z})");
            }}}
            if stage!=0 && n==65536 {assert_eq!(set.word_count(),1041);}
            if stage!=0 && n==1536 {assert_eq!(set.word_count(),25);}
        }
    }
}


#[test]
fn removing_an_original_page_preserves_its_alias_until_the_last_release() {
    let (mut memory, mut index, frames) = image(true, READ | WRITE | EXECUTE);
    let page = VA + 13 * P;
    let alias = 0x900000;
    let frame = frames[13];
    memory.map(alias, frame, READ | EXECUTE, &mut index).unwrap();
    let source = memory.fetch(page).unwrap().1;
    let other = memory.fetch(alias).unwrap().1;
    let first = index.insert(page, 7, &[source]).unwrap();
    let second = index.insert(alias, 8, &[other]).unwrap();
    assert!(memory.maps.borrow().get(&(page >> 12)).is_none());
    memory.unmap(page, &mut index);
    memory.unmap(page, &mut index);
    assert!(!memory.mapped(page));
    assert_eq!(index.get(first), None);
    assert_eq!(index.get(second), Some(8));
    assert_eq!(memory.fetch(alias).unwrap().1, other);
    assert_eq!(memory.frames[frame.slot as usize].aliases, 1);
    memory.unmap(alias, &mut index);
    assert_eq!(index.get(second), None);
    let next = memory.new_frame(&[43]);
    assert_eq!(next.slot, frame.slot);
    assert_ne!(next.generation, frame.generation);
    assert!(memory.map(page, frame, READ, &mut index).is_err());
    memory.map(page, next, READ | EXECUTE, &mut index).unwrap();
    let (byte, current) = memory.fetch(page).unwrap();
    assert_eq!(byte, 43);
    assert_ne!(current.mapping, source.mapping);
    memory.unmap(page, &mut index);
    assert!(!memory.mapped(page));
}

#[test]
fn zero_suffix_tracks_physical_aliases_permissions_and_reuse() {
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(32);
    let frames = m.new_load_run(20, true);
    m.register_load_tail(VA >> 12, &frames, READ | WRITE, VA, VA + 20 * P);
    m.address_range(VA, 20 * P);
    let view = m.address_view();
    let target = VA + 17 * P;
    assert_eq!(m.read(target, 8), Ok(0));
    assert_eq!(m.allocations[0].base.initialized(), 0);
    let alias = VA + 80 * P;
    m.map(alias, frames[17], READ | WRITE, &mut ix).unwrap();
    m.write(alias, 8, 0xdead_beef, &mut ix).unwrap();
    assert_eq!(m.read(target, 8), Ok(0xdead_beef));
    assert_eq!(m.allocations[0].base.initialized(), 18 * PAGE);
    assert_eq!(m.read(target + P, 8), Ok(0));
    assert_eq!(m.allocations[0].base.initialized(), 18 * PAGE);
    m.protect(target + P, 0, &mut ix).unwrap();
    assert!(m.read(target + P, 8).unwrap_err().present);
    assert!(view.resolve(target + P - 4, 8, READ).is_none());
    assert_eq!(m.allocations[0].base.initialized(), 18 * PAGE);
    m.unmap(target + P, &mut ix);
    assert!(!m.read(target + P, 8).unwrap_err().present);
    for page in 0..20 {
        m.unmap(VA + page * P, &mut ix);
    }
    assert_eq!(m.read(alias, 8), Ok(0xdead_beef));
    m.unmap(alias, &mut ix);
    assert_eq!(m.allocations[0].base.initialized(), 18 * PAGE);
    m.anonymous(VA, 21 * P, READ | WRITE, false, &mut ix).unwrap();
    assert_eq!(m.allocations.len(), 1);
    assert_eq!(m.read(target, 8), Ok(0));
    assert_eq!(m.read(VA + 20 * P, 8), Ok(0));
    assert!(m.map(alias, frames[17], READ, &mut ix).is_err());
    drop(m);
    assert!(view.resolve(VA, 1, READ).is_none());
}
