//! Owned internal choices use the existing ranked kernel and real I/O
//! remains a distinct action. This is a normalized Source witness, not
//! an x86 decoder test or a guest workload.
use sods_verifieder::{
    compiler::compile,
    execution::{limits,Cut,Execution,Stop},
    model::{Algebra,Cell,Cursor,Phase,Source},
    verifieder::{verify,CheckedPlan,VerificationError},
};

const M:u64=(1<<30)+3;
const TARGET:u64=M*M;
const DEPART:u64=3*M; // includes the retiring branch at 3*(M-1)+2
const START:[u64;3]=[u64::MAX,0,0];

fn cur(phase:usize,at:usize)->Cursor {Cursor{phase,at}}
fn pc(c:Cursor)->u64 {
    // Observed immutable code-position labels; never used to run or bind.
    [0x401000,0x402000][c.phase]+4*c.at as u64
}
fn dst(dst:usize,row:&[u64])->Cell {Cell::Write{dst,row:row.to_vec()}}
fn request(when:&[u64],service:&str)->Cell {
    Cell::Request{when:when.to_vec(),arg:vec![0,1,1,0],service:service.into(),reply:2}
}
fn chart(request_before:Option<bool>)->Source {
    let when=[0,1,0,TARGET.wrapping_neg()];
    let mut body=vec![dst(0,&[1,0,0,2]),dst(1,&[1,1,0,0])]; // d+=2; y+=d
    if request_before==Some(true) {body.push(request(&when,"competing"));}
    body.push(Cell::Redirect{when:when.to_vec(),target:1});
    if request_before==Some(false) {body.push(request(&when,"competing"));}
    let tail=vec![dst(2,&[0,0,0,7]),request(&[0;4],"read")];
    Source{words:3,algebra:Algebra::Affine,phases:vec![
        Phase{next:Some(0),cells:body},
        Phase{next:None,cells:tail},
    ]}
}
fn plan(s:&Source)->CheckedPlan {verify(s,&compile(s).unwrap()).unwrap()}
fn check_work(c:&Cut,p:&CheckedPlan,fuel:u64) {
    let r=limits(p,fuel);
    let w=c.work;
    for (k,n,limit) in [
        ("jump",w.jump_lookups,r.jump_lookups),("terminal",w.terminal_lookups,r.terminal_lookups),
        ("range",w.range_lookups,r.range_lookups),("guard-sites",w.guard_sites,r.guard_sites),
        ("guard-search",w.guard_search,r.guard_search),("guard-terms",w.guard_terms,r.guard_terms),
        ("roots",w.root_solves,r.root_solves),("root-work",w.root_work,r.root_work),
        ("wasm-calls",w.wasm_calls,r.wasm_calls),("wasm",w.wasm_terms,r.wasm_terms),
        ("redirects",w.redirects,r.redirects),("service",w.service_bytes,r.service_bytes),
        ("publication",w.publication_words,r.publication_words),
    ] {
        assert!(n<=limit,"{k}: {n} exceeds verified bound {limit}");
    }
}

fn expected_before_request(fuel:u64)->(Cursor,[u64;3]) {
    if fuel>=DEPART {
        assert!(fuel<=DEPART+1);
        (cur(1,(fuel-DEPART) as usize),[2*M-1,TARGET,7*(fuel-DEPART)])
    } else {
        let (n,tail)=(fuel/3,fuel%3);
        let d=(2*n+2*u64::from(tail!=0)).wrapping_sub(1);
        let y=n*n+if tail==2 {d} else {0};
        (cur(0,tail as usize),[d,y,0])
    }
}

#[test]
fn billion_lap_quadratic_cut_then_one_real_tail_request() {
    assert!(u128::from(M)*u128::from(M) < 1u128<<64);
    let p=plan(&chart(None));
    assert_eq!((p.bound().max_redirects,p.bound().guards,p.bound().max_service_bytes),(1,2,4));
    let mid=3*(M/2)+2;
    for first in [0,1,2,3,mid,DEPART-1,DEPART,DEPART+1,DEPART+2] {
        let mut e=Execution::new(p.clone(),&START,cur(0,0)).unwrap();
        let a=e.grant(first);
        check_work(&a,&p,first);
        assert!(a.work.wasm_calls<128);
        let ticket=if first<DEPART+2 {
            let (at,words)=expected_before_request(first);
            assert_eq!((a.pc,pc(a.pc),a.words, a.used,a.retired,a.stop),
                (at,pc(at),words.to_vec(),first,first,Stop::Budget));
            assert_eq!(a.work.redirects,u128::from(first>=DEPART));
            assert_eq!(a.work.service_bytes,0);
            let left=DEPART+2-first;
            let b=e.grant(left);
            check_work(&b,&p,left);
            assert_eq!((b.pc,pc(b.pc),b.words,b.total_used,b.total_retired,b.work.redirects),
                (cur(1,1),0x402004,vec![2*M-1,TARGET,7],u128::from(DEPART+2),u128::from(DEPART+1),u128::from(first<DEPART)));
            let Stop::Request{service,argument,ticket}=b.stop else {panic!("one real tail request")};
            assert_eq!((service.as_str(),argument),("read",TARGET+7));
            ticket
        } else {
            assert_eq!((a.used,a.retired,a.pc,pc(a.pc),a.words,a.work.redirects,a.work.root_solves),
                (DEPART+2,DEPART+1,cur(1,1),0x402004,vec![2*M-1,TARGET,7],1,1));
            println!("one grant: M={M} first_site_rank={} redirected_retired={DEPART} target={TARGET}                 used={} retired={} pc={:#x} root_solves={} root_work={} wasm_calls={} redirects={} service_bytes={}",
                DEPART-1,a.used,a.retired,pc(a.pc),a.work.root_solves,a.work.root_work,
                a.work.wasm_calls,a.work.redirects,a.work.service_bytes);
            let Stop::Request{service,argument,ticket}=a.stop else {panic!("one real tail request")};
            assert_eq!((service.as_str(),argument),("read",TARGET+7));
            ticket
        };
        for fuel in [0,1,100] {
            let b=e.grant(fuel);
            assert_eq!((b.used,b.retired,b.stop,pc(b.pc),b.work.redirects,b.work.service_bytes),
                (0,0,Stop::Awaiting,0x402004,0,0));
        }
        assert!(e.reply(&ticket,42));
        assert!(!e.reply(&ticket,77));
        let b=e.grant(0);
        assert_eq!((b.total_used,b.total_retired,b.stop,pc(b.pc),b.words),
            (u128::from(DEPART+2),u128::from(DEPART+2),Stop::Exit,0x402008,vec![2*M-1,TARGET,42]));
    }
}

#[test]
fn earlier_sites_win_without_arming_the_alternate_action() {
    let p=plan(&chart(Some(true)));
    let mut e=Execution::new(p.clone(),&START,cur(0,0)).unwrap();
    let branch_lap=4*(M-1);
    let a=e.grant(branch_lap+4);
    check_work(&a,&p,branch_lap+4);
    assert_eq!((a.used,a.retired,a.pc,pc(a.pc),a.work.redirects),
        (branch_lap+3,branch_lap+2,cur(0,2),0x401008,0));
    let Stop::Request{service,argument,ticket}=a.stop else {panic!("earlier real I/O site")};
    assert_eq!((service.as_str(),argument),("competing",TARGET));
    assert!(e.reply(&ticket,8));
    let rise=e.grant(1);
    assert_eq!((rise.used,rise.retired,rise.stop,rise.pc,pc(rise.pc),rise.words,rise.work.redirects),
        (1,1,Stop::Budget,cur(1,0),0x402000,vec![2*M-1,TARGET,8],1));
    assert!(!e.reply(&ticket,0)); // Redirect did not allocate a replacement.
    let p=plan(&chart(Some(false)));
    let b=Execution::new(p.clone(),&START,cur(0,0)).unwrap().grant(branch_lap+3);
    check_work(&b,&p,branch_lap+3);
    assert_eq!((b.used,b.retired,b.pc,b.stop,b.work.service_bytes,b.work.redirects),
        (branch_lap+3,branch_lap+3,cur(1,0),Stop::Budget,0,1));
}

#[test]
fn same_miss_successor_disappears_but_distinct_recurrence_cannot_enter() {
    let same=Source{words:1,algebra:Algebra::Affine,phases:vec![
        Phase{next:Some(0),cells:vec![dst(0,&[1,1]),Cell::Redirect{when:vec![0,0],target:0}]},
    ]};
    let p=plan(&same);
    assert_eq!((p.bound().max_redirects,p.bound().guards),(0,0));
    let fuel=u64::MAX-8;
    let a=Execution::new(p.clone(),&[0],cur(0,0)).unwrap().grant(fuel);
    check_work(&a,&p,fuel);
    assert_eq!((a.used,a.retired,a.pc,a.words,a.stop,a.work.redirects,a.work.root_solves,
        a.work.guard_sites,a.work.service_bytes),
        (fuel,fuel,cur(0,1),vec![fuel.div_ceil(2)],Stop::Budget,0,0,0,0));

    let cycle=Source{words:1,algebra:Algebra::Affine,phases:vec![
        Phase{next:None,cells:vec![Cell::Redirect{when:vec![0,0],target:1}]},
        Phase{next:Some(0),cells:vec![dst(0,&[1,1])]},
    ]};
    let artifact=compile(&cycle).unwrap();
    assert_eq!(verify(&cycle,&artifact).unwrap_err(),
        VerificationError::RedirectCycle{phase:0,at:0,target:1});

    let mut malformed=cycle;
    malformed.phases[0].cells[0]=Cell::Redirect{when:vec![0,0],target:2};
    assert!(compile(&malformed).is_err());
    assert_eq!(verify(&malformed,&artifact).unwrap_err(),VerificationError::Operand{phase:0,at:0});
}

#[test]
fn distinct_owned_charts_obey_the_exact_condensation_height_bound() {
    let s=Source{words:1,algebra:Algebra::Affine,phases:vec![
        Phase{next:Some(0),cells:vec![Cell::Redirect{when:vec![0,0],target:1}]},
        Phase{next:Some(1),cells:vec![Cell::Redirect{when:vec![0,0],target:2}]},
        Phase{next:None,cells:vec![dst(0,&[1,9])]},
    ]};
    let p=plan(&s);
    assert_eq!(p.bound().max_redirects,2);
    let mut r=Execution::new(p.clone(),&[4],cur(0,0)).unwrap();
    let a=r.grant(2);
    check_work(&a,&p,2);
    assert_eq!((a.pc,a.used,a.retired,a.words,a.stop,a.work.redirects,a.work.wasm_calls),
        (cur(2,0),2,2,vec![4],Stop::Budget,2,0));
    let t=r.grant(1);
    assert_eq!((t.pc,t.used,t.retired,t.words,t.stop),(cur(2,1),1,1,vec![13],Stop::Exit));
}
