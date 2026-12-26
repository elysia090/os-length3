//! Physical byte intervals. Geometry can be shared; execution authority cannot.
//! The owning Memory removes every mapping subscription before reusing a frame
//! slot. External frame tokens are scoped to this one engine, never to an Image.
use super::{
    InvalidationWork,
    arena::{Arena, Id, NONE},
};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Interval {
    pub frame: u32,
    pub start: u16,
    pub end: u16,
}
struct Class {
    interval: Interval,
    /// Head of the owner-local placement membership list.
    subscribers: Id,
    // A byte bucket points straight at its first class. Only distinct
    // overlapping intervals need links, indexed by byte within this class.
    links: Option<Box<[Links]>>,
    seen: u64,
}
#[derive(Clone, Copy)]
struct Links {
    previous: Id,
    next: Id,
}
impl Links {
    const EMPTY: Self = Self {
        previous: NONE,
        next: NONE,
    };
}
impl Class {
    fn at(&self, byte: u16) -> Links {
        self.links
            .as_ref()
            .map_or(Links::EMPTY, |links| links[usize::from(byte - self.interval.start)])
    }

    // Only admission can allocate. Removal follows existing reverse links.
    fn overlap(&mut self, byte: u16) -> &mut Links {
        let Interval { start, end, .. } = self.interval;
        let links = self.links.get_or_insert_with(|| {
            vec![Links::EMPTY; usize::from(end - start)].into_boxed_slice()
        });
        &mut links[usize::from(byte - start)]
    }

    fn linked(&mut self, byte: u16) -> &mut Links {
        let links = self.links.as_mut().expect("overlapping interval");
        &mut links[usize::from(byte - self.interval.start)]
    }
}
struct Line {
    bytes: u64,
    heads: [Id; 64],
}
impl Line {
    fn new() -> Self {
        Self {
            bytes: 0,
            heads: [NONE; 64],
        }
    }
}
struct Frame {
    occupied: u64,
    code_head: Id,
    lines: [Option<Box<Line>>; 64],
}
impl Frame {
    fn new() -> Self {
        Self {
            occupied: 0,
            code_head: NONE,
            lines: std::array::from_fn(|_| None),
        }
    }
    fn head(&self, byte: u16) -> Id {
        self.lines[usize::from(byte / 64)]
            .as_ref()
            .map_or(NONE, |l| l.heads[usize::from(byte % 64)])
    }
    fn attach(&mut self, byte: u16, head: Id) -> Id {
        let li = usize::from(byte / 64);
        let bi = usize::from(byte % 64);
        let line = self.lines[li].get_or_insert_with(|| Box::new(Line::new()));
        self.occupied |= 1u64 << li;
        line.bytes |= 1u64 << bi;
        std::mem::replace(&mut line.heads[bi], head)
    }
    fn replace_head(&mut self, byte: u16, head: Id) {
        let li = usize::from(byte / 64);
        let bi = usize::from(byte % 64);
        let line = self.lines[li].as_mut().expect("live byte bucket");
        line.heads[bi] = head;
        if head == NONE {
            line.bytes &= !(1u64 << bi);
            if line.bytes == 0 {
                self.occupied &= !(1u64 << li);
                self.lines[li] = None;
            }
        }
    }
}
/// Inclusive bit interval. Both endpoints are in 0..64; full words never
/// shift by 64.
fn bits(first: u32, last: u32) -> u64 {
    (u64::MAX << first) & (u64::MAX >> (63 - last))
}

// The first fetched code page has exact byte watches even before a hash
// table exists. Promote once, at the second simultaneously watched frame.
#[derive(Default)]
enum WatchedFrames {
    #[default]
    Empty,
    One(u32, Box<Frame>),
    // Keep scalar probes constant on average. The ordered keys change
    // only on first subscription or final removal of a physical frame.
    Many(HashMap<u32, Box<Frame>>, BTreeSet<u32>),
}
impl WatchedFrames {
    fn get(&self, key: u32) -> Option<&Frame> {
        match self {
            Self::One(k, frame) if *k == key => Some(frame),
            Self::Many(map, _) => map.get(&key).map(Box::as_ref),
            _ => None,
        }
    }
    fn get_mut(&mut self, key: u32) -> Option<&mut Frame> {
        match self {
            Self::One(k, frame) if *k == key => Some(frame),
            Self::Many(map, _) => map.get_mut(&key).map(Box::as_mut),
            _ => None,
        }
    }
    fn remove(&mut self, key: u32) {
        match self {
            Self::One(k, _) if *k == key => *self = Self::Empty,
            Self::Many(map, keys) => { map.remove(&key); keys.remove(&key); }
            _ => {}
        }
    }
    fn intern(&mut self, key: u32) -> &mut Frame {
        if matches!(self, Self::Empty) {
            *self = Self::One(key, Box::new(Frame::new()));
        }
        if matches!(self, Self::One(k, _) if *k == key) {
            let Self::One(_, frame) = self else { unreachable!() };
            return frame;
        }
        self.intern_many(key)
    }
    #[inline(never)]
    fn intern_many(&mut self, key: u32) -> &mut Frame {
        if matches!(self, Self::One(..)) {
            let Self::One(previous, frame) = std::mem::take(self) else { unreachable!() };
            let mut map = HashMap::with_capacity(2);
            map.insert(previous, frame);
            *self = Self::Many(map, BTreeSet::from([previous]));
        }
        let Self::Many(map, keys) = self else { unreachable!() };
        map.entry(key).or_insert_with(|| {
            keys.insert(key);
            Box::new(Frame::new())
        })
    }
    #[cfg(test)]
    fn shape(&self) -> (usize, u32) {
        match self {
            Self::Empty => (0, 0),
            Self::One(_, f) => (1, f.occupied.count_ones()),
            Self::Many(map, _) => (map.len(), map.values().map(|f| f.occupied.count_ones()).sum()),
        }
    }
}

#[derive(Default)]
pub(super) struct PhysicalIndex {
    frames: WatchedFrames,
    classes: Arena<Class>,
}
impl PhysicalIndex {
    pub(super) fn reserve_intervals(&mut self, count: usize) {
        self.classes.reserve_total(count);
    }

    pub fn interval(&self, id: Id) -> Interval {
        self.classes[id].interval
    }
    pub fn head(&self, id: Id) -> Id {
        self.classes[id].subscribers
    }
    pub fn set_head(&mut self, id: Id, head: Id) {
        self.classes[id].subscribers = head;
    }
    pub fn clear_stamps(&mut self) {
        for c in self.classes.iter_mut() {
            c.seen = 0;
        }
    }
    /// Our intervals have length 1..15. At most 1+...+15 distinct intervals
    /// can cover the first byte, independent of the number of subscribers.
    pub fn intern(&mut self, interval: Interval) -> Id {
        let frame = self.frames.intern(interval.frame);
        let mut id = frame.head(interval.start);
        while id != NONE {
            let class = &self.classes[id];
            if class.interval == interval {
                return id;
            }
            id = class.at(interval.start).next;
        }
        let id = self.classes.add(Class {
            interval,
            subscribers: NONE,
            links: None,
            seen: 0,
        });
        for byte in interval.start..interval.end {
            let old = frame.attach(byte, id);
            if old != NONE {
                self.classes[old].overlap(byte).previous = id;
                self.classes[id].overlap(byte).next = old;
            }
        }
        id
    }
    pub(super) fn code_head(&self, key: u32) -> Id {
        self.frames.get(key).map_or(NONE, |frame| frame.code_head)
    }

    pub(super) fn set_code_head(&mut self, key: u32, head: Id) {
        if head != NONE {
            self.frames.intern(key).code_head = head;
        } else if let Some(frame) = self.frames.get_mut(key) {
            frame.code_head = NONE;
            if frame.occupied == 0 {
                self.frames.remove(key);
            }
        }
    }

    pub(super) fn next_watched(&self, frame: u32) -> Option<u32> {
        match &self.frames {
            WatchedFrames::Empty => None,
            WatchedFrames::One(key, _) => (*key >= frame).then_some(*key),
            WatchedFrames::Many(_, keys) => keys.range(frame..).next().copied(),
        }
    }

    pub(super) fn watches_frame(&self, frame: u32) -> bool {
        self.frames.get(frame).is_some()
    }
    pub fn release_if_empty(&mut self, id: Id) {
        if self.classes[id].subscribers != NONE {
            return;
        }
        let class = self.classes.take(id);
        let key = class.interval.frame;
        let frame = self.frames.get_mut(key).expect("live frame");
        for byte in class.interval.start..class.interval.end {
            let Links { previous, next } = class.at(byte);
            if previous == NONE {
                frame.replace_head(byte, next);
            } else {
                self.classes[previous].linked(byte).next = next;
            }
            if next != NONE {
                self.classes[next].linked(byte).previous = previous;
            }
        }
        if frame.occupied == 0 && frame.code_head == NONE {
            self.frames.remove(key);
        }
    }
    /// Report each touched class once, without changing the lists being read.
    pub fn touched(
        &mut self,
        interval: Interval,
        epoch: u64,
        work: &mut InvalidationWork,
        mut visit: impl FnMut(Id),
    ) {
        let Some(frame) = self.frames.get(interval.frame) else {
            return;
        };
        // A code grant uses the coarser generation of its whole physical
        // frame, while ordinary instruction placements keep byte precision.
        // The same lookup reaches both, including a write through an alias.
        if frame.code_head != NONE {
            visit(frame.code_head);
        }
        let first = u32::from(interval.start);
        let last = u32::from(interval.end) - 1;
        let mut lines = frame.occupied & bits(first / 64, last / 64);
        while lines != 0 {
            let li = lines.trailing_zeros();
            lines &= lines - 1;
            let line = frame.lines[li as usize].as_ref().expect("occupied line");
            #[cfg(test)]
            {
                work.lines += 1;
            }
            let base = li * 64;
            // Lines are a search filter, not an invalidation unit. Only exact
            // overlapping bytes select classes; aliases do not widen a hit.
            let mut bytes = line.bytes & bits(first.saturating_sub(base), (last - base).min(63));
            while bytes != 0 {
                let bi = bytes.trailing_zeros();
                bytes &= bytes - 1;
                work.watched_bytes += 1;
                let mut id = line.heads[bi as usize];
                while id != NONE {
                    let class = &mut self.classes[id];
                    #[cfg(test)]
                    {
                        work.coverage_edges += 1;
                    }
                    // Several written bytes may cover one class. Walk its
                    // owner list once, without skipping any affected owner.
                    if class.seen != epoch {
                        class.seen = epoch;
                        #[cfg(test)]
                        {
                            work.classes += 1;
                        }
                        visit(class.subscribers);
                    }
                    id = class.at((base + bi) as u16).next;
                }
            }
        }
    }
}
#[cfg(test)]
impl PhysicalIndex {
    pub fn shape(&self) -> (usize, u32, usize, usize) {
        let (frames, lines) = self.frames.shape();
        let bytes = self
            .classes
            .iter()
            .map(|c| usize::from(c.interval.end - c.interval.start))
            .sum();
        (frames, lines, self.classes.live(), bytes)
    }

    pub fn overlaps(&self) -> usize {
        self.classes.iter().filter(|c| c.links.is_some()).count()
    }
}
