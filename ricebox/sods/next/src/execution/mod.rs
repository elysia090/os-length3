//! One checked cut driver. No source operation is dispatched here.
use std::sync::Arc;

pub mod initial_stack;
pub mod linux_thread;
pub mod memory;
pub mod protected;
pub mod read_series;
pub mod counted_read;
pub mod ordered_records;
pub mod repeated;
pub(crate) mod ordered_record_data;
pub mod read_window;
pub mod scatter;
pub(crate) mod scatter_data;
pub mod write_series;
pub mod x86;
pub(crate) mod wasm;
mod rank;
mod rank_cubic;

use crate::model::{Bound, Cursor, Matrix, Row};
use crate::verifieder::{Checked, CheckedPlan, GuardAction, Observation, RankedGuard};
use rank::{affine_first_zero, first_zero};

#[derive(Clone, Debug)]
pub struct Ticket(Arc<()>);
impl PartialEq for Ticket {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0,&other.0) }
}
impl Eq for Ticket {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Budget, Exit, Zero, Awaiting, Stale,
    Request { service: String, argument: u64, ticket: Ticket },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub jump_lookups: u128,
    pub terminal_lookups: u128,
    pub range_lookups: u128,
    pub guard_sites: u128,
    pub guard_search: u128,
    pub guard_terms: u128,
    pub root_solves: u128,
    pub root_work: u128,
    pub zero_lanes: u128,
    pub wasm_calls: u128,
    pub wasm_terms: u128,
    pub publication_words: u128,
    pub service_bytes: u128,
    pub redirects: u128,
}
impl std::ops::AddAssign for Work {
    fn add_assign(&mut self,rhs:Self) {
        self.jump_lookups+=rhs.jump_lookups;
        self.terminal_lookups+=rhs.terminal_lookups;
        self.range_lookups+=rhs.range_lookups;
        self.guard_sites+=rhs.guard_sites;
        self.guard_search+=rhs.guard_search;
        self.guard_terms+=rhs.guard_terms;
        self.root_solves+=rhs.root_solves;
        self.root_work+=rhs.root_work;
        self.zero_lanes+=rhs.zero_lanes;
        self.wasm_calls+=rhs.wasm_calls;
        self.wasm_terms+=rhs.wasm_terms;
        self.publication_words+=rhs.publication_words;
        self.service_bytes+=rhs.service_bytes;
        self.redirects+=rhs.redirects;
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    pub pc: Cursor,
    pub words: Vec<u64>,
    pub used: u64,
    pub retired: u64,
    pub total_used: u128,
    pub total_retired: u128,
    pub stop: Stop,
    pub work: Work,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionError {
    Entry, Words, IncompatibleContinuation,
}
#[derive(Clone, Copy)]
struct Position { pc: Cursor, ended: bool }
struct Pending { ticket: Ticket, resume: Position, reply: usize }
struct Scope { plan: CheckedPlan }
struct Funded { position: Position, words: Vec<u64>, used: u64 }

fn dot(row: &Row, x: &[u64], work: &mut Work) -> u64 {
    work.guard_terms += row.len() as u128;
    row[..x.len()].iter().zip(x).fold(row[x.len()],|acc,(&a,&b)|
        acc.wrapping_add(a.wrapping_mul(b)))
}
fn bit_length(n: u64) -> usize { (u64::BITS-n.leading_zeros()) as usize }

/// Application ceilings implied by checked shape. Construction, checking, and
/// Rust's owner bookkeeping are separate from these kernel and selection units.
pub fn limits(plan: &CheckedPlan, budget:u64) -> Work {
    let checked=plan.inspect();
    let Bound {dimensions,guards,max_depth,levels,max_service_bytes,max_redirects,..}=checked.bound;
    let (guard_rows,root_cap)=if checked.has_cubic {(5,134.max(u128::from(rank_cubic::MAX_WORK)))} else {(4,134)};
    let redirects=u128::from(budget).min(max_redirects as u128);
    let segments=1+redirects;
    let g=guards as u128;
    let d=dimensions as u128;
    let jump=g*levels as u128 + bit_length(budget) as u128;
    let range=2*(max_depth as u128+1)*(g+3);
    let calls=jump+range;
    Work {
        jump_lookups:jump*segments, terminal_lookups:levels as u128*segments,
        range_lookups:range*segments, guard_sites:2*g*segments, guard_search:(max_depth as u128+1)*segments,
        guard_terms:d*(guard_rows*g+1)*segments, root_solves:g*segments, root_work:root_cap*g*segments, zero_lanes:d-1,
        wasm_calls:calls*segments, wasm_terms:calls*d*d*segments,
        publication_words:d-1, service_bytes:max_service_bytes as u128, redirects,
    }
}
fn admissible(c: &Checked, pc:Cursor, include_exit:bool) -> bool {
    c.source.phases.get(pc.phase).is_some_and(|p|
        pc.at<p.cells.len() || (include_exit && pc.at==p.cells.len() && p.next.is_none()))
}
fn after(c:&Checked,phase:usize,at:usize) -> Position {
    let p=&c.source.phases[phase];
    if at<p.cells.len() { return Position {pc:Cursor{phase,at},ended:false}; }
    assert_eq!(at,p.cells.len());
    match p.next {
        Some(phase) => Position {pc:Cursor{phase,at:0},ended:false},
        None => Position {pc:Cursor{phase,at},ended:true},
    }
}
impl Scope {
    fn apply(&self,matrix:&Matrix,values:&[u64],work:&mut Work)->Vec<u64> {
        work.wasm_calls+=1;
        work.wasm_terms+=matrix.len() as u128;
        self.plan.inspect().lowered.apply(matrix,values)
    }
    // A funded interval is an ordered cover of prepared tree nodes.
    fn range(&self,phase:usize,from:usize,to:usize,mut state:Vec<u64>,work:&mut Work)->Vec<u64> {
        let t=&self.plan.inspect().trees[phase];
        let (mut l,mut r)=(from+t.size,to+t.size);
        let mut late=[0usize;usize::BITS as usize];
        let mut count=0;
        while l<r {
            if l%2==1 {
                work.range_lookups+=1;
                state=self.apply(&t.nodes[l],&state,work);
                l+=1;
            }
            if r%2==1 {
                r-=1; late[count]=r; count+=1;
                work.range_lookups+=1;
            }
            l/=2;r/=2;
        }
        for &node in late[..count].iter().rev() { state=self.apply(&t.nodes[node],&state,work); }
        state
    }
    fn by_phases(&self,mut phase:usize,mut n:usize,mut values:Vec<u64>,work:&mut Work)->Vec<u64> {
        let c=self.plan.inspect();
        let mut level=0;
        while n>0 {
            if n%2==1 {
                work.jump_lookups+=1;
                let jump=c.jumps[phase][level].as_ref().expect("checked orbit block");
                values=self.apply(&jump.matrix,&values,work);
                phase=jump.to.expect("checked orbit successor");
            }
            n/=2;level+=1;
        }
        values
    }
    fn terminal(&self,mut phase:usize,level:usize,work:&mut Work)->Cursor {
        let c=self.plan.inspect();
        for level in (0..level).rev() {
            work.terminal_lookups+=1;
            phase=c.jumps[phase][level].as_ref().and_then(|j|j.to).expect("proper half precedes terminal");
        }
        Cursor {phase,at:c.source.phases[phase].cells.len()}
    }
    fn funded(&self,mut pc:Cursor,mut state:Vec<u64>,total:u64,work:&mut Work)->Funded {
        let c=self.plan.inspect();
        let mut left=total;
        if left==0 { return Funded {position:Position{pc,ended:false},words:state,used:0}; }
        if pc.at!=0 {
            let remaining=c.source.phases[pc.phase].cells.len()-pc.at;
            let take=remaining.min(usize::try_from(left).unwrap_or(usize::MAX));
            state=self.range(pc.phase,pc.at,pc.at+take,state,work);
            let next=after(c,pc.phase,pc.at+take);
            left-=take as u64;
            if next.ended||left==0 {return Funded {position:next,words:state,used:total-left};}
            pc=next.pc;
        }
        let mut phase=pc.phase;
        for level in (0..bit_length(left)).rev() {
            work.jump_lookups+=1;
            let Some(jump)=&c.jumps[phase][level] else {continue};
            if jump.cost>u128::from(left) {continue;}
            state=self.apply(&jump.matrix,&state,work);
            left-=jump.cost as u64;
            match jump.to {
                Some(to)=>phase=to,
                None=>return Funded {
                    position:Position{pc:self.terminal(phase,level,work),ended:true},
                    words:state,used:total-left,
                },
            }
            if left==0 {
                return Funded {position:Position { pc:Cursor{phase,at:0},ended:false},words:state,used:total};
            }
        }
        let at=usize::try_from(left).expect("exact cut bounded by current phase size");
        assert!(at<c.source.phases[phase].cells.len());
        Funded {position:Position {pc:Cursor{phase,at},ended:false},words:self.range(phase,0,at,state,work),used:total}
    }

    /// Rank only real guards on the quiet counterfactual; publish no events
    /// here. Only the globally first funded observation is later committed.
    fn first_event(&self,start:Cursor,entry:&[u64],budget:u64,work:&mut Work)
        -> Option<(u64,Cursor,&RankedGuard)>
    {
        let c=self.plan.inspect();
        if c.bound.guards==0||budget==0 {return None;}
        let mut phase=start.phase;
        let mut state=entry.to_vec();
        let mut offset=0;
        if start.at!=0 {
            let gs=&c.guards[phase];
            let p=&c.source.phases[phase];
            let mut at=start.at;
            let mut lo=0;
            let mut hi=gs.len();
            while lo<hi {
                work.guard_search+=1;
                let j=lo+(hi-lo)/2;
                if gs[j].at<at {lo=j+1;} else {hi=j;}
            }
            for g in &gs[lo..] {
                let rank=(g.at-start.at) as u64;
                if rank>=budget {break;}
                work.guard_sites+=1;
                state=self.range(phase,at,g.at,state,work);
                if dot(&g.when,&state,work)==0 {
                    return Some((rank,Cursor{phase,at:g.at},g));
                }
                at=g.at;
            }
            offset=(p.cells.len()-start.at) as u128;
            if offset>=u128::from(budget) {return None;}
            let next=p.next?;
            if c.orbits[next].watched.is_empty() {return None;}
            state=self.range(phase,at,p.cells.len(),state,work);
            phase=next;
        }
        let orbit=&c.orbits[phase];
        let mut previous=0;
        let mut best=u128::from(budget);
        let mut hit=None;
        for &j in &orbit.watched {
            let first=offset+orbit.before[j];
            if first>=best {break;}
            state=self.by_phases(phase,j-previous,state,work);
            phase=orbit.order[j];
            previous=j;
            for g in &c.guards[phase] {
                let here=first+g.at as u128;
                if here>=best {break;}
                work.guard_sites+=1;
                let rank=match &g.observer {
                    Observation::Once(row) => (dot(row,&state,work)==0).then_some(0),
                    Observation::Feedback {row,multiplier,increment} => {
                        let root=affine_first_zero(dot(row,&state,work),*multiplier,*increment);
                        work.root_solves+=1;
                        work.root_work+=u128::from(root.work);
                        root.at
                    }
                    Observation::CubicFold {rows,shift} => {
                        assert!(orbit.cycle_cost>0);
                        let end=1+(best-1-here)/orbit.cycle_cost;
                        let a=dot(&rows[0],&state,work);
                        work.root_solves+=1;
                        if a==0 || end==1 {
                            (a==0).then_some(0)
                        } else {
                            let terms=[a,dot(&rows[1],&state,work),dot(&rows[2],&state,work),dot(&rows[3],&state,work)];
                            let root=rank_cubic::proved(terms,*shift).first(0,end);
                            work.root_work+=u128::from(root.work.units());
                            root.at
                        }
                    }
                    Observation::Newton(rows) => {
                        let mut terms=[0;3];
                        for (dst,row) in terms.iter_mut().zip(rows) {*dst=dot(row,&state,work);}
                        let root=first_zero(terms[0],terms[1],terms[2]);
                        work.root_solves+=1;
                        work.root_work+=u128::from(root.work);
                        root.at
                    }
                };
                let Some(k)=rank else {continue};
                if k>0 {
                    assert!(orbit.cycle_cost>0);
                    // Nothing at or beyond the unfunded cut is considered.
                    if k>(best-1-here)/orbit.cycle_cost {continue;}
                }
                best=here+k*orbit.cycle_cost;
                hit=Some((best as u64,Cursor{phase,at:g.at},g));
            }
        }
        hit
    }
}

/// One owner holds one currently authorized plan. An outstanding request is
/// captured by that owner before publication and may be acknowledged once.
pub struct Execution {
    scope:Option<Scope>,
    pc:Cursor,
    state:Vec<u64>,
    halt:Option<Stop>,
    pending:Option<Pending>,
    used:u128,
    retired:u128,
}
impl Execution {
    pub fn new(plan:CheckedPlan,words:&[u64],pc:Cursor)->Result<Self,ExecutionError> {
        let c=plan.inspect();
        if !admissible(c,pc,true) {return Err(ExecutionError::Entry);}
        if c.source.words!=words.len() {return Err(ExecutionError::Words);}
        let end=(pc.at==c.source.phases[pc.phase].cells.len()).then_some(Stop::Exit);
        Ok(Self {scope:Some(Scope{plan}),pc,state:words.to_vec(),halt:end,pending:None,used:0,retired:0})
    }
    pub fn invalidate(&mut self) {self.scope=None;}
    pub fn bind(&mut self,plan:CheckedPlan)->Result<(),ExecutionError> {
        let c=plan.inspect();
        if c.source.words!=self.state.len()
            || (self.halt.is_none()&&!admissible(c,self.pc,false))
            || self.pending.as_ref().is_some_and(|p| !p.resume.ended&&!admissible(c,p.resume.pc,false))
        {
            return Err(ExecutionError::IncompatibleContinuation);
        }
        self.scope=Some(Scope{plan});
        Ok(())
    }
    pub fn reply(&mut self,ticket:&Ticket,value:u64)->bool {
        self.complete_request(ticket,Some(value))
    }

    /// Both a reply and a nonreturning owner effect consume the one paid
    /// request. A nonreturning effect has no guest return word or successor.
    fn complete_request(&mut self,ticket:&Ticket,value:Option<u64>)->bool {
        if self.pending.as_ref().is_none_or(|p| &p.ticket!=ticket) {return false;}
        let Pending {resume,reply,..}=self.pending.take().unwrap();
        if let Some(value)=value {
            self.state[reply]=value;
            self.pc=resume.pc;
        }
        if value.is_none() || resume.ended {self.halt=Some(Stop::Exit);}
        self.retired+=1;
        true
    }
    fn result(&mut self,used:u64,retired:u64,stop:Stop,mut work:Work)->Cut {
        self.used+=u128::from(used);
        self.retired+=u128::from(retired);
        work.publication_words+=self.state.len() as u128;
        Cut {pc:self.pc,words:self.state.clone(),used,retired,total_used:self.used,total_retired:self.retired,stop,work}
    }
    pub fn grant(&mut self,budget:u64)->Cut {
        let mut work=Work::default();
        if let Some(halt)=&self.halt {return self.result(0,0,halt.clone(),work);}
        let Some(scope)=&self.scope else {return self.result(0,0,Stop::Stale,work)};
        if self.pending.is_some() {return self.result(0,0,Stop::Awaiting,work);}
        let c=scope.plan.inspect();
        if let Some(lifetimes)=&c.lifetimes {
            let mut limit=Some(0);
            for (&x,&life) in self.state.iter().zip(lifetimes) {
                work.zero_lanes+=1;
                if x==0 {continue;}
                match life {
                    None=>{limit=None;break;}
                    Some(life)=>limit=limit.map(|rank|rank.max(life)),
                }
            }
            if let Some(rank)=limit.filter(|&k|k as u64<=budget) {
                let n=rank as u64;
                let cut=scope.funded(self.pc,self.state.clone(),n,&mut work);
                self.pc=cut.position.pc;self.state=cut.words;self.halt=Some(Stop::Zero);
                return self.result(n,n,Stop::Zero,work);
            }
        }
        if budget==0 {return self.result(0,0,Stop::Budget,work);}
        let mut paid=0;
        loop {
            let left=budget-paid;
            let hit=scope.first_event(self.pc,&self.state,left,&mut work);
            let effective=hit.map_or(left,|(n,_,_)|n);
            let cut=scope.funded(self.pc,self.state.clone(),effective,&mut work);
            self.pc=cut.position.pc;
            self.state=cut.words;
            paid+=cut.used;
            let Some((_,where_,g))=hit else {
                let stop=if cut.position.ended {self.halt=Some(Stop::Exit);Stop::Exit} else {Stop::Budget};
                return self.result(paid,paid,stop,work);
            };
            assert!(!cut.position.ended&&self.pc==where_&&paid<budget);
            match &g.action {
                GuardAction::Request{arg,service,reply}=>{
                    let ticket=Ticket(Arc::new(()));
                    let resume=after(c,self.pc.phase,self.pc.at+1);
                    let argument=dot(arg,&self.state,&mut work);
                    self.pending=Some(Pending{resume,reply:*reply,ticket:ticket.clone()});
                    work.service_bytes+=service.len() as u128;
                    return self.result(paid+1,paid,Stop::Request{service:service.clone(),argument,ticket},work);
                }
                GuardAction::Close=>{
                    // Only a verified final cell can close early. This
                    // is a paid scope exit, not an external observation.
                    self.pc.at+=1;
                    debug_assert_eq!(self.pc.at,c.source.phases[self.pc.phase].cells.len());
                    self.halt=Some(Stop::Exit);
                    return self.result(paid+1,paid+1,Stop::Exit,work);
                }
                GuardAction::Redirect{target}=>{
                    // Already owned and checked phase entry. No data,
                    // host ticket, or external observation is produced.
                    self.pc=Cursor{phase:*target,at:0};
                    paid+=1;
                    work.redirects+=1;
                    debug_assert!(work.redirects<=c.bound.max_redirects as u128);
                    if paid==budget {return self.result(paid,paid,Stop::Budget,work);}
                }
            }
        }
    }
}
