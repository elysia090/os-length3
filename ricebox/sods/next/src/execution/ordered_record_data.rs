//! Exact ordered owner observations and one publication, without guest state
//! evaluation. The verified source adapter supplies the rank and projections.
use super::{memory::{Access,Fault,Memory,WriteError},scatter_data::{Pending,PendingWrites,publish}};

const WORD: u64 = 8;
pub(crate) const SLOTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Projection {
    pub base: usize,
    pub weights: [u64; SLOTS],
}
impl Projection {
    fn apply(self, bases: &[u64], samples: [Option<u64>; SLOTS]) -> u64 {
        self.weights.into_iter().zip(samples).fold(bases[self.base], |a, (k, v)| {
            a.wrapping_add(k.wrapping_mul(v.unwrap_or(0)))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Read { at: u64, offset: i64, slot: usize },
    Store { at: u64, address: Projection, value: Projection },
}
impl Action {
    fn at(self) -> u64 {
        match self { Self::Read { at, .. } | Self::Store { at, .. } => at }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Arm {
    pub cost: u64,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    stride: u64,
    terminal_cost: u64,
    key_at: u64,
    mask: u64,
    pivot: u64,
    arms: [Arm; 2],
    min_cost: u64,
    max_base: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    Shape, Bases, Wrap, WritableSource(u64), Capacity,
}

impl Plan {
    /// Arm 0 is selected on inequality, arm 1 on equality.
    pub(crate) fn new(stride: u64, terminal_cost: u64, key_at: u64,
        mask: u64, pivot: u64, arms: [Arm; 2]) -> Result<Self, Error> {
        if stride == 0 || terminal_cost == 0 || pivot & !mask != 0 {
            return Err(Error::Shape);
        }
        let min_cost = arms[0].cost.min(arms[1].cost);
        if key_at >= min_cost { return Err(Error::Shape); }
        let mut max_base = None::<usize>;
        for arm in &arms {
            let mut previous = key_at;
            let mut read = [true, false, false];
            let mut written = false;
            for &action in &arm.actions {
                let at = action.at();
                if at <= previous || at >= arm.cost { return Err(Error::Shape); }
                previous = at;
                match action {
                    Action::Read { slot, .. } if slot < SLOTS && !read[slot] => read[slot] = true,
                    Action::Store { address, value, .. } if !written => {
                        for p in [address, value] {
                            if p.weights.iter().zip(read).any(|(&k, avail)| k != 0 && !avail) {
                                return Err(Error::Shape);
                            }
                            max_base = Some(max_base.map_or(p.base, |old| old.max(p.base)));
                        }
                        written = true;
                    }
                    _ => return Err(Error::Shape),
                }
            }
        }
        Ok(Self { stride, terminal_cost, key_at, mask, pivot, arms, min_cost, max_base })
    }

    fn seal(&self, memory: &Memory<'_>, q: Query<'_>) -> Result<(), Error> {
        // Enclose precisely the possible funded observations under the lower
        // bound on preceding costs. No input byte is read by this test.
        let mut lo = None::<u64>;
        let mut hi = 0;
        let mut enclose = |at: u64, offset: i64| -> Result<(), Error> {
            if q.records == 0 || q.budget <= at { return Ok(()); }
            let last = (q.records - 1).min((q.budget - 1 - at) / self.min_cost);
            let first = q.key.checked_add_signed(offset).ok_or(Error::Wrap)?;
            let end = last.checked_mul(self.stride)
                .and_then(|d| q.key.checked_add(d))
                .and_then(|a| a.checked_add_signed(offset))
                .and_then(|a| a.checked_add(WORD)).ok_or(Error::Wrap)?;
            lo = Some(lo.map_or(first, |x| x.min(first)));
            hi = hi.max(end);
            Ok(())
        };
        enclose(self.key_at, 0)?;
        for arm in &self.arms {
            for &action in &arm.actions {
                if let Action::Read { at, offset, .. } = action { enclose(at, offset)?; }
            }
        }
        if let Some(lo) = lo && let Some(at) = memory.first_writable_byte(lo..hi) {
            return Err(Error::WritableSource(at));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Query<'a> {
    pub key: u64,
    pub records: u64,
    pub budget: u64,
    pub bases: &'a [u64],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop { Budget, Terminal, Memory(Fault) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub rank: u64,
    pub arm: Option<usize>,
    pub replies: [Option<u64>; SLOTS],
    pub successful: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub used: u64,
    pub retired: u64,
    pub complete: u64,
    pub last_by_arm: [Option<Record>; 2],
    pub tail: Option<Record>,
    pub terminal_paid: u64,
    pub stop: Stop,
    pub reads: u64,
    pub writes: u64,
    pub stored_words: usize,
}
impl Receipt {
    fn new() -> Self {
        Self { used: 0, retired: 0, complete: 0, last_by_arm: [None; 2],
            tail: None, terminal_paid: 0, stop: Stop::Budget, reads: 0,
            writes: 0, stored_words: 0 }
    }

    fn deny(&mut self, mut record: Record, at: u64, fault: Fault) {
        self.used += at + 1;
        self.retired += at;
        record.successful = at;
        self.tail = Some(record);
        self.stop = Stop::Memory(fault);
    }
}

pub(crate) struct Prepared<'m, 'image> {
    memory: &'m mut Memory<'image>,
    staged: Vec<Pending>,
    receipt: Receipt,
}

impl Prepared<'_, '_> {
    pub(crate) fn receipt(&self) -> &Receipt { &self.receipt }

    pub(crate) fn publish(self) -> Result<Receipt, WriteError> {
        publish(self.memory,&self.staged)?;
        Ok(self.receipt)
    }
}

pub(crate) fn select<'m, 'image>(memory: &'m mut Memory<'image>, plan: &Plan,
    query: Query<'_>) -> Result<Prepared<'m, 'image>, Error> {
    plan.seal(memory, query)?;
    let mut staged = PendingWrites::default();
    let mut r = Receipt::new();
    'record: while r.used < query.budget {
        let remaining = query.budget - r.used;
        if r.complete == query.records {
            r.terminal_paid = remaining.min(plan.terminal_cost);
            r.used += r.terminal_paid;
            r.retired += r.terminal_paid;
            if r.terminal_paid == plan.terminal_cost { r.stop = Stop::Terminal; }
            break;
        }

        let mut current = Record { rank: r.complete, arm: None, replies: [None; SLOTS], successful: 0 };
        if plan.key_at >= remaining {
            current.successful = remaining;
            r.used += remaining;
            r.retired += remaining;
            r.tail = Some(current);
            break;
        }
        // seal bounds every funded address; the cheaper exact checks stay
        // explicit rather than inferring guest authority from that seal.
        let anchor = r.complete.checked_mul(plan.stride).and_then(|d| query.key.checked_add(d))
            .ok_or(Error::Wrap)?;
        r.reads += 1;
        let key = match memory.read::<8>(anchor) {
            Ok(data) => u64::from_le_bytes(data),
            Err(fault) => { r.deny(current, plan.key_at, fault); break; }
        };
        let which = usize::from(key & plan.mask == plan.pivot);
        current.arm = Some(which);
        current.replies[0] = Some(key);
        let arm = &plan.arms[which];
        let paid = remaining.min(arm.cost);
        for &action in arm.actions.iter().take_while(|a| a.at() < paid) {
            match action {
                Action::Read { at, offset, slot } => {
                    let address = anchor.checked_add_signed(offset).ok_or(Error::Wrap)?;
                    r.reads += 1;
                    match memory.read::<8>(address) {
                        Ok(data) => current.replies[slot] = Some(u64::from_le_bytes(data)),
                        Err(fault) => { r.deny(current, at, fault); break 'record; }
                    }
                }
                Action::Store { at, address, value } => {
                    if plan.max_base.is_some_and(|i| i >= query.bases.len()) { return Err(Error::Bases); }
                    let address = address.apply(query.bases, current.replies);
                    if let Err(fault) = memory.check_span(address, WORD, Access::Write) {
                        r.deny(current, at, fault);
                        break 'record;
                    }
                    let value = value.apply(query.bases, current.replies);
                    // The entire older same-address qword is overwritten.
                    // Last store order remains significant for partial overlap
                    // between different addresses.
                    let stamp=r.used+at;
                    staged.add(Pending{key:address,address,bytes:value.to_le_bytes(),first_paid:stamp,last_paid:stamp})
                        .map_err(|_|Error::Capacity)?;
                    r.writes += 1;
                }
            }
        }
        current.successful = paid;
        r.used += paid;
        r.retired += paid;
        if paid < arm.cost { r.tail = Some(current); break; }
        r.last_by_arm[which] = Some(current);
        r.complete += 1;
    }
    let staged=staged.finish().map_err(|_|Error::Capacity)?;
    r.stored_words = staged.len();
    Ok(Prepared { memory, staged, receipt: r })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compiler::elf::Image, execution::{
        initial_stack::{AuxInputs, Request}, memory::FaultCause,
    }};
    use std::num::NonZeroU64;

    const RX: u64 = 0x401000;
    const STACK: u64 = 0x7000_0000;

    fn image(records: &[[u64; 3]]) -> Image {
        let mut bytes = vec![0; 4096 + 24*records.len()];
        let mut put = |i, b: &[u8]| bytes[i..i+b.len()].copy_from_slice(b);
        put(0, b"\x7fELF\x02\x01\x01\0\0");
        put(16, &2u16.to_le_bytes());
        put(18, &62u16.to_le_bytes());
        put(20, &1u32.to_le_bytes());
        put(24, &RX.to_le_bytes());
        put(32, &64u64.to_le_bytes());
        put(52, &64u16.to_le_bytes());
        put(54, &56u16.to_le_bytes());
        put(56, &2u16.to_le_bytes());
        for (i, (address, offset, size, rights)) in [
            (0x400000u64, 0u64, 0x200u64, 4u32),
            (RX, 4096, 24*records.len() as u64, 5),
        ].into_iter().enumerate() {
            let at = 64+56*i;
            put(at, &1u32.to_le_bytes()); put(at+4, &rights.to_le_bytes());
            for (field, value) in [(8,offset),(16,address),(32,size),(40,size),(48,4096)] {
                put(at+field, &value.to_le_bytes());
            }
        }
        for (i, &words) in records.iter().enumerate() {
            for (j, word) in words.into_iter().enumerate() { put(4096+24*i+8*j, &word.to_le_bytes()); }
        }
        Image::parse(bytes).unwrap()
    }

    fn memory(image: &Image, pages: usize) -> Memory<'_> {
        Memory::prepare(image, Request {
            stack: STACK..STACK+8192, argv: &[b"test"], environment: &[], executable_name: b"test",
            aux: AuxInputs { uid:0, euid:0, gid:0, egid:0, secure:false,
                clock_ticks:NonZeroU64::new(100).unwrap(), hwcap:0, hwcap2:0, random:[0;16] },
        }, pages).unwrap()
    }

    fn plan() -> Plan {
        Plan::new(24, 2, 4, 0x7fff_ffff, 8, [Arm { cost:9, actions:vec![] }, Arm {
            cost:14, actions:vec![
                Action::Read { at:8, offset:8, slot:1 },
                Action::Read { at:9, offset:-8, slot:2 },
                Action::Store { at:11, address:Projection{base:0,weights:[0,0,1]},
                    value:Projection{base:1,weights:[0,1,0]} },
            ],
        }]).unwrap()
    }

    #[test]
    fn every_grant_matches_physical_data_and_ordered_last_store() {
        let data = [[16,8,0x1212_3456_789a_bcde], [20,8,0xabab_cdcd_efef_1212],
            [16,0x8000_0008,0xfedc_ba98_7654_3210], [40,7,194]];
        let image = image(&data);
        let p = plan();
        for budget in 0..=60 {
            let mut m = memory(&image, 2);
            let prep = select(&mut m, &p, Query { key:RX+8, records:4, budget, bases:&[STACK,9] }).unwrap();
            let mut expected = [0u8;32];
            let mut used = 0;
            let mut reads = 0;
            let mut writes = 0;
            let mut complete = 0;
            let mut distinct = [false;2];
            for (i, &[offset, key, value]) in data.iter().enumerate() {
                let span = budget.saturating_sub(used);
                if span <= 4 {break;}
                reads += 1;
                let c = if key & 0x7fff_ffff == 8 {
                    reads += u64::from(span>8)+u64::from(span>9);
                    if span>11 {
                        writes += 1;
                        distinct[usize::from(i==1)]=true;
                        expected[offset as usize..offset as usize+8].copy_from_slice(&value.wrapping_add(9).to_le_bytes());
                    }
                    14
                } else {9};
                if span < c {break;}
                used += c;
                complete += 1;
            }
            let terminal = budget.saturating_sub(51).min(2);
            let r = prep.receipt();
            assert_eq!((r.used,r.retired,r.complete,r.reads,r.writes,r.stored_words,r.terminal_paid),
                (budget.min(53),budget.min(53),complete,reads,writes,distinct.into_iter().filter(|x|*x).count(),terminal));
            assert_eq!(r.stop, if budget>=53 {Stop::Terminal} else {Stop::Budget});
            prep.publish().unwrap();
            assert_eq!(m.read::<32>(STACK).unwrap(),expected);
        }
    }

    #[test]
    fn precise_attempt_after_partial_prior_record_and_no_eager_denial() {
        let image = image(&[[7,8,11], [8191,8,12]]);
        let mut m = memory(&image, 2);
        let p = plan();
        let q = |budget| Query { key:RX+8, records:2, budget, bases:&[STACK,1] };
        let before = select(&mut m, &p, q(25)).unwrap().publish().unwrap();
        assert_eq!((before.used,before.retired,before.stop),(25,25,Stop::Budget));
        let after = select(&mut m, &p, q(26)).unwrap().publish().unwrap();
        assert_eq!((after.used,after.retired,after.complete,after.stop),
            (26,25,1,Stop::Memory(Fault{address:STACK+8192,access:Access::Write,cause:FaultCause::Unmapped})));
        assert_eq!(after.tail.unwrap().successful,11);
        assert_eq!(m.read::<8>(STACK+7).unwrap(),12u64.to_le_bytes());
    }

    #[test]
    fn denied_key_and_stable_source_are_different_outcomes() {
        let image = image(&[[0,3,0]]);
        let mut m = memory(&image, 0);
        let p = plan();
        for budget in 0..=4 {
            let r = select(&mut m,&p,Query{key:u64::MAX,records:1,budget,bases:&[]}).unwrap().publish().unwrap();
            assert_eq!((r.stop,r.used,r.reads),(Stop::Budget,budget,0));
        }
        assert_eq!(select(&mut m,&p,Query{key:STACK,records:1,budget:5,bases:&[]}).err(),
            Some(Error::WritableSource(STACK)));
        let deny = select(&mut m,&p,Query{key:RX+4092,records:1,budget:5,bases:&[]}).unwrap().publish().unwrap();
        assert_eq!((deny.used,deny.retired,deny.reads,deny.stop),
            (5,4,1,Stop::Memory(Fault{address:RX+4096,access:Access::Read,cause:FaultCause::Unmapped})));
    }

    #[test]
    fn prepare_drop_and_failed_materialization_publish_nothing() {
        let image = image(&[[0,8,7]]);
        let p = plan();
        let mut m = memory(&image, 0);
        let q = Query{key:RX+8,records:1,budget:15,bases:&[STACK,0]};
        let a = select(&mut m,&p,q).unwrap();
        assert_eq!(a.receipt().stored_words,1);
        drop(a);
        assert_eq!(m.read::<8>(STACK).unwrap(),[0;8]);
        assert_eq!(select(&mut m,&p,q).unwrap().publish(),Err(WriteError::Capacity));
        assert_eq!(m.read::<8>(STACK).unwrap(),[0;8]);
    }
}
