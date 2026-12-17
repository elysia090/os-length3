use sods_verifieder::{
    compiler::compile,
    execution::{Execution,ExecutionError,Stop,limits},
    model::{Algebra,Cell,Cursor,Phase,Source},
    verifieder::verify,
};

const START:Cursor=Cursor{phase:0,at:0};
fn row(dst:usize,row:&[u64])->Cell {Cell::Write{dst,row:row.to_vec()}}
fn req(when:&[u64],arg:&[u64],service:&str,reply:usize)->Cell {
    Cell::Request{when:when.to_vec(),arg:arg.to_vec(),service:service.into(),reply}
}
fn phase(cells:Vec<Cell>,next:Option<usize>)->Phase {Phase {cells,next}}
fn arithmetic(words:usize,phases:Vec<Phase>)->Source {
    Source {words,algebra:Algebra::Affine,phases}
}
fn wire(src:&Source)->sods_verifieder::verifieder::CheckedPlan {
    verify(src,&compile(src).unwrap()).unwrap()
}
#[derive(Debug,PartialEq,Eq)]
enum Status {Budget,Exit,Zero,Request(String,u64)}
fn observe(s:&Stop)->Status {
    match s {
        Stop::Budget=>Status::Budget, Stop::Exit=>Status::Exit, Stop::Zero=>Status::Zero,
        Stop::Request{service,argument,..}=>Status::Request(service.clone(),*argument),
        _=>panic!("not a runnable cut: {s:?}"),
    }
}
fn checked_word(xs:&[u64],a:&[u64])->u64 {
    let v=a.iter().take(xs.len()).enumerate().map(|(i,k)|xs[i].wrapping_mul(*k));
    v.fold(a[xs.len()],u64::wrapping_add)
}

/// Independent test-only source reference; deliberately does not use tree,
/// rank, CheckedPlan, matrix product, or byte evaluator helpers.
fn oracle(src:&Source,mut pc:Cursor,mut xs:Vec<u64>,mut budget:u64)
    ->(Cursor,Vec<u64>,Status,u64,u64)
{
    let mut used=0;
    loop {
        let p=&src.phases[pc.phase];
        if pc.at==p.cells.len() {
            if let Some(next)=p.next {pc=Cursor{phase:next,at:0};continue;}
            return (pc,xs,Status::Exit,used,used);
        }
        if src.algebra==Algebra::Or&&xs.iter().all(|&x|x==0) {
            return (pc,xs,Status::Zero,used,used);
        }
        if budget==0 {return (pc,xs,Status::Budget,used,used);}
        match &p.cells[pc.at] {
            Cell::Write{dst,row}=>xs[*dst]=checked_word(&xs,row),
            Cell::Transfer{matrix}=>{
                let mut next=Vec::new();
                for r in matrix.chunks_exact(xs.len()+1).take(xs.len()) {
                    let value=if src.algebra==Algebra::Or {
                        r.iter().zip(&xs).map(|(a,b)|a&b).fold(0,|a,b|a|b)
                    } else {checked_word(&xs,r)};
                    next.push(value);
                }
                xs=next;
            }
            Cell::Redirect{when,target}=>{
                if checked_word(&xs,when)==0 {
                    pc=Cursor{phase:*target,at:0};
                    used+=1;budget-=1;
                    continue;
                }
            }
            Cell::CloseWhen{when}=>{
                if checked_word(&xs,when)==0 {
                    pc.at+=1;
                    return (pc,xs,Status::Exit,used+1,used+1);
                }
            }
            Cell::Request{when,arg,service,..}=>{
                if checked_word(&xs,when)==0 {
                    let value=checked_word(&xs,arg);
                    return (pc,xs,Status::Request(service.clone(),value),used+1,used);
                }
            }
        }
        pc.at+=1; used+=1; budget-=1;
    }
}
fn same_cut(src:&Source,plan:&sods_verifieder::verifieder::CheckedPlan,pc:Cursor,words:&[u64],budget:u64) {
    let expect=oracle(src,pc,words.to_vec(),budget);
    let cut=Execution::new(plan.clone(),words,pc).unwrap().grant(budget);
    assert_eq!((cut.pc,cut.words.clone(),observe(&cut.stop),cut.used,cut.retired),expect,
        "entry={pc:?} words={words:?} fuel={budget}");
    let l=limits(plan,budget);
    assert!(cut.work.jump_lookups<=l.jump_lookups);
    assert!(cut.work.terminal_lookups<=l.terminal_lookups);
    assert!(cut.work.range_lookups<=l.range_lookups);
    assert!(cut.work.guard_sites<=l.guard_sites);
    assert!(cut.work.guard_terms<=l.guard_terms);
    assert!(cut.work.guard_search<=l.guard_search);
    assert!(cut.work.root_solves<=l.root_solves);
    assert!(cut.work.root_work<=l.root_work);
    assert!(cut.work.zero_lanes<=l.zero_lanes);
    assert!(cut.work.wasm_terms<=l.wasm_terms);
    assert!(cut.work.service_bytes<=l.service_bytes);
    assert!(cut.work.redirects<=l.redirects);
}
fn next_rand(s:&mut u64)->u64 {
    *s^=*s<<13; *s^=*s>>7; *s^=*s<<17; *s
}

#[test]
fn indexed_fixed_graph_all_interior_cuts_and_changing_payload() {
    let mut seed=0x487171fbadcafe09;
    let mut comparisons=0;
    for i in 0..28 {
        let dimensions=1+i%4;
        let p=1+i%5;
        let source=arithmetic(dimensions,(0..p).map(|k|{
            let cells=(0..(1+(i+k)%7)).map(|m|{
                let row_=(0..=dimensions).map(|_|next_rand(&mut seed)).collect::<Vec<_>>();
                row((m+k)%dimensions,&row_)
            }).collect();
            let next=if i%3==0&&k==p-1 {None}
                else if i%3!=1&&k+1<p {Some(k+1)}
                else {Some(next_rand(&mut seed) as usize%p)};
            phase(cells,next)
        }).collect());
        let plan=wire(&source);
        assert_eq!(1,plan.bound().dimensions-dimensions);
        for (phase,p) in source.phases.iter().enumerate() {
            for at in 0..p.cells.len() {
                for budget in 0..49 {
                    let state=(0..dimensions).map(|_|next_rand(&mut seed)).collect::<Vec<_>>();
                    same_cut(&source,&plan,Cursor{phase,at},&state,budget);
                    comparisons+=1;
                }
            }
            if p.next.is_none() {
                same_cut(&source,&plan,Cursor{phase,at:p.cells.len()},&vec![0;dimensions],0);
            }
        }
    }
    assert!(comparisons>13_000);
    println!("fixed graph reference comparisons={comparisons}");
}

fn multiple_observers()->Source {
    arithmetic(2,vec![
        phase(vec![row(0,&[1,0,2]),row(1,&[0,1,1])],Some(1)),
        phase(vec![
            req(&[1,0,13u64.wrapping_neg()],&[1,1,0],"first",0),
            row(0,&[1,1,0]),
            req(&[1,0,17u64.wrapping_neg()],&[0,1,9],"second",1),
        ],Some(2)),
        phase(vec![row(1,&[0,1,1]),req(&[0,1,8u64.wrapping_neg()],&[1,0,0],"third",1)],Some(1)),
    ])
}

#[test]
fn multiple_rotated_quadratic_observers_and_arbitrary_entry() {
    let source=multiple_observers();
    let plan=wire(&source);
    let mut cases=0;
    for (phase,p) in source.phases.iter().enumerate() {
        for at in 0..p.cells.len() {
            for i in 0..12u64 {
                for j in 0..11u64 {
                    for budget in 0..=31 {
                        same_cut(&source,&plan,Cursor{phase,at},&[i,j],budget);
                        cases+=1;
                    }
                }
            }
        }
    }
    assert_eq!(cases,29_568);
    println!("quadratic guard reference comparisons={cases}");
}

fn triangular(target:u64)->Source {
    arithmetic(2,vec![phase(vec![
        req(&[1,0,target.wrapping_neg()],&[1,0,7],"observe",1),
        row(0,&[1,1,0]), row(1,&[0,1,1]),
    ],Some(0))])
}

#[test]
fn funded_observation_at_a_million_laps_and_exact_tie() {
    let target=500_002_500_003u64;
    let source=triangular(target);
    let plan=wire(&source);
    let mut run=Execution::new(plan.clone(),&[0,0],START).unwrap();
    let n=1_000_003;
    let before=run.grant(3*n);
    assert_eq!((before.words, before.pc, before.retired, before.stop),(vec![target,n],START,3*n,Stop::Budget));
    assert!(before.work.wasm_calls<30);
    assert!(before.work.root_solves<=1);
    let empty=run.grant(0);
    assert_eq!((empty.used,empty.stop),(0,Stop::Budget));
    let issue=run.grant(1);
    let Stop::Request{service,argument,ticket}=issue.stop else {panic!("event not observed")};
    assert_eq!((service.as_str(),argument,issue.used,issue.retired,issue.pc),("observe",target+7,1,0,START));
    assert_eq!(run.grant(50).stop,Stop::Awaiting);
    assert!(run.reply(&ticket,9));
    assert!(!run.reply(&ticket,55));
    let after=run.grant(2);
    assert_eq!((after.pc,after.words,after.used,after.retired,after.total_retired),
        (START,vec![target+9,10],2,2,u128::from(3*n+3)));

    let mut direct=Execution::new(plan,&[0,0],START).unwrap();
    let cut=direct.grant(3*n+1);
    assert_eq!((cut.pc,cut.words,cut.used,cut.retired),(START,vec![target,n],3*n+1,3*n));
    assert!(matches!(cut.stop,Stop::Request{argument,..} if argument==target+7));
}

#[test]
fn a_65_bit_first_rank_never_becomes_a_false_funded_stop() {
    let plan=wire(&triangular(0));
    let mut run=Execution::new(plan,&[1,2],START).unwrap();
    let grant=u64::MAX;
    let cut=run.grant(grant);
    let k=u128::from(grant/3);
    let expected=(1+k*2+k*(k-1)/2) as u64;
    assert_eq!((cut.pc,cut.words,cut.stop,cut.used,cut.retired),
        (START,vec![expected,(2+k) as u64],Stop::Budget,grant,grant));
    assert!(cut.work.wasm_calls<66);
    assert_eq!(cut.work.root_solves,1);
    println!("65-bit horizon: retired={} kernel terms={}",cut.retired,cut.work.wasm_terms);
}

#[test]
fn indexed_transfer_over_generation_fixed_functional_graph() {
    // Phase is the generation-fixed pointer, not routed by a guest fallback.
    // 0 leads to a 2-cycle with nonidentical amounts at the two indexed nodes.
    let plan=wire(&arithmetic(1,vec![
        phase(vec![row(0,&[1,5])],Some(2)),
        phase(vec![row(0,&[1,2])],Some(2)),
        phase(vec![row(0,&[1,3])],Some(1)),
    ]));
    let grant=(1u64<<60)+1;
    let cut=Execution::new(plan,&[19],START).unwrap().grant(grant);
    assert_eq!((cut.pc,cut.words,cut.used),(Cursor{phase:2,at:0},vec![24+5*(1u64<<59)],grant));
    assert_eq!(cut.work.wasm_calls,2);
    assert_eq!(cut.work.guard_sites,0);
}

fn relation(n:usize,edges:&[(usize,usize)])->Source {
    let d=n+1;
    let mut matrix=vec![0;d*d];
    matrix[d*d-1]=u64::MAX;
    for &(r,s) in edges {matrix[s*d+r]=u64::MAX;}
    Source{words:n,algebra:Algebra::Or,
        phases:vec![phase(vec![Cell::Transfer{matrix}],Some(0))]}
}

#[test]
fn or_fanout_merge_stops_at_first_zero_with_no_xor_cancellation() {
    for edges in [&[(0,1),(0,2),(1,3),(2,3)][..],&[(0,1),(1,2),(2,1),(2,3)][..]] {
        let source=relation(4,edges);
        let plan=wire(&source);
        for i in 0..256u64 {
            let words=[i&3,(i>>2)&3,(i>>4)&3,(i>>6)&3];
            for budget in 0..=8 {same_cut(&source,&plan,START,&words,budget);}
        }
    }
    let p=wire(&relation(4,&[(0,1),(0,2),(1,3),(2,3)]));
    let cut=Execution::new(p,&[0x9,0,0,0],START).unwrap().grant(u64::MAX);
    assert_eq!((cut.stop,cut.words,cut.used,cut.retired),(Stop::Zero,vec![0;4],3,3));
    assert_eq!(cut.work.wasm_calls,2);
}

#[test]
fn acknowledgement_is_owner_local_and_survives_code_only_invalidation() {
    let a=arithmetic(1,vec![phase(vec![req(&[0,0],&[1,3],"read",0),row(0,&[1,1])],None)]);
    let b=arithmetic(1,vec![phase(vec![row(0,&[0,999]),row(0,&[1,23])],None)]);
    let wrong=arithmetic(0,vec![phase(vec![Cell::Transfer{matrix:vec![1]}],None)]);
    let pa=wire(&a);
    let mut first=Execution::new(pa.clone(),&[2],START).unwrap();
    let mut second=Execution::new(pa,&[4],START).unwrap();
    let Stop::Request{ticket:ours,..}=first.grant(1).stop else {panic!()};
    let Stop::Request{ticket:theirs,..}=second.grant(1).stop else {panic!()};
    assert!(!first.reply(&theirs,8));
    assert!(!second.reply(&ours,9));
    first.invalidate();
    assert_eq!(first.grant(99).stop,Stop::Stale);
    assert_eq!(first.bind(wire(&wrong)),Err(ExecutionError::IncompatibleContinuation));
    assert!(first.reply(&ours,7));
    assert!(!first.reply(&ours,123));
    assert_eq!(first.grant(0).stop,Stop::Stale);
    first.bind(wire(&b)).unwrap();
    let cut=first.grant(1);
    assert_eq!((cut.words,cut.total_used,cut.total_retired,cut.stop),(vec![30],2,2,Stop::Exit));
    assert_eq!((second.grant(7).total_retired,second.grant(7).stop),(0,Stop::Awaiting));
}

#[test]
fn pullback_synthesizes_first_hit_beyond_the_quadratic_rule() {
    use sods_verifieder::{compiler::compile,execution::{Execution,Stop,limits},model::{Algebra,Cell,Cursor,Phase,Source},verifieder::verify};
    let rank=(1u64<<60)+7;
    fn pow65(mut a:u128,mut n:u64)->u128 {
        let mut x=1u128;
        let mask=(1u128<<65)-1;
        while n>0 {
            if n&1!=0 {x=x.wrapping_mul(a)&mask;}
            n>>=1;
            a=a.wrapping_mul(a)&mask;
        }
        x
    }
    // F^k(0)=(3^k-1)/2; period 2^63, hence this first rank is unique
    // below one period. The other coordinate has arbitrary affine motion.
    let target=((pow65(3,rank)-1)/2) as u64;
    let s=Source{words:2,algebra:Algebra::Affine,phases:vec![Phase{
        next:Some(0),cells:vec![
            Cell::Request{when:vec![1,0,0u64.wrapping_sub(target)],arg:vec![0,1,0],
                service:"one-visible-word".into(),reply:1},
            Cell::Transfer{matrix:vec![3,0,1, 5,7,11, 0,0,1]},
        ],
    }]};
    let checked=verify(&s,&compile(&s).unwrap()).unwrap();
    let at=Cursor {phase:0,at:0};
    let fuel=2*rank;
    let bound=limits(&checked,fuel+1);
    let mut sliced=Execution::new(checked.clone(),&[0,17],at).unwrap();
    let prefix=sliced.grant(fuel);
    assert_eq!((prefix.used,prefix.retired,prefix.stop,prefix.words[0]),(fuel,fuel,Stop::Budget,target));
    assert_eq!(sliced.grant(0).stop,Stop::Budget);
    let funded=sliced.grant(1);
    let whole=Execution::new(checked,&[0,17],at).unwrap().grant(fuel+1);
    assert_eq!((whole.used,whole.retired,whole.pc),(fuel+1,fuel,at));
    assert_eq!(whole.words,prefix.words);
    assert!(matches!(whole.stop,Stop::Request{argument,..} if argument==prefix.words[1]));
    assert!(matches!(funded.stop,Stop::Request{argument,..} if argument==prefix.words[1]));
    assert!(whole.work.root_work<=64 && whole.work.root_work<=bound.root_work);
    assert!(whole.work.wasm_calls<128);
}
