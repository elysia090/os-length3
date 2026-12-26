//! Read-only input namespace and process-owned descriptors. Open file descriptions
//! share offsets across dup, but descriptors own their close-on-exec bit.
//! Replacing a granted pathname never changes an already open input snapshot.
use std::{cell::Cell, collections::BTreeMap, rc::Rc};
pub(crate) const LIMIT: usize = 64;
pub(crate) const UNAVAILABLE: i64 = i64::MIN;
/// The call waits for another process. It is asked again later.
pub(crate) const WAITING: i64 = i64::MIN + 1;
const NONBLOCK: u32 = 0x800;
const NULL: u64 = 0x103;
const ZERO: u64 = 0x105;
/// One read of `/dev/zero`.
const MOST_ZEROS: usize = 32 << 20;
/// The standalone grant bounds apply to complete canonical UTF-8 names, not
/// component prefixes, internal terminators, or metadata-only file sizes.
pub(crate) const MAX_INPUT_ENTRIES: usize = 1024;
const MAX_INPUT_NAMES: usize = 64 << 10;
/// The content of all files, or of one.
pub(crate) const MAX_INPUT_CONTENT: usize = 32 << 20;
pub(crate) struct NamespaceSize {
    entries: usize,
    names: usize,
    content: usize,
}
impl Default for NamespaceSize {
    fn default() -> Self {
        Self {
            entries: 0,
            names: b"/".len() + b"/dev".len() + b"/dev/tty".len(),
            content: 0,
        }
    }
}
impl NamespaceSize {
    pub fn include(&mut self, name: usize, content: usize) -> Result<(), i64> {
        let entries = self.entries.checked_add(1).ok_or(-22)?;
        let names = self.names.checked_add(name).ok_or(-22)?;
        let bytes = self.content.checked_add(content).ok_or(-22)?;
        if entries > MAX_INPUT_ENTRIES || names > MAX_INPUT_NAMES || bytes > MAX_INPUT_CONTENT {
            return Err(-22);
        }
        self.entries = entries;
        self.names = names;
        self.content = bytes;
        Ok(())
    }
}
/// Immutable namespace input. `None` content declares metadata, not empty data.
#[derive(Clone)]
pub struct InputEntry {
    pub path: Vec<u8>,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
    pub bytes: Option<Vec<u8>>,
    pub complete: bool,
}
#[derive(Clone, Copy)]
pub(crate) struct Metadata {
    inode: u64,
    mode: u32,
    size: u64,
    uid: u32,
    gid: u32,
    links: u64,
    device: u64,
}
impl Metadata {
    pub fn encode(self) -> [u8; 144] {
        let mut out = [0; 144];
        for (offset, value) in [
            (0, 1),
            (8, self.inode),
            (16, self.links),
            (40, self.device),
            (48, self.size),
            (56, 4096),
            (64, self.size.div_ceil(512)),
        ] {
            out[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        for (offset, value) in [(24, self.mode), (28, self.uid), (32, self.gid)] {
            out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        out
    }
}
struct NamespaceNode {
    metadata: Metadata,
    bytes: Option<Vec<u8>>,
    /// Every child of this directory is declared, or this file is another
    /// name of the running program.
    complete: bool,
}
enum OpenTarget {
    Input { path: Vec<u8>, node: Rc<NamespaceNode> },
    Stream(u32),
    Pipe(super::pipe::End),
    /// `/dev/null` or `/dev/zero`.
    Device(Rc<NamespaceNode>),
}
struct OpenFileDescription {
    target: OpenTarget,
    offset: Cell<u64>,
    status: Cell<u32>,
}
#[derive(Clone)]
struct Descriptor {
    description: Rc<OpenFileDescription>,
    flags: u32,
}
/// Evidence of one synchronous walk, not permission to use its leaf.
enum WalkedName {
    FromRoot(Vec<u8>),
    FromDirectory(Vec<u8>),
}
impl WalkedName {
    fn lookup_key(self, fs: &FileSystem) -> Result<Vec<u8>, i64> {
        match self {
            Self::FromRoot(key) => Ok(key),
            // Starting at a directory did not necessarily check its ancestors.
            Self::FromDirectory(key) => fs.canonical(&key),
        }
    }
}
#[derive(Clone)]
pub(crate) struct FileSystem {
    nodes: Rc<BTreeMap<Vec<u8>, Rc<NamespaceNode>>>,
    descriptors: [Option<Descriptor>; LIMIT],
    free_descriptors: u64,
    cwd: Vec<u8>,
    next_inode: u64,
}
impl NamespaceNode {
    fn executable(&self) -> bool {
        self.metadata.mode & 0o170000 == 0o100000 && FileSystem::permission_bits(self.metadata) & 1 != 0
    }
}
/// What `exec` finds at a path.
pub(crate) enum ProgramFile<'a> {
    /// The program that the process runs.
    Running,
    /// Another name of the program the run started with.
    First,
    Content { inode: u64, bytes: &'a [u8] },
}
impl Default for FileSystem {
    fn default() -> Self {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            b"/".to_vec(),
            Rc::new(NamespaceNode {
                metadata: Metadata {
                    inode: 1,
                    mode: 0o40755,
                    size: 0,
                    uid: 65534,
                    gid: 65534,
                    links: 2,
                    device: 0,
                },
                bytes: None,
                complete: true,
            }),
        );
        let descriptors = std::array::from_fn(|fd| {
            (fd < 3).then(|| Descriptor {
                description: Rc::new(OpenFileDescription {
                    target: OpenTarget::Stream(fd as u32),
                    offset: Cell::new(0),
                    status: Cell::new(u32::from(fd != 0)),
                }),
                flags: 0,
            })
        });
        Self {
            nodes: Rc::new(nodes),
            descriptors,
            free_descriptors: !7,
            cwd: b"/".to_vec(),
            next_inode: 5,
        }
    }
}
impl FileSystem {
    fn permission_bits(metadata: Metadata) -> u32 {
        let shift = if metadata.uid == 65534 {
            6
        } else if metadata.gid == 65534 {
            3
        } else {
            0
        };
        (metadata.mode >> shift) & 7
    }
    fn missing(&self, path: &[u8]) -> i64 {
        let Some(at) = path.iter().rposition(|&b| b == b'/') else {
            return UNAVAILABLE;
        };
        let parent = &path[..at.max(1)];
        if self.nodes.get(parent).is_some_and(|n| n.complete) {
            -2
        } else {
            UNAVAILABLE
        }
    }
    fn node(&self, path: &[u8]) -> Result<&Rc<NamespaceNode>, i64> {
        #[cfg(test)]
        name_lookup_work::record();
        self.nodes.get(path).ok_or_else(|| self.missing(path))
    }
    pub fn from_entries(entries: Vec<InputEntry>) -> Result<Self, i64> {
        let mut fs = Self::default();
        Rc::get_mut(fs.nodes_mut().get_mut(b"/".as_slice()).unwrap())
            .unwrap()
            .complete = false;
        // Owned processes have no controlling terminal. Device metadata is
        // virtual, not host filesystem discovery. Opening the controlling-
        // terminal device therefore returns ENXIO without allocating an fd.
        fs.declare(InputEntry {
            path: b"/dev".to_vec(),
            mode: 0o40755,
            uid: 65534,
            gid: 65534,
            size: 0,
            bytes: None,
            complete: false,
        })?;
        let inode = fs.next_inode;
        fs.next_inode += 1;
        fs.nodes_mut().insert(
            b"/dev/tty".to_vec(),
            Rc::new(NamespaceNode {
                metadata: Metadata {
                    inode,
                    mode: 0o20666,
                    size: 0,
                    uid: 65534,
                    gid: 65534,
                    links: 1,
                    device: 0x500,
                },
                bytes: None,
                complete: false,
            }),
        );
        let mut size = NamespaceSize::default();
        for entry in entries {
            size.include(entry.path.len(), entry.bytes.as_ref().map_or(0, Vec::len))?;
            if entry.path != b"/" { fs.declare(entry)?; continue; }
            // The root exists. Its entry can only describe it.
            let root = Rc::get_mut(fs.nodes_mut().get_mut(b"/".as_slice()).unwrap()).ok_or(-22)?;
            if entry.mode & !0o7777 != 0o40000 || entry.size != 0 || entry.bytes.is_some() || root.complete { return Err(-22); }
            (root.metadata.mode, root.metadata.uid, root.metadata.gid) = (entry.mode, entry.uid, entry.gid);
            root.complete = entry.complete;
        }
        for (path, device) in [("/dev/null", NULL), ("/dev/zero", ZERO)] {
            let inode = fs.next_inode;
            fs.nodes_mut().entry(path.into()).or_insert_with(|| {
                Rc::new(NamespaceNode {
                    metadata: Metadata { inode, mode: 0o20666, size: 0, uid: 65534, gid: 65534, links: 1, device },
                    bytes: None,
                    complete: false,
                })
            });
            fs.next_inode += 1;
        }
        Ok(fs)
    }
    /// Processes share the namespace. Only its owner before the start of
    /// the program can change it.
    fn nodes_mut(&mut self) -> &mut BTreeMap<Vec<u8>, Rc<NamespaceNode>> {
        Rc::get_mut(&mut self.nodes).expect("a namespace is declared before the first fork")
    }
    fn declare(&mut self, input: InputEntry) -> Result<(), i64> {
        let InputEntry {
            path,
            mode,
            uid,
            gid,
            size,
            bytes,
            complete,
        } = input;
        if path.len() < 2
            || path.len() > 4095
            || path[0] != b'/'
            || path.last() == Some(&b'/')
            || path.contains(&0)
            || path[1..]
                .split(|&b| b == b'/')
                .any(|part| part.is_empty() || part.len() > 255 || part == b"." || part == b"..")
            || mode & !0o177777 != 0
            || !matches!(mode & 0o170000, 0o100000 | 0o40000)
            || self.nodes.contains_key(&path)
            || size > i64::MAX as u64
            || bytes
                .as_ref()
                .is_some_and(|b| b.len() > MAX_INPUT_CONTENT || b.len() as u64 != size)
            || mode & 0o170000 == 0o40000 && (size != 0 || bytes.is_some())
            || mode & 0o170000 != 0o40000 && complete && bytes.is_some()
        {
            return Err(-22);
        }
        let at = path.iter().rposition(|&b| b == b'/').unwrap();
        let parent = self.nodes_mut().get_mut(&path[..at.max(1)]).ok_or(-22)?;
        if parent.metadata.mode & 0o170000 != 0o40000 {
            return Err(-22);
        }
        if mode & 0o170000 == 0o40000 {
            let node = Rc::get_mut(parent).ok_or(-22)?;
            node.metadata.links = node.metadata.links.checked_add(1).ok_or(-28)?;
        }
        let inode = self.next_inode;
        self.next_inode = self.next_inode.checked_add(1).ok_or(-28)?;
        self.nodes_mut().insert(
            path,
            Rc::new(NamespaceNode {
                metadata: Metadata {
                    inode,
                    mode,
                    size,
                    uid,
                    gid,
                    links: if mode & 0o170000 == 0o40000 { 2 } else { 1 },
                    device: 0,
                },
                bytes,
                complete,
            }),
        );
        Ok(())
    }
    fn descriptor(&self, fd: u64) -> Result<&Descriptor, i64> {
        if fd >= LIMIT as u64 {
            return Err(-9);
        }
        self.descriptors
            .get(fd as usize)
            .and_then(Option::as_ref)
            .ok_or(-9)
    }
    fn descriptor_mut(&mut self, fd: u64) -> Result<&mut Descriptor, i64> {
        if fd >= LIMIT as u64 {
            return Err(-9);
        }
        self.descriptors
            .get_mut(fd as usize)
            .and_then(Option::as_mut)
            .ok_or(-9)
    }
    fn canonical_from(&self, base: &[u8], path: &[u8]) -> Result<Vec<u8>, i64> {
        if path.is_empty() {
            return Err(-2);
        }
        if path.len() > 4095 {
            return Err(-36);
        }
        let mut result = if path[0] == b'/' {
            b"/".to_vec()
        } else {
            base.to_vec()
        };
        for part in path.split(|&b| b == b'/').filter(|p| !p.is_empty()) {
            let current = self.node(&result)?;
            if current.metadata.mode & 0o170000 != 0o40000 {
                return Err(-20);
            }
            if Self::permission_bits(current.metadata) & 1 == 0 {
                return Err(-13);
            }
            if part.len() > 255 {
                return Err(-36);
            }
            match part {
                b"." => {}
                b".." => {
                    let last = result.iter().rposition(|&b| b == b'/').unwrap();
                    result.truncate(last.max(1));
                }
                _ => {
                    if result.len() > 1 {
                        result.push(b'/');
                    }
                    result.extend_from_slice(part);
                }
            }
        }
        if result.len() > 4095 {
            return Err(-36);
        }
        if path.ends_with(b"/")
            && self
                .nodes
                .get(&result)
                .is_some_and(|n| n.metadata.mode & 0o170000 != 0o40000)
        {
            return Err(-20);
        }
        Ok(result)
    }
    pub fn resolve_at(&self, fd: i32, path: &[u8]) -> Result<Vec<u8>, i64> {
        if path.first() == Some(&b'/') || fd == -100 {
            return self.canonical_from(&self.cwd, path);
        }
        match &self.descriptor(fd as u64)?.description.target {
            OpenTarget::Input { path: base, node } if node.metadata.mode & 0o170000 == 0o40000 => {
                self.canonical_from(base, path)
            }
            _ => Err(-20),
        }
    }
    fn walk_at(&self, fd: i32, path: &[u8]) -> Result<WalkedName, i64> {
        let key = self.resolve_at(fd, path)?;
        Ok(if path.first() == Some(&b'/') {
            WalkedName::FromRoot(key)
        } else {
            WalkedName::FromDirectory(key)
        })
    }
    fn canonical(&self, path: &[u8]) -> Result<Vec<u8>, i64> {
        self.resolve_at(-100, path)
    }
    pub fn cwd(&self) -> &[u8] {
        &self.cwd
    }
    pub fn chdir(&mut self, path: &[u8]) -> Result<(), i64> {
        let path = self.canonical(path)?;
        let node = self.node(&path)?;
        if node.metadata.mode & 0o170000 != 0o40000 {
            return Err(-20);
        }
        if Self::permission_bits(node.metadata) & 1 == 0 {
            return Err(-13);
        }
        self.cwd = path;
        Ok(())
    }
    pub fn fchdir(&mut self, fd: u64) -> Result<(), i64> {
        let OpenTarget::Input { path, node } = &self.descriptor(fd)?.description.target else {
            return Err(-20);
        };
        if node.metadata.mode & 0o170000 != 0o40000 {
            return Err(-20);
        }
        if Self::permission_bits(node.metadata) & 1 == 0 {
            return Err(-13);
        }
        self.cwd = path.clone();
        Ok(())
    }
    fn allocate(&mut self, minimum: usize, descriptor: Descriptor) -> Result<i64, i64> {
        if minimum >= LIMIT {
            return Err(-22);
        }
        let available = self.free_descriptors & (u64::MAX << minimum);
        if available == 0 {
            return Err(-24);
        }
        let next = available.trailing_zeros() as usize;
        self.free_descriptors &= !(1u64 << next);
        self.descriptors[next] = Some(descriptor);
        Ok(next as i64)
    }
    /// Allocation is checked before copying a pathname. No descriptor or
    /// shared open description exists until a successful open is published.
    pub fn has_free_descriptor(&self) -> bool {
        self.free_descriptors != 0
    }
    #[cfg(test)]
    fn open(&mut self, path: &[u8], flags: u32) -> Result<i64, i64> {
        self.open_at(-100, path, flags)
    }
    pub fn open_at(&mut self, fd: i32, path: &[u8], flags: u32) -> Result<i64, i64> {
        if !self.has_free_descriptor() {
            return Err(-24);
        }
        // Ancestors and a known non-directory with a trailing slash are
        // checked here. An ordinary missing leaf must wait until after flags.
        let selected = self.walk_at(fd, path)?;
        // O_PATH requires a distinct descriptor contract; it is not emulated
        // by a readable input file or the headless controlling-terminal rule.
        if flags & 0x200000 != 0 {
            return Err(UNAVAILABLE);
        }
        const ALLOWED: u32 = 3 | 0x100 | 0x800 | 0x8000 | 0x10000 | 0x20000 | 0x80000;
        // O_CREAT, O_TRUNC and O_APPEND change nothing on a device.
        const DEVICE: u32 = 0x40 | 0x200 | 0x400;
        let (WalkedName::FromRoot(key) | WalkedName::FromDirectory(key)) = &selected;
        let device = self.nodes.get(key).is_some_and(|n| n.metadata.mode & 0o170000 == 0o20000);
        if flags & !(ALLOWED | if device { DEVICE } else { 0 }) != 0 {
            return Err(-22);
        }
        let path = selected.lookup_key(self)?;
        let node = self.node(&path)?;
        if flags & 0x10000 != 0 && node.metadata.mode & 0o170000 != 0o40000 {
            return Err(-20);
        }
        if node.metadata.mode & 0o170000 == 0o20000 && node.metadata.device == 0x500 {
            // /dev/tty refers to this process's controlling terminal. The owned
            // userspace profile has none; this is an error, not device support.
            return Err(-6);
        }
        if node.metadata.mode & 0o170000 == 0o20000 && matches!(node.metadata.device, NULL | ZERO) {
            let target = OpenTarget::Device(Rc::clone(node));
            return self.publish(target, (flags & (3 | 0x400 | NONBLOCK)) | 0x8000, flags & 0x80000 != 0);
        }
        if !matches!(node.metadata.mode & 0o170000, 0o100000 | 0o40000) {
            return Err(UNAVAILABLE);
        }
        if flags & 3 != 0 {
            return Err(-30);
        }
        if Self::permission_bits(node.metadata) & 4 == 0 {
            return Err(-13);
        }
        if node.metadata.mode & 0o170000 == 0o100000 && node.bytes.is_none() {
            // Metadata does not grant content, including for a zero-size file.
            // Do not publish a descriptor that could suggest readable authority.
            return Err(UNAVAILABLE);
        }
        let target = OpenTarget::Input { path, node: Rc::clone(node) };
        self.publish(target, (flags & (3 | NONBLOCK)) | 0x8000, flags & 0x80000 != 0)
    }
    fn publish(&mut self, target: OpenTarget, status: u32, cloexec: bool) -> Result<i64, i64> {
        self.allocate(0, Descriptor {
            description: Rc::new(OpenFileDescription { target, offset: Cell::new(0), status: Cell::new(status) }),
            flags: u32::from(cloexec),
        })
    }
    /// The read and the write descriptor of a new pipe.
    pub fn pipe(&mut self, flags: u32) -> Result<[i64; 2], i64> {
        if flags & !(0x80000 | NONBLOCK) != 0 { return Err(if flags & !(0x80000 | NONBLOCK | 0x4000) != 0 { -22 } else { UNAVAILABLE }); }
        if self.free_descriptors.count_ones() < 2 { return Err(-24); }
        // Its inode is new only to this process. Nobody can compare more.
        self.next_inode += 1;
        let [read, write] = super::pipe::End::pair(self.next_inode - 1);
        let status = flags & NONBLOCK;
        let cloexec = flags & 0x80000 != 0;
        Ok([self.publish(OpenTarget::Pipe(read), status, cloexec)?, self.publish(OpenTarget::Pipe(write), status | 1, cloexec)?])
    }
    /// What exec closes.
    pub fn close_on_exec(&mut self) {
        for fd in 0..LIMIT as u64 {
            if self.descriptor_flags(fd) == Ok(1) { self.close(fd); }
        }
    }
    /// The file that `exec` starts, if the process may.
    pub fn program(&self, path: &[u8]) -> Result<ProgramFile<'_>, i64> {
        if path == b"/proc/self/exe" { return Ok(ProgramFile::Running); }
        let node = self.node(&self.canonical(path)?)?;
        if !node.executable() { return Err(-13); }
        match &node.bytes {
            _ if node.complete => Ok(ProgramFile::First),
            Some(bytes) => Ok(ProgramFile::Content { inode: node.metadata.inode, bytes }),
            None => Err(UNAVAILABLE),
        }
    }
    /// The content of every ELF file that can be executed, by inode.
    pub fn executables(&self) -> impl Iterator<Item = (u64, &[u8])> {
        self.nodes.values().filter(|n| n.executable()).filter_map(|n| {
            Some((n.metadata.inode, n.bytes.as_deref().filter(|b| b.starts_with(b"\x7fELF"))?))
        })
    }
    /// The open pipe behind a descriptor that this end can use.
    fn pipe_end(&self, fd: u64, writes: bool) -> Option<(&super::pipe::End, bool)> {
        let description = &self.descriptor(fd).ok()?.description;
        match &description.target {
            OpenTarget::Pipe(end) if end.writes() == writes => Some((end, description.status.get() & NONBLOCK != 0)),
            _ => None,
        }
    }
    /// How many of `left` bytes a write may move now: all of a write that
    /// must not be split, and part of a longer one. `None` is another file.
    pub fn sink(&self, fd: u64, left: u64) -> Option<Result<usize, i64>> {
        if let Ok(OpenTarget::Device(_)) = self.descriptor(fd).map(|d| &d.description.target) {
            return Some(if self.flags(fd).unwrap_or(0) & 3 == 0 { Err(-9) } else { Ok(left as usize) });
        }
        let (end, nonblocking) = self.pipe_end(fd, true)?;
        if left == 0 { return Some(Ok(0)); }
        if !end.connected() { return Some(Err(-32)); }
        let room = end.room();
        let whole = left <= super::pipe::ATOMIC as u64;
        Some(if room == 0 || whole && (room as u64) < left {
            Err(if nonblocking { -11 } else { WAITING })
        } else { Ok(room.min(usize::try_from(left).unwrap_or(usize::MAX))) })
    }
    pub fn discards(&self, fd: u64) -> bool {
        matches!(self.descriptor(fd).map(|d| &d.description.target), Ok(OpenTarget::Device(_)))
    }
    /// Append what `sink` admitted.
    pub fn fill(&self, fd: u64, bytes: &[u8]) {
        if let Some((end, _)) = self.pipe_end(fd, true) { end.append(bytes); }
    }
    /// The events of `poll` that hold now.
    pub fn events(&self, fd: u64, asked: u32) -> Result<u32, i64> {
        const IN: u32 = 1 | 0x40;
        const OUT: u32 = 4 | 0x100;
        Ok(match &self.descriptor(fd)?.description.target {
            OpenTarget::Stream(0) => return Err(UNAVAILABLE),
            OpenTarget::Stream(_) => asked & OUT,
            OpenTarget::Pipe(end) if end.writes() =>
                if !end.connected() { 8 | asked & OUT } else if end.room() >= super::pipe::ATOMIC { asked & OUT } else { 0 },
            OpenTarget::Pipe(end) =>
                (if end.queued() != 0 { asked & IN } else { 0 }) | if end.connected() { 0 } else { 0x10 },
            OpenTarget::Input { .. } | OpenTarget::Device(_) => asked & (IN | OUT),
        })
    }
    pub fn close(&mut self, fd: u64) -> i64 {
        if self.descriptor(fd).is_err() {
            return -9;
        }
        self.descriptors[fd as usize] = None;
        self.free_descriptors |= 1u64 << fd;
        0
    }
    pub fn duplicate(&mut self, fd: u64, minimum: u64, cloexec: bool) -> Result<i64, i64> {
        let descriptor = Descriptor {
            description: Rc::clone(&self.descriptor(fd)?.description),
            flags: u32::from(cloexec),
        };
        self.allocate(usize::try_from(minimum).map_err(|_| -22)?, descriptor)
    }
    pub fn duplicate_to(&mut self, fd: u64, new: u64, cloexec: bool) -> Result<i64, i64> {
        let descriptor = Descriptor {
            description: Rc::clone(&self.descriptor(fd)?.description),
            flags: u32::from(cloexec),
        };
        if new >= LIMIT as u64 {
            return Err(-9);
        }
        if new == fd {
            return Ok(new as i64);
        }
        let new = new as usize;
        self.descriptors[new] = Some(descriptor);
        self.free_descriptors &= !(1u64 << new);
        Ok(new as i64)
    }
    pub fn read(&self, fd: u64, count: usize) -> Result<Vec<u8>, i64> {
        if let Some((end, nonblocking)) = self.pipe_end(fd, false) {
            if count == 0 || end.queued() != 0 || !end.connected() { return Ok(end.peek(count)); }
            return Err(if nonblocking { -11 } else { WAITING });
        }
        if let OpenTarget::Pipe(_) = self.descriptor(fd)?.description.target { return Err(-9); }
        self.read_at(fd, count, self.descriptor(fd)?.description.offset.get())
    }
    pub fn read_at(&self, fd: u64, count: usize, offset: u64) -> Result<Vec<u8>, i64> {
        let description = &self.descriptor(fd)?.description;
        match &description.target {
            // A descriptor is not an input provider. Standalone stdin has no
            // transport, so even an empty read must not manufacture EOF.
            OpenTarget::Stream(0) => Err(UNAVAILABLE),
            OpenTarget::Stream(_) => Err(-9),
            OpenTarget::Pipe(_) => Err(-29),
            OpenTarget::Device(_) if description.status.get() & 3 == 1 => Err(-9),
            OpenTarget::Device(node) if node.metadata.device == ZERO => Ok(vec![0; count.min(MOST_ZEROS)]),
            OpenTarget::Device(_) => Ok(Vec::new()),
            OpenTarget::Input { node, .. } => {
                if node.metadata.mode & 0o170000 == 0o40000 {
                    return Err(-21);
                }
                if count == 0 {
                    return Ok(Vec::new());
                }
                let bytes = node.bytes.as_ref().ok_or(UNAVAILABLE)?;
                let start = usize::try_from(offset)
                    .unwrap_or(usize::MAX)
                    .min(bytes.len());
                let end = start.saturating_add(count).min(bytes.len());
                Ok(bytes[start..end].to_vec())
            }
        }
    }
    /// Whole records of a directory, and the position after them. Position
    /// 0 is the directory itself and 1 its parent.
    pub fn list(&self, fd: u64, size: usize) -> Result<(Vec<u8>, usize), i64> {
        let description = &self.descriptor(fd)?.description;
        let OpenTarget::Input { path, node } = &description.target else { return Err(-20) };
        if node.metadata.mode & 0o170000 != 0o40000 { return Err(-20); }
        if !node.complete { return Err(UNAVAILABLE); }
        let up = path.iter().rposition(|&b| b == b'/').map_or(1, |at| at.max(1));
        let parent = self.node(&path[..up.min(path.len())])?;
        let below = |key: &[u8]| {
            let name = key.strip_prefix(&path[..])?;
            let name = if path.len() == 1 { name } else { name.strip_prefix(b"/")? };
            (!name.is_empty() && !name.contains(&b'/')).then(|| name.to_vec())
        };
        let entries = [(b".".to_vec(), node.metadata), (b"..".to_vec(), parent.metadata)].into_iter()
            .chain(self.nodes.range(path.clone()..).filter_map(|(key, n)| Some((below(key)?, n.metadata))));
        let (mut out, mut read) = (Vec::new(), 0);
        for (i, (name, metadata)) in entries.enumerate().skip(description.offset.get() as usize) {
            let length = (19 + name.len() + 1).next_multiple_of(8);
            if out.len() + length > size {
                return if out.is_empty() { Err(-22) } else { Ok((out, read)) };
            }
            let start = out.len();
            out.extend_from_slice(&metadata.inode.to_le_bytes());
            out.extend_from_slice(&(i as u64 + 1).to_le_bytes());
            out.extend_from_slice(&(length as u16).to_le_bytes());
            out.push((metadata.mode >> 12) as u8);
            out.extend_from_slice(&name);
            out.resize(start + length, 0);
            read += 1;
        }
        Ok((out, read))
    }
    /// Borrow immutable declared content for a synchronous NULL-offset transfer.
    /// Descriptor aliases share this open description; another process does not.
    pub fn send_file(
        &self,
        output: u64,
        input: u64,
        count: u64,
        mut write: impl FnMut(u32, &[u8]) -> i64,
    ) -> Result<i64, i64> {
        let description = &self.descriptor(input)?.description;
        let node = match &description.target {
            OpenTarget::Input { node, .. } if node.metadata.mode & 0o170000 == 0o100000 => node,
            OpenTarget::Stream(1 | 2) => return Err(-9),
            OpenTarget::Pipe(end) => return Err(if end.writes() { -9 } else { -22 }),
            OpenTarget::Device(_) => return Err(-22),
            _ => return Err(UNAVAILABLE),
        };
        let bytes = node.bytes.as_deref().ok_or(UNAVAILABLE)?;
        let position = description.offset.get();
        // Linux checks the original signed byte range before limiting the
        // offer or looking up the output descriptor. These regular files do
        // not support unsigned offsets.
        if count > i64::MAX as u64 || position > i64::MAX as u64 - count {
            return Err(-22);
        }
        let count = count.min(0x7ffff000);
        let sink = self.sink(output, count);
        let stream = if sink.is_none() { self.output(output)? } else { 0 };
        let start = usize::try_from(position)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let length = count.min((bytes.len() - start) as u64) as usize;
        if length == 0 {
            return Ok(0);
        }
        if sink.is_some() {
            // A pipe takes what fits. Only a full one makes the call wait.
            let n = match self.sink(output, if self.discards(output) { length as u64 } else { u64::MAX }).unwrap() {
                Ok(room) => length.min(room),
                Err(e) => return Err(e),
            };
            self.fill(output, &bytes[start..start + n]);
            description.offset.set(position + n as u64);
            return Ok(n as i64);
        }
        let accepted = write(stream, &bytes[start..start + length]);
        if accepted < i32::MIN as i64
            || accepted > i32::MAX as i64
            || accepted >= 0 && accepted as u64 > length as u64
        {
            return Err(UNAVAILABLE);
        }
        if accepted > 0 {
            // A positive offer starts within this bounded content. Its accepted
            // prefix cannot exceed the immutable file's length or overflow.
            description.offset.set(position + accepted as u64);
        }
        Ok(accepted)
    }
    pub fn advance(&self, fd: u64, count: usize) {
        if let Some((end, _)) = self.pipe_end(fd, false) { return end.consume(count); }
        if let Ok(d) = self.descriptor(fd) {
            d.description
                .offset
                .set(d.description.offset.get().saturating_add(count as u64));
        }
    }
    pub fn output(&self, fd: u64) -> Result<u32, i64> {
        match self.descriptor(fd)?.description.target {
            OpenTarget::Stream(stream @ (1 | 2)) => Ok(stream),
            _ => Err(-9),
        }
    }
    pub fn flags(&self, fd: u64) -> Result<u32, i64> {
        Ok(self.descriptor(fd)?.description.status.get())
    }
    /// F_SETFL replaces only O_APPEND and O_NONBLOCK. Neither changes what
    /// a read-only file or a stream of this process does: a read finds all
    /// its input at once, and a stream may always answer EAGAIN. Signals,
    /// packets and unrecorded access times are not provided.
    pub fn set_flags(&self, fd: u64, flags: u32) -> Result<i64, i64> {
        const CHANGED: u32 = 0x400 | 0x800;
        const REFUSED: u32 = 0x2000 | 0x4000 | 0x40000;
        let status = &self.descriptor(fd)?.description.status;
        if flags & REFUSED != 0 { return Err(UNAVAILABLE); }
        status.set(status.get() & !CHANGED | flags & CHANGED);
        Ok(0)
    }
    /// What a read could return without waiting. A write leaves nothing
    /// behind in its stream, because the host takes the bytes at once.
    pub fn available(&self, fd: u64) -> Result<i32, i64> {
        let description = &self.descriptor(fd)?.description;
        match &description.target {
            OpenTarget::Stream(0) => Err(UNAVAILABLE),
            OpenTarget::Stream(_) => Ok(0),
            OpenTarget::Pipe(end) => Ok(end.queued() as i32),
            OpenTarget::Device(_) => Err(-25),
            OpenTarget::Input { node, .. } if node.metadata.mode & 0o170000 == 0o40000 => Err(-25),
            OpenTarget::Input { node, .. } =>
                Ok((node.metadata.size as i64).wrapping_sub(description.offset.get() as i64) as i32),
        }
    }
    /// The bytes behind a private mapping. They never change, so a copy
    /// taken now cannot be told from the page cache.
    pub fn mapped(&self, fd: u64) -> Result<&[u8], i64> {
        match &self.descriptor(fd)?.description.target {
            OpenTarget::Input { node, .. } if node.metadata.mode & 0o170000 == 0o100000 =>
                node.bytes.as_deref().ok_or(UNAVAILABLE),
            _ => Err(-19),
        }
    }
    pub fn pipe_size(&self, fd: u64) -> Result<i64, i64> {
        match self.descriptor(fd)?.description.target {
            OpenTarget::Stream(_) | OpenTarget::Pipe(_) => Ok(super::pipe::CAPACITY as i64),
            OpenTarget::Input { .. } | OpenTarget::Device(_) => Err(-9),
        }
    }
    pub fn descriptor_flags(&self, fd: u64) -> Result<u32, i64> {
        Ok(self.descriptor(fd)?.flags)
    }
    pub fn set_descriptor_flags(&mut self, fd: u64, flags: u32) -> Result<(), i64> {
        self.descriptor_mut(fd)?.flags = flags & 1;
        Ok(())
    }
    pub fn seek(&self, fd: u64, offset: i64, whence: u64) -> Result<i64, i64> {
        let description = &self.descriptor(fd)?.description;
        let node = match &description.target {
            OpenTarget::Input { node, .. } => node,
            OpenTarget::Device(_) => return Ok(0),
            _ => return Err(-29),
        };
        if node.metadata.mode & 0o170000 == 0o40000 {
            return Err(-22);
        }
        let base = match whence {
            0 => 0,
            1 => description.offset.get(),
            2 => node.metadata.size,
            _ => return Err(-22),
        };
        let value = (base as i128) + (offset as i128);
        if !(0..=i64::MAX as i128).contains(&value) {
            return Err(-22);
        }
        description.offset.set(value as u64);
        Ok(value as i64)
    }
    pub fn stat(&self, path: &[u8]) -> Result<Metadata, i64> {
        let path = self.canonical(path)?;
        Ok(self.node(&path)?.metadata)
    }
    pub fn stat_at(&self, fd: i32, path: &[u8]) -> Result<Metadata, i64> {
        let path = self.walk_at(fd, path)?.lookup_key(self)?;
        Ok(self.node(&path)?.metadata)
    }
    pub fn stat_fd(&self, fd: u64) -> Result<Metadata, i64> {
        Ok(match &self.descriptor(fd)?.description.target {
            OpenTarget::Input { node, .. } | OpenTarget::Device(node) => node.metadata,
            target => Metadata {
                inode: match target {
                    OpenTarget::Pipe(end) => end.inode(),
                    OpenTarget::Stream(stream) => 2 + *stream as u64,
                    _ => unreachable!(),
                },
                mode: 0o10600,
                size: 0,
                uid: 65534,
                gid: 65534,
                links: 1,
                device: 0,
            },
        })
    }
    /// AT_EMPTY_PATH names the already selected descriptor, or the current
    /// directory when the Linux descriptor argument is AT_FDCWD.
    pub fn stat_empty(&self, fd: i32) -> Result<Metadata, i64> {
        if fd == -100 {
            Ok(self.node(&self.cwd)?.metadata)
        } else {
            self.stat_fd(fd as u64)
        }
    }
    pub fn access_empty(&self, fd: i32, mode: u64) -> Result<(), i64> {
        let read_only = fd == -100
            || matches!(
                self.descriptor(fd as u64)?.description.target,
                OpenTarget::Input { .. }
            );
        Self::check_access(self.stat_empty(fd)?, mode, read_only)
    }
    fn check_access(metadata: Metadata, mode: u64, read_only: bool) -> Result<(), i64> {
        if mode & !7 != 0 {
            return Err(-22);
        }
        if read_only && mode & 2 != 0 {
            return Err(-30);
        }
        if (Self::permission_bits(metadata) & mode as u32) != mode as u32 {
            return Err(-13);
        }
        Ok(())
    }
    pub fn access(&self, path: &[u8], mode: u64) -> Result<(), i64> {
        let found = self.stat(path)?;
        Self::check_access(found, mode, found.mode & 0o170000 != 0o20000)
    }
    pub fn add(&mut self, path: &[u8], mode: u32, bytes: Vec<u8>) -> Result<(), i64> {
        if !matches!(mode & 0o170000, 0o100000 | 0o40000)
            || path.contains(&0)
            || mode & !0o177777 != 0
        {
            return Err(-22);
        }
        let path = self.canonical(path)?;
        let inode = self.next_inode;
        self.next_inode = self.next_inode.checked_add(1).ok_or(-28)?;
        let size = bytes.len() as u64;
        self.nodes_mut().insert(
            path,
            Rc::new(NamespaceNode {
                metadata: Metadata {
                    inode,
                    mode,
                    size,
                    uid: 65534,
                    gid: 65534,
                    links: 1,
                    device: 0,
                },
                bytes: (mode & 0o170000 == 0o100000).then_some(bytes),
                complete: true,
            }),
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../test/unit/system/linux/files.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../test/unit/system/linux/files/ownership.rs"]
mod ownership_tests;

#[cfg(test)]
#[path = "../../../test/unit/system/linux/files/descriptor_allocation.rs"]
mod descriptor_allocation_tests;

#[cfg(test)]
#[path = "../../../test/unit/system/linux/files/namespace_bounds.rs"]
mod namespace_bounds_tests;

#[cfg(test)]
#[path = "../../../test/unit/system/linux/files/file_transfer.rs"]
mod file_transfer_tests;

#[cfg(test)]
pub(crate) mod name_lookup_work {
    use std::cell::Cell;

    // A positive node lookup probes the namespace map once. Sample deltas,
    // never resets: concurrent test threads and nested samples stay independent.
    thread_local! { static LOOKUPS: Cell<u64> = const { Cell::new(0) }; }

    pub(super) fn record() {
        LOOKUPS.with(|n| n.set(n.get().wrapping_add(1)));
    }

    pub(crate) fn during<T>(call: impl FnOnce() -> T) -> (T, u64) {
        let start = LOOKUPS.with(Cell::get);
        let result = call();
        (result, LOOKUPS.with(Cell::get).wrapping_sub(start))
    }
}
