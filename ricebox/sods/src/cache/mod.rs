//! Bounded, owner-local metadata intake. Content is not execution permission.
//! Directory entries only identify immutable Image records. Every executable
//! publication still uses Code's complete current dependency authorization.
pub(crate) mod preparation_records;
use crate::{
    mem::index::RelImage,
    cache::preparation_records::RuleRecord,
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
};
mod wire;
pub(crate) use wire::TRANSFER;

// An SDLEARN1 frame carries a kind and count. Each record adds an
// offset (or rule id) and its byte length before the variable content.
const RULE_TAG: &[u8; 8] = b"SDLEARN1";
const RULE_COUNT: usize = RULE_TAG.len() + size_of::<u8>();
const RULE_HEADER: usize = RULE_COUNT + size_of::<u32>();
const RECORD_HEADER: usize = 2 * size_of::<u32>();
const MAX_CHUNK_RULES: usize = 256; // Per transfer, independent of directory slots.
const MAX_PLAN_BYTES: usize = 64 * 1024; // One receipt can span multiple transfers.

#[derive(Clone, Copy)]
struct Entry {
    content: u32,
    chunk: u32,
    plan: u32,
}
struct Directory {
    entries: Box<[Option<Entry>; wire::SLOTS]>,
    changed: [u64; wire::WORDS],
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
    if total != bytes.len() || bytes.len() < wire::HEADER || !bytes.starts_with(wire::TAG) {
        return None;
    }
    let word = |b: &[u8]| b.try_into().ok().map(u32::from_le_bytes);
    let wide = |b: &[u8]| b.try_into().ok().map(u64::from_le_bytes);
    if word(&bytes[wire::KEY..wire::BASE])? != key {
        return None;
    }
    let base = wide(&bytes[wire::BASE..wire::THROUGH])?;
    let through = wide(&bytes[wire::THROUGH..wire::SNAPSHOT])?;
    let snapshot = match bytes[wire::SNAPSHOT] {
        0 => false,
        1 => true,
        _ => return None,
    };
    let count = u16::from_le_bytes(bytes[wire::COUNT..wire::HEADER].try_into().ok()?) as usize;
    let old = sections.get(&key);
    if base != old.map_or(0, |s| s.version)
        || through < base
        || (old.is_some() && through == base)
        || (!snapshot && old.is_none())
        || count > wire::SLOTS
        || bytes.len() != wire::HEADER + wire::ROW * count
        || (through == 0 && count != 0)
    {
        return None;
    }
    let mut seen = [0u64; wire::WORDS];
    let mut rows = Vec::with_capacity(count);
    for row in bytes[wire::HEADER..].chunks_exact(wire::ROW) {
        let at = row[0] as usize;
        let (group, mark) = wire::position(row[0]);
        if seen[group] & mark != 0 {
            return None;
        }
        seen[group] |= mark;
        let mut fields = row[1..].chunks_exact(size_of::<u32>());
        let (content, chunk, plan) = (word(fields.next()?)?, word(fields.next()?)?, word(fields.next()?)?);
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
        entries: Box::new([None; wire::SLOTS]),
        changed: [0; wire::WORDS],
    });
    if snapshot {
        section.entries.fill(None);
    }
    for (slot, value) in rows {
        section.entries[slot] = value;
    }
    section.version = through;
    section.changed = [0; wire::WORDS];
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
    publishing_rules: bool,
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
    events: crate::support::inline_storage::SmallQueue<(u32, RuleRecord),16>,
    count: usize,
}
impl Owner {
    pub fn new(length: u32) -> Self {
        Self {
            enabled: false,
            publishing_rules: false,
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
    #[inline]
    pub(crate) fn publishes_rules(&self) -> bool {
        self.publishing_rules
    }
    pub fn enable(&mut self, consuming: bool) -> bool {
        self.enable_mode(true, consuming)
    }
    pub(crate) fn enable_recipe_retention(&mut self) -> bool {
        self.enable_mode(false, false)
    }
    fn enable_mode(&mut self, publishing_rules: bool, consuming: bool) -> bool {
        if self.enabled {
            false
        } else {
            self.enabled = true;
            self.publishing_rules = publishing_rules;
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
    /// Pause intake only after an actual empty cold cut has been committed.
    /// A zero-version section is necessarily an empty snapshot. Keep its
    /// scope and cursor so a second reader can publish into this section.
    pub(crate) fn pause_empty(&mut self, scope: [u64; 3]) -> bool {
        if !self.enabled || !self.consuming || self.scope != Some(scope)
            || self.pending.is_some() || self.partial.is_some()
            || self.directories.len() != 1
            || !self.directories.values().next().is_some_and(|d| d.version == 0 && d.changed == [0; wire::WORDS])
        {
            return false;
        }
        self.consuming = false;
        true
    }

    /// A fresh single-owner SDK drive can initially observe only. Before
    /// its first completion, no private host directory entry can exist.
    pub(crate) fn resume_consuming(&mut self, image: u64, reader: u64, incarnation: u64) -> bool {
        if !self.publishing_rules || self.consuming {
            return false;
        }
        if let Some(scope) = self.scope {
            self.consuming = scope == [image, reader, incarnation];
            return self.consuming;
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
            let (group, bit) = wire::position(slot);
            d.changed[group] |= bit;
        }
    }
    #[inline(never)]
    pub fn observe(&mut self, offset: u32, rule: u32, record: RuleRecord) {
        if !self.publishing_rules
            || self.count == crate::support::limits::ENTRY_LIMIT
            || self.observed.get(offset) == Some(rule)
        {
            return;
        }
        if self.observed.set(offset, rule) {
            // Only exact already-installed content at this exact entry is
            // suppressed. Another placement or changed content remains an event.
            if !self.directories.is_empty() && self.rule_already_installed_cold(offset, rule) {
                return;
            }
            self.events.push_back((offset, record));
            self.count += 1;
        }
    }
    #[cold]
    #[inline(never)]
    fn rule_already_installed_cold(&self, offset: u32, rule: u32) -> bool {
        self.directories
            .get(&wire::section(offset))
            .and_then(|d| d.entries[offset as u8 as usize])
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
        let request = if let Some(directory) = self.directories.get(&wire::section(offset)) {
            let entry = directory.entries[offset as u8 as usize];
            let (group, bit) = wire::position(offset as u8);
            if directory.changed[group] & bit != 0 {
                let Some(token) = ticket() else {
                    self.enabled = false;
                    return false;
                };
                self.pending = Some(Request {
                    token,
                    kind: 1,
                    id: wire::section(offset),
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
            (1, wire::section(offset), 0)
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
                let header = bytes.get(..wire::SCOPE)?;
                for (word, expected) in
                    header
                        .chunks_exact(size_of::<u64>())
                        .zip([image, reader, incarnation, request.token])
                {
                    if u64::from_le_bytes(word.try_into().ok()?) != expected {
                        return None;
                    }
                }
                accept_section(
                    &mut self.directories,
                    request.id,
                    &bytes[wire::SCOPE..],
                    total.checked_sub(wire::SCOPE)?,
                )?;
                self.pending = None;
                Some(Imported::None)
            }
            2 => {
                if total != bytes.len()
                    || bytes.len() < RULE_HEADER
                    || !bytes.starts_with(RULE_TAG)
                    || bytes[RULE_TAG.len()] != 4
                {
                    return None;
                }
                let count = u32::from_le_bytes(bytes[RULE_COUNT..RULE_HEADER].try_into().ok()?) as usize;
                if count > MAX_CHUNK_RULES {
                    return None;
                }
                let mut at = RULE_HEADER;
                let mut records = Vec::with_capacity(count);
                let mut ids = BTreeSet::new();
                for _ in 0..count {
                    let header = bytes.get(at..at.checked_add(RECORD_HEADER)?)?;
                    let id = u32::from_le_bytes(header[..4].try_into().ok()?);
                    let size = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
                    at += RECORD_HEADER;
                    if id == 0 || !ids.insert(id) {
                        return None;
                    }
                    let end = at.checked_add(size)?;
                    records.push((id, preparation_records::read_record(bytes.get(at..end)?)?));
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
                if total > MAX_PLAN_BYTES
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
        let mut out = RULE_TAG.to_vec();
        out.push(3);
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut count = 0u32;
        while let Some((offset, record)) = self.events.front() {
            let bytes = preparation_records::record_bytes(record);
            if RULE_HEADER + RECORD_HEADER + bytes.len() > TRANSFER {
                self.events.pop_front();
                continue;
            }
            if out.len() + RECORD_HEADER + bytes.len() > TRANSFER {
                break;
            }
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&bytes);
            self.events.pop_front();
            count += 1;
        }
        out[RULE_COUNT..RULE_HEADER].copy_from_slice(&count.to_le_bytes());
        out
    }
}

#[cfg(test)]
#[path = "index.rs"]
mod shared_index;

#[cfg(test)]
#[path = "../../test/unit/cache/envelope.rs"]
mod envelope_tests;
