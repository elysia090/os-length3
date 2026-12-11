//! Bounded, owner-local metadata intake. Content is not execution permission.
//! Directory entries only identify immutable Image records. Every executable
//! publication still uses Code's complete current dependency authorization.
use crate::{
    cache::RelImage,
    learning::{self, RuleRecord},
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
};
pub(crate) const TRANSFER: usize = 4096;
const PLAN_LIMIT: usize = 65536;
#[derive(Clone, Copy)]
struct Entry {
    content: u32,
    chunk: u32,
    plan: u32,
}
struct Directory {
    entries: Box<[Option<Entry>; 256]>,
    changed: [u64; 4],
    version: u64,
}
/// Decode a whole, private response before changing the directory or its cursor.
/// Row versions need not be consecutive: the writer gives the last replacement
/// per key in a synchronized cut. The current request still checks the base,
/// section and generation; a hash, an old recipe, or a partial reply isn't one.
fn accept_section(
    sections: &mut BTreeMap<u32, Directory>,
    key: u32,
    bytes: &[u8],
    total: usize,
) -> Option<()> {
    if total != bytes.len() || bytes.len() < 31 || bytes.get(..8)? != b"SDDIR002" {
        return None;
    }
    let word = |b: &[u8]| b.try_into().ok().map(u32::from_le_bytes);
    let wide = |b: &[u8]| b.try_into().ok().map(u64::from_le_bytes);
    if word(&bytes[8..12])? != key {
        return None;
    }
    let base = wide(&bytes[12..20])?;
    let through = wide(&bytes[20..28])?;
    let snapshot = match bytes[28] {
        0 => false,
        1 => true,
        _ => return None,
    };
    let count = u16::from_le_bytes(bytes[29..31].try_into().ok()?) as usize;
    let old = sections.get(&key);
    if base != old.map_or(0, |s| s.version)
        || through < base
        || (old.is_some() && through == base)
        || (!snapshot && old.is_none())
        || count > 256
        || bytes.len() != 31 + 13 * count
        || (through == 0 && count != 0)
    {
        return None;
    }
    let mut seen = [0u64; 4];
    let mut rows = Vec::with_capacity(count);
    for row in bytes[31..].chunks_exact(13) {
        let at = row[0] as usize;
        let mark = 1u64 << (at % 64);
        if seen[at / 64] & mark != 0 {
            return None;
        }
        seen[at / 64] |= mark;
        let (content, chunk, plan) = (word(&row[1..5])?, word(&row[5..9])?, word(&row[9..13])?);
        let value = if content != 0 && chunk != 0 {
            Some(Entry {
                content,
                chunk,
                plan,
            })
        } else if !snapshot && (content, chunk, plan) == (0, 0, 0) {
            None
        } else {
            return None;
        };
        rows.push((at, value));
    }
    // First mutation. Base, shape, row uniqueness and every row are checked.
    let section = sections.entry(key).or_insert_with(|| Directory {
        version: 0,
        entries: Box::new([None; 256]),
        changed: [0; 4],
    });
    if snapshot {
        section.entries.fill(None);
    }
    for (slot, value) in rows {
        section.entries[slot] = value;
    }
    section.version = through;
    section.changed = [0; 4];
    Some(())
}

#[derive(Clone, Copy)]
pub(crate) struct Request {
    pub token: u64,
    pub kind: u32,
    pub id: u32,
    pub offset: u32,
    pub entry: u32,
}
thread_local! { static NEXT: Cell<u64> = const { Cell::new(0) }; }
fn ticket() -> Option<u64> {
    NEXT.with(|n| {
        let next = n.get().checked_add(1)?;
        n.set(next);
        Some(next)
    })
}
pub(crate) enum Imported {
    None,
    Rules(u32, Vec<(u32, RuleRecord)>),
    Plan(u32, u32, Vec<u8>),
}
pub(crate) struct Owner {
    enabled: bool,
    consuming: bool,
    scope: Option<[u64; 3]>,
    directories: BTreeMap<u32, Directory>,
    chunks: BTreeSet<u32>,
    declined_chunks: BTreeSet<u32>,
    content: BTreeMap<u32, u32>,
    plans: BTreeSet<u32>,
    declined_plans: BTreeSet<u32>,
    pending: Option<Request>,
    partial: Option<(u32, usize, Vec<u8>)>,
    observed: RelImage<u32>,
    events: crate::inline::SmallQueue<(u32, RuleRecord),16>,
    count: usize,
}
impl Owner {
    pub fn new(length: u32) -> Self {
        Self {
            enabled: false,
            consuming: false,
            scope: None,
            directories: BTreeMap::new(),
            chunks: BTreeSet::new(),
            declined_chunks: BTreeSet::new(),
            content: BTreeMap::new(),
            plans: BTreeSet::new(),
            declined_plans: BTreeSet::new(),
            pending: None,
            partial: None,
            observed: RelImage::new_adaptive(length),
            events: Default::default(),
            count: 0,
        }
    }
    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }
    pub fn enable(&mut self, consuming: bool) -> bool {
        if self.enabled {
            false
        } else {
            self.enabled = true;
            self.consuming = consuming;
            true
        }
    }
    pub fn set_scope(&mut self, image: u64, reader: u64, incarnation: u64) -> bool {
        if !self.consuming
            || self.scope.is_some()
            || self.pending.is_some()
            || image == 0
            || reader == 0
        {
            return false;
        }
        self.scope = Some([image, reader, incarnation]);
        true
    }
    /// A fresh single-owner SDK drive can initially observe only. Before
    /// its first completion, no private host directory entry can exist.
    pub(crate) fn resume_consuming(&mut self, image: u64, reader: u64, incarnation: u64) -> bool {
        if !self.enabled || self.consuming {
            return false;
        }
        self.consuming = true;
        if self.set_scope(image, reader, incarnation) {
            true
        } else {
            self.consuming = false;
            false
        }
    }
    pub fn request(&self) -> Option<Request> {
        self.pending
    }
    pub fn invalidate(&mut self, bucket: u32, slot: u8) {
        if let Some(d) = self.directories.get_mut(&bucket) {
            d.changed[slot as usize / 64] |= 1 << (slot % 64);
        }
    }
    pub fn observe(&mut self, offset: u32, rule: u32, record: &RuleRecord) {
        if !self.enabled
            || self.observed.get(offset) == Some(rule)
            || self.count == learning::MAX_RULES
        {
            return;
        }
        if self.observed.set(offset, rule) {
            // Only exact already-installed content at this exact entry is
            // suppressed. Another placement or changed content remains an event.
            if !self.directories.is_empty() && self.rule_already_installed(offset, rule) {
                return;
            }
            self.events.push_back((offset, record.clone()));
            self.count += 1;
        }
    }
    #[inline(never)]
    fn rule_already_installed(&self, offset: u32, rule: u32) -> bool {
        self.directories
            .get(&(offset >> 8))
            .and_then(|d| d.entries[(offset & 255) as usize])
            .is_some_and(|e| self.content.get(&e.content) == Some(&rule))
    }

    #[inline]
    pub(crate) fn consumes(&self) -> bool {
        self.consuming
    }
    pub fn next(&mut self, offset: u32) -> bool {
        if !self.consuming {
            return false;
        }
        if self.pending.is_some() {
            return true;
        }
        let request = if let Some(directory) = self.directories.get(&(offset >> 8)) {
            let entry = directory.entries[(offset & 255) as usize];
            if directory.changed[((offset & 255) / 64) as usize] & (1 << (offset % 64)) != 0 {
                let Some(token) = ticket() else {
                    self.enabled = false;
                    return false;
                };
                self.pending = Some(Request {
                    token,
                    kind: 1,
                    id: offset >> 8,
                    offset: 0,
                    entry: offset,
                });
                return true;
            }
            let Some(entry) = entry else {
                return false;
            };
            if entry.chunk != 0
                && !self.chunks.contains(&entry.chunk)
                && !self.declined_chunks.contains(&entry.chunk)
            {
                (2, entry.chunk, 0)
            } else if entry.plan != 0
                && !self.plans.contains(&entry.plan)
                && !self.declined_plans.contains(&entry.plan)
            {
                let at = self
                    .partial
                    .as_ref()
                    .filter(|p| p.0 == entry.plan)
                    .map_or(0, |p| p.2.len());
                (3, entry.plan, at as u32)
            } else {
                return false;
            }
        } else {
            (1, offset >> 8, 0)
        };
        let Some(token) = ticket() else {
            self.enabled = false;
            return false;
        };
        self.pending = Some(Request {
            token,
            kind: request.0,
            id: request.1,
            offset: request.2,
            entry: offset,
        });
        true
    }
    pub fn import(&mut self, token: u64, total: usize, bytes: Vec<u8>) -> Option<Imported> {
        let request = self.pending?;
        if request.token != token || bytes.len() > TRANSFER {
            return None;
        }
        match request.kind {
            1 => {
                let [image, reader, incarnation] = self.scope?;
                let header = bytes.get(..32)?;
                for (word, expected) in
                    header
                        .chunks_exact(8)
                        .zip([image, reader, incarnation, request.token])
                {
                    if u64::from_le_bytes(word.try_into().ok()?) != expected {
                        return None;
                    }
                }
                accept_section(
                    &mut self.directories,
                    request.id,
                    &bytes[32..],
                    total.checked_sub(32)?,
                )?;
                self.pending = None;
                Some(Imported::None)
            }
            2 => {
                if total != bytes.len()
                    || bytes.len() < 13
                    || &bytes[..8] != b"SDLEARN1"
                    || bytes[8] != 4
                {
                    return None;
                }
                let count = u32::from_le_bytes(bytes[9..13].try_into().ok()?) as usize;
                if count > 256 {
                    return None;
                }
                let mut at = 13usize;
                let mut records = Vec::with_capacity(count);
                let mut ids = BTreeSet::new();
                for _ in 0..count {
                    let header = bytes.get(at..at.checked_add(8)?)?;
                    let id = u32::from_le_bytes(header[..4].try_into().ok()?);
                    let size = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
                    at += 8;
                    if id == 0 || !ids.insert(id) {
                        return None;
                    }
                    let end = at.checked_add(size)?;
                    records.push((id, learning::read_record(bytes.get(at..end)?)?));
                    at = end;
                }
                if at != bytes.len() {
                    return None;
                }
                self.pending = None;
                Some(Imported::Rules(request.id, records))
            }
            3 => {
                if total == 0 && bytes.is_empty() {
                    self.declined_plans.insert(request.id);
                    self.pending = None;
                    self.partial = None;
                    return Some(Imported::None);
                }
                if total > PLAN_LIMIT
                    || bytes.is_empty()
                    || request.offset as usize > total
                    || bytes.len() > total - request.offset as usize
                {
                    return None;
                }
                if request.offset == 0 {
                    self.partial = Some((request.id, total, Vec::with_capacity(total)));
                }
                let partial = self.partial.as_mut()?;
                if partial.0 != request.id
                    || partial.1 != total
                    || partial.2.len() != request.offset as usize
                {
                    return None;
                }
                partial.2.extend_from_slice(&bytes);
                self.pending = None;
                if partial.2.len() == total {
                    let (_, _, bytes) = self.partial.take()?;
                    Some(Imported::Plan(request.id, request.entry, bytes))
                } else {
                    Some(Imported::None)
                }
            }
            _ => None,
        }
    }
    pub fn installed_rule(&mut self, content: u32, rule: u32) -> bool {
        if let Some(&old) = self.content.get(&content) {
            return old == rule;
        }
        self.content.insert(content, rule);
        true
    }
    pub fn complete_chunk(&mut self, chunk: u32, accepted: bool) {
        if accepted {
            self.chunks.insert(chunk);
        } else {
            self.declined_chunks.insert(chunk);
        }
    }
    pub fn complete_plan(&mut self, plan: u32, accepted: bool) {
        if accepted {
            self.plans.insert(plan);
        } else {
            self.declined_plans.insert(plan);
        }
    }
    pub fn export(&mut self) -> Vec<u8> {
        if self.events.is_empty() {
            return Vec::new();
        }
        let mut out = b"SDLEARN1".to_vec();
        out.push(3);
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut count = 0u32;
        while let Some((offset, record)) = self.events.front() {
            let bytes = learning::record_bytes(record);
            if bytes.len() + 21 > TRANSFER {
                self.events.pop_front();
                continue;
            }
            if out.len() + 8 + bytes.len() > TRANSFER {
                break;
            }
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&bytes);
            self.events.pop_front();
            count += 1;
        }
        out[9..13].copy_from_slice(&count.to_le_bytes());
        out
    }
}

#[cfg(test)]
#[path = "catalog/index.rs"]
mod shared_index;

#[cfg(test)]
mod envelope_tests {
    use super::*;
    fn frame(k: u32, base: u64, to: u64, snapshot: bool, rows: &[(u8, u32, u32, u32)]) -> Vec<u8> {
        let mut b = b"SDDIR002".to_vec();
        b.extend(k.to_le_bytes());
        b.extend(base.to_le_bytes());
        b.extend(to.to_le_bytes());
        b.push(snapshot.into());
        b.extend((rows.len() as u16).to_le_bytes());
        for (at, c, r, p) in rows {
            b.push(*at);
            b.extend(c.to_le_bytes());
            b.extend(r.to_le_bytes());
            b.extend(p.to_le_bytes());
        }
        b
    }
    fn scoped(scope: [u64; 3], token: u64, frame: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        for word in scope.into_iter().chain([token]) {
            b.extend(word.to_le_bytes());
        }
        b.extend(frame);
        b
    }
    #[test]
    fn stale_incomplete_and_foreign_directory_replies_do_not_move_a_cursor() {
        let mut index = BTreeMap::new();
        let initial = frame(9, 0, 8, true, &[(3, 7, 11, 0)]);
        accept_section(&mut index, 9, &initial, initial.len()).unwrap();
        for f in [
            frame(10, 8, 9, false, &[(3, 19, 12, 1)]),
            frame(9, 7, 9, false, &[(3, 19, 12, 1)]),
            frame(9, 8, 8, false, &[(3, 19, 12, 1)]),
            frame(9, 8, 9, false, &[(3, 19, 12, 1), (3, 7, 0, 0)]),
            frame(9, 8, 9, false, &[(3, 19, 12, 1), (8, 0, 0, 1)]),
            frame(9, 8, 9, true, &[(3, 0, 0, 0)]),
        ] {
            assert!(accept_section(&mut index, 9, &f, f.len()).is_none());
            assert_eq!(index[&9].version, 8);
            assert_eq!(index[&9].entries[3].unwrap().content, 7);
        }
        let f = frame(9, 8, 10, false, &[(3, 0, 0, 0), (5, 19, 12, 1)]);
        assert!(accept_section(&mut index, 9, &f, f.len() - 1).is_none());
        assert!(accept_section(&mut index, 9, &f[..f.len() - 1], f.len() - 1).is_none());
        assert_eq!(index[&9].version, 8);
        accept_section(&mut index, 9, &f, f.len()).unwrap();
        assert_eq!(index[&9].version, 10);
        assert!(index[&9].entries[3].is_none());
        assert_eq!(index[&9].entries[5].unwrap().content, 19);
    }
    #[test]
    fn captured_envelope_is_scoped_and_only_a_real_acceptance_consumes_the_ticket() {
        let scope = [71, 92, 5];
        let mut owner = Owner::new(65536);
        assert!(owner.enable(true));
        assert!(owner.set_scope(scope[0], scope[1], scope[2]));
        assert!(!owner.set_scope(71, 93, 5));
        assert!(owner.next(3));
        let t = owner.request().unwrap().token;
        let cut = frame(0, 0, 3, true, &[(3, 17, 18, 0)]);
        for wrong in [[70, 92, 5], [71, 91, 5], [71, 92, 6]] {
            let b = scoped(wrong, t, &cut);
            assert!(owner.import(t, b.len(), b).is_none());
            assert_eq!(owner.request().unwrap().token, t);
        }
        let old = scoped(scope, t + 1, &cut);
        assert!(owner.import(t, old.len(), old).is_none());
        assert!(owner.directories.is_empty());
        let b = scoped(scope, t, &cut);
        assert!(owner.import(t, b.len(), b.clone()).is_some());
        assert!(owner.import(t, b.len(), b).is_none());
        assert_eq!(owner.directories[&0].version, 3);
        assert!(owner.next(3));
        assert_eq!(owner.request().unwrap().kind, 2); // no code execution or binding
    }
}
