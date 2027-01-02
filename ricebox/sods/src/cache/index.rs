//! A shared map of the last observation at each relative instruction address.
//! The map does not own readers or their cursors. A write relinks one key, not
//! all readers; a reader copies one stable, complete section before yielding.
//! No entry in this map confers authority to execute.
#[path = "module_bytes.rs"]
mod module_bytes;
#[path = "wire.rs"]
mod wire;
#[path = "slot_rows.rs"]
mod slot_rows;
use slot_rows::SlotRows;
use std::{cell::RefCell, collections::HashMap};

#[path = "../support/limits.rs"]
mod limits;
use limits::{ENTRY_LIMIT, START_LIMIT as SECTION_LIMIT};
// Retain up to eight recent tombstones per section. Older readers
// recover via a snapshot once their base falls below lost_through.
const DELETION_LIMIT: usize = 8;
const NO_SECTION: u32 = u32::MAX;
// One past every low-byte slot, including slot 255.
const EMPTY: u16 = wire::SLOTS as u16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Value {
    rule: u32,
    chunk: u32,
    plan: u32,
}
#[derive(Clone, Copy)]
struct Links {
    newer: u16,
    older: u16,
}
impl Default for Links {
    fn default() -> Self {
        Self {
            newer: EMPTY,
            older: EMPTY,
        }
    }
}
#[derive(Clone, Copy)]
struct Row {
    value: Option<Value>,
    version: u64,
    recent: Links,
    deleted: Links,
}

struct Section {
    rows: SlotRows<Row>,
    newest: u16,
    first_deleted: u16,
    last_deleted: u16,
    deleted: usize,
    lost_through: u64,
    version: u64,
    newer: u32,
    older: u32,
}
impl Default for Section {
    fn default() -> Self {
        Self {
            rows: SlotRows::default(),
            newest: EMPTY,
            first_deleted: EMPTY,
            last_deleted: EMPTY,
            deleted: 0,
            lost_through: 0,
            version: 0,
            newer: NO_SECTION,
            older: NO_SECTION,
        }
    }
}
impl Section {
    fn unlink_recent(&mut self, links: Links) {
        if links.newer == EMPTY {
            self.newest = links.older;
        } else {
            self.rows.get_mut(links.newer as u8).unwrap().recent.older = links.older;
        }
        if links.older != EMPTY {
            self.rows.get_mut(links.older as u8).unwrap().recent.newer = links.newer;
        }
    }
    fn unlink_deleted(&mut self, links: Links) {
        if links.newer == EMPTY {
            self.first_deleted = links.older;
        } else {
            self.rows.get_mut(links.newer as u8).unwrap().deleted.older = links.older;
        }
        if links.older == EMPTY {
            self.last_deleted = links.newer;
        } else {
            self.rows.get_mut(links.older as u8).unwrap().deleted.newer = links.newer;
        }
        self.deleted -= 1;
    }
    fn write(&mut self, slot: u8, value: Option<Value>, version: u64, cap: usize) {
        // Links name slots, not ranks: unlink neighbors first, then replace the
        // resident row in place. An overwrite never moves its packed neighbors.
        if let Some(old) = self.rows.get(slot).copied() {
            self.unlink_recent(old.recent);
            if old.value.is_none() {
                self.unlink_deleted(old.deleted);
            }
        }
        let recent = Links {
            newer: EMPTY,
            older: self.newest,
        };
        if self.newest != EMPTY {
            self.rows.get_mut(self.newest as u8).unwrap().recent.newer = slot as u16;
        }
        self.newest = slot as u16;
        let mut deleted = Links::default();
        if value.is_none() {
            deleted.older = self.first_deleted;
            if self.first_deleted != EMPTY {
                self.rows
                    .get_mut(self.first_deleted as u8)
                    .unwrap()
                    .deleted
                    .newer = slot as u16;
            } else {
                self.last_deleted = slot as u16;
            }
            self.first_deleted = slot as u16;
            self.deleted += 1;
        }
        self.rows.insert(
            slot,
            Row {
                value,
                version,
                recent,
                deleted,
            },
        );
        if self.deleted > cap {
            let evicted = self.rows.remove(self.last_deleted as u8).unwrap();
            self.unlink_recent(evicted.recent);
            self.unlink_deleted(evicted.deleted);
            // Never recompute this floor from retained rows. Once a delete is
            // gone an old reader cannot infer it from an unrelated later set.
            self.lost_through = self.lost_through.max(evicted.version);
        }
        self.version = version;
    }
}
#[derive(Default)]
struct Index {
    // A sparse section can contain its first row inline. Keep that body out
    // of spare hash buckets: growth moves compact keys/pointers rather than
    // allocating old and new tables of large sections at the same time.
    sections: HashMap<u32, Box<Section>>,
    newest: Option<u32>,
    tick: u64,
    live: usize,
}
impl Index {
    fn value(&self, pc: u32) -> Option<Row> {
        self.sections
            .get(&(wire::section(pc)))?
            .rows
            .get(pc as u8)
            .copied()
            .filter(|r| r.value.is_some())
    }
    fn set(&mut self, pc: u32, next: Option<Value>, cap: usize) -> bool {
        let key = wire::section(pc);
        let old = self.value(pc).and_then(|r| r.value);
        if old == next {
            return true;
        }
        if (old.is_none() && next.is_some() && self.live >= ENTRY_LIMIT)
            || (!self.sections.contains_key(&key) && self.sections.len() >= SECTION_LIMIT)
        {
            return false;
        }
        let Some(version) = self.tick.checked_add(1) else {
            return false;
        };
        // Track changed sections in recency order as well; an unrelated write
        // requires no reader enumeration, strong reference or notification.
        if self.newest != Some(key) {
            if let Some(section) = self.sections.get(&key) {
                let (n, o) = (section.newer, section.older);
                if n != NO_SECTION {
                    self.sections.get_mut(&n).unwrap().older = o;
                }
                if o != NO_SECTION {
                    self.sections.get_mut(&o).unwrap().newer = n;
                }
            }
            if let Some(head) = self.newest {
                self.sections.get_mut(&head).unwrap().newer = key;
            }
            let d = self.sections.entry(key).or_default();
            d.newer = NO_SECTION;
            d.older = self.newest.unwrap_or(NO_SECTION);
            self.newest = Some(key);
        }
        self.sections
            .get_mut(&key)
            .unwrap()
            .write(pc as u8, next, version, cap);
        self.live = self.live + usize::from(old.is_none()) - usize::from(next.is_none());
        self.tick = version;
        true
    }
    fn observe(&mut self, pc: u32, rule: u32, chunk: u32) -> bool {
        if rule == 0 || chunk == 0 {
            return false;
        }
        if self
            .value(pc)
            .and_then(|r| r.value)
            .is_some_and(|v| v.rule == rule)
        {
            return true;
        }
        self.set(
            pc,
            Some(Value {
                rule,
                chunk,
                plan: 0,
            }),
            DELETION_LIMIT,
        )
    }
    fn associate(&mut self, pc: u32, stamp: u64, plan: u32) -> bool {
        let Some(r) = self.value(pc) else {
            return false;
        };
        let Some(v) = r.value else {
            return false;
        };
        stamp != 0
            && plan != 0
            && r.version == stamp
            && self.set(pc, Some(Value { plan, ..v }), DELETION_LIMIT)
    }
    fn envelope(&self, key: u32, known: bool, base: u64) -> Option<Vec<u8>> {
        let section = self.sections.get(&key);
        let target = section.map_or(0, |s| s.version);
        if base > target || (!known && base != 0) {
            return None;
        }
        let snapshot = !known || section.is_some_and(|s| base < s.lost_through);
        let mut out = Vec::with_capacity(wire::HEADER);
        out.extend_from_slice(wire::TAG);
        out.extend_from_slice(&key.to_le_bytes());
        out.extend_from_slice(&base.to_le_bytes());
        out.extend_from_slice(&target.to_le_bytes());
        out.push(u8::from(snapshot));
        out.extend_from_slice(&0u16.to_le_bytes());
        let mut count = 0u16;
        if let Some(s) = section {
            let mut id = s.newest;
            while id != EMPTY {
                let r = s.rows.get(id as u8).unwrap();
                if !snapshot && r.version <= base {
                    break;
                }
                if r.value.is_some() || !snapshot {
                    let v = r.value.unwrap_or(Value {
                        rule: 0,
                        chunk: 0,
                        plan: 0,
                    });
                    out.push(id as u8);
                    for word in [v.rule, v.chunk, v.plan] {
                        out.extend_from_slice(&word.to_le_bytes());
                    }
                    count += 1;
                }
                id = r.recent.older;
            }
        }
        out[wire::COUNT..wire::HEADER].copy_from_slice(&count.to_le_bytes());
        Some(out)
    }
}
thread_local! {
    static INDEX: RefCell<Index> = RefCell::new(Index::default());
    static REPLY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn observe(pc: u32, rule: u32, chunk: u32) -> u32 {
    INDEX.with_borrow_mut(|i| i.observe(pc, rule, chunk).into())
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn associate(pc: u32, stamp: u64, plan: u32) -> u32 {
    INDEX.with_borrow_mut(|i| i.associate(pc, stamp, plan).into())
}
// Private deletion of a catalog hint, never a change to executable permission.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn forget(pc: u32) -> u32 {
    INDEX.with_borrow_mut(|i| i.set(pc, None, DELETION_LIMIT).into())
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn stamp(pc: u32) -> u64 {
    INDEX.with_borrow(|i| i.value(pc).map_or(0, |r| r.version))
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn version() -> u64 {
    INDEX.with_borrow(|i| i.tick)
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn section_version(key: u32) -> u64 {
    INDEX.with_borrow(|i| i.sections.get(&key).map_or(0, |d| d.version))
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn newest_section() -> u32 {
    INDEX.with_borrow(|i| i.newest.unwrap_or(NO_SECTION))
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn older_section(key: u32) -> u32 {
    INDEX.with_borrow(|i| i.sections.get(&key).map_or(NO_SECTION, |d| d.older))
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn stat(which: u32) -> u32 {
    INDEX.with_borrow(|i| if which == 0 { i.live } else { i.sections.len() } as u32)
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn envelope(key: u32, known: u32, base: u64) -> u32 {
    if known > 1 {
        return 0;
    }
    let Some(bytes) = INDEX.with_borrow(|i| i.envelope(key, known == 1, base)) else {
        return 0;
    };
    let len = bytes.len() as u32;
    REPLY.with_borrow_mut(|out| *out = bytes);
    len
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn reply_pointer() -> *const u8 {
    REPLY.with_borrow(|b| b.as_ptr())
}

#[cfg(test)]
#[path = "../../test/unit/cache/index.rs"]
mod tests;
