//! Read-only input namespace and process-owned descriptors. Open descriptions
//! share offsets across dup, but descriptors own their close-on-exec bit.
//! Replacing a granted pathname never changes an already open input snapshot.
use std::{cell::Cell, collections::BTreeMap, rc::Rc};
pub(crate) const LIMIT: usize = 64;
pub(crate) const UNAVAILABLE: i64 = i64::MIN;
/// The standalone grant bounds apply to complete canonical UTF-8 names, not
/// component prefixes, internal terminators, or metadata-only file sizes.
pub(crate) const MAX_INPUT_ENTRIES: usize = 13;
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
        if entries > MAX_INPUT_ENTRIES || names > 256 || bytes > 16384 {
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
struct Node {
    metadata: Metadata,
    bytes: Option<Vec<u8>>,
    complete: bool,
}
enum Source {
    Input { path: Vec<u8>, node: Rc<Node> },
    Stream(u32),
}
struct Open {
    source: Source,
    offset: Cell<u64>,
    status: u32,
}
#[derive(Clone)]
struct Descriptor {
    open: Rc<Open>,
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
pub(crate) struct FileSystem {
    nodes: BTreeMap<Vec<u8>, Rc<Node>>,
    descriptors: [Option<Descriptor>; LIMIT],
    free_descriptors: u64,
    cwd: Vec<u8>,
    next_inode: u64,
}
impl Default for FileSystem {
    fn default() -> Self {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            b"/".to_vec(),
            Rc::new(Node {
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
                open: Rc::new(Open {
                    source: Source::Stream(fd as u32),
                    offset: Cell::new(0),
                    status: u32::from(fd != 0),
                }),
                flags: 0,
            })
        });
        Self {
            nodes,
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
    fn node(&self, path: &[u8]) -> Result<&Rc<Node>, i64> {
        #[cfg(test)]
        name_lookup_work::record();
        self.nodes.get(path).ok_or_else(|| self.missing(path))
    }
    pub fn from_entries(entries: Vec<InputEntry>) -> Result<Self, i64> {
        let mut fs = Self::default();
        Rc::get_mut(fs.nodes.get_mut(b"/".as_slice()).unwrap())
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
        fs.nodes.insert(
            b"/dev/tty".to_vec(),
            Rc::new(Node {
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
            fs.declare(entry)?;
        }
        Ok(fs)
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
                .is_some_and(|b| b.len() > 16384 || b.len() as u64 != size)
            || mode & 0o170000 == 0o40000 && (size != 0 || bytes.is_some())
            || mode & 0o170000 != 0o40000 && complete
        {
            return Err(-22);
        }
        let at = path.iter().rposition(|&b| b == b'/').unwrap();
        let parent = self.nodes.get_mut(&path[..at.max(1)]).ok_or(-22)?;
        if parent.metadata.mode & 0o170000 != 0o40000 {
            return Err(-22);
        }
        if mode & 0o170000 == 0o40000 {
            let node = Rc::get_mut(parent).ok_or(-22)?;
            node.metadata.links = node.metadata.links.checked_add(1).ok_or(-28)?;
        }
        let inode = self.next_inode;
        self.next_inode = self.next_inode.checked_add(1).ok_or(-28)?;
        self.nodes.insert(
            path,
            Rc::new(Node {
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
        match &self.descriptor(fd as u64)?.open.source {
            Source::Input { path: base, node } if node.metadata.mode & 0o170000 == 0o40000 => {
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
        let Source::Input { path, node } = &self.descriptor(fd)?.open.source else {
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
        if flags & !ALLOWED != 0 {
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
        let descriptor = Descriptor {
            open: Rc::new(Open {
                source: Source::Input {
                    path,
                    node: Rc::clone(node),
                },
                offset: Cell::new(0),
                status: (flags & (3 | 0x800)) | 0x8000,
            }),
            flags: u32::from(flags & 0x80000 != 0),
        };
        self.allocate(0, descriptor)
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
            open: Rc::clone(&self.descriptor(fd)?.open),
            flags: u32::from(cloexec),
        };
        self.allocate(usize::try_from(minimum).map_err(|_| -22)?, descriptor)
    }
    pub fn duplicate_to(&mut self, fd: u64, new: u64, cloexec: bool) -> Result<i64, i64> {
        let descriptor = Descriptor {
            open: Rc::clone(&self.descriptor(fd)?.open),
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
        let open = &self.descriptor(fd)?.open;
        match &open.source {
            // A descriptor is not an input provider. Standalone stdin has no
            // transport, so even an empty read must not manufacture EOF.
            Source::Stream(0) => Err(UNAVAILABLE),
            Source::Stream(_) => Err(-9),
            Source::Input { node, .. } => {
                if node.metadata.mode & 0o170000 == 0o40000 {
                    return Err(-21);
                }
                if count == 0 {
                    return Ok(Vec::new());
                }
                let bytes = node.bytes.as_ref().ok_or(UNAVAILABLE)?;
                let start = usize::try_from(open.offset.get())
                    .unwrap_or(usize::MAX)
                    .min(bytes.len());
                let end = start.saturating_add(count).min(bytes.len());
                Ok(bytes[start..end].to_vec())
            }
        }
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
        let open = &self.descriptor(input)?.open;
        let node = match &open.source {
            Source::Input { node, .. } if node.metadata.mode & 0o170000 == 0o100000 => node,
            Source::Stream(1 | 2) => return Err(-9),
            _ => return Err(UNAVAILABLE),
        };
        let bytes = node.bytes.as_deref().ok_or(UNAVAILABLE)?;
        let position = open.offset.get();
        // Linux checks the original signed byte range before limiting the
        // offer or looking up the output descriptor. These regular files do
        // not support unsigned offsets.
        if count > i64::MAX as u64 || position > i64::MAX as u64 - count {
            return Err(-22);
        }
        let count = count.min(0x7ffff000);
        let stream = self.output(output)?;
        let start = usize::try_from(position)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let length = count.min((bytes.len() - start) as u64) as usize;
        if length == 0 {
            return Ok(0);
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
            open.offset.set(position + accepted as u64);
        }
        Ok(accepted)
    }
    pub fn advance(&self, fd: u64, count: usize) {
        if let Ok(d) = self.descriptor(fd) {
            d.open
                .offset
                .set(d.open.offset.get().saturating_add(count as u64));
        }
    }
    pub fn output(&self, fd: u64) -> Result<u32, i64> {
        match self.descriptor(fd)?.open.source {
            Source::Stream(stream @ (1 | 2)) => Ok(stream),
            _ => Err(-9),
        }
    }
    pub fn flags(&self, fd: u64) -> Result<u32, i64> {
        Ok(self.descriptor(fd)?.open.status)
    }
    pub fn descriptor_flags(&self, fd: u64) -> Result<u32, i64> {
        Ok(self.descriptor(fd)?.flags)
    }
    pub fn set_descriptor_flags(&mut self, fd: u64, flags: u32) -> Result<(), i64> {
        self.descriptor_mut(fd)?.flags = flags & 1;
        Ok(())
    }
    pub fn seek(&self, fd: u64, offset: i64, whence: u64) -> Result<i64, i64> {
        let open = &self.descriptor(fd)?.open;
        let Source::Input { node, .. } = &open.source else {
            return Err(-29);
        };
        if node.metadata.mode & 0o170000 == 0o40000 {
            return Err(-22);
        }
        let base = match whence {
            0 => 0,
            1 => open.offset.get(),
            2 => node.metadata.size,
            _ => return Err(-22),
        };
        let value = (base as i128) + (offset as i128);
        if !(0..=i64::MAX as i128).contains(&value) {
            return Err(-22);
        }
        open.offset.set(value as u64);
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
        Ok(match &self.descriptor(fd)?.open.source {
            Source::Input { node, .. } => node.metadata,
            Source::Stream(stream) => Metadata {
                inode: 2 + *stream as u64,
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
                self.descriptor(fd as u64)?.open.source,
                Source::Input { .. }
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
        Self::check_access(self.stat(path)?, mode, true)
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
        self.nodes.insert(
            path,
            Rc::new(Node {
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
mod tests {
    use super::*;
    #[test]
    fn headless_terminal_open_returns_enxio_without_a_descriptor() {
        let mut fs = FileSystem::from_entries(Vec::new()).unwrap();
        let before = fs.free_descriptors;
        for flags in [0, 1, 2, 0x8802] {
            assert_eq!(fs.open(b"/dev/tty", flags), Err(-6));
            assert_eq!(fs.free_descriptors, before);
        }
        assert_eq!(fs.open(b"/dev/tty", 0x10000), Err(-20));
        assert_eq!(fs.free_descriptors, before);
        assert_eq!(fs.stat(b"/dev/tty").unwrap().device, 0x500);
        assert_eq!(fs.open(b"/dev/absent", 0), Err(UNAVAILABLE));
    }
    #[test]
    fn descriptor_and_status_flags_are_distinct() {
        let mut fs = FileSystem::default();
        fs.add(b"/data", 0o100644, b"data".to_vec()).unwrap();
        let fd = fs.open(b"/data", 0x80000 | 0x800).unwrap() as u64;
        assert_eq!(fs.descriptor_flags(fd), Ok(1));
        assert_eq!(fs.flags(fd), Ok(0x8800));
        assert_eq!(fs.close(fd), 0);
        assert_eq!(fs.descriptor_flags(fd), Err(-9));
        assert_eq!(fs.flags(fd), Err(-9));
        assert_eq!(fs.open(b"/data", 0x4000), Err(-22));
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;
    #[test]
    fn unbound_input_refuses_but_a_declared_file_can_replace_its_slot() {
        let mut fs = FileSystem::default();
        let alias = fs.duplicate(0, 7, false).unwrap() as u64;
        for count in [0, 1, 16] {
            assert_eq!(fs.read(0, count), Err(UNAVAILABLE));
            assert_eq!(fs.read(alias, count), Err(UNAVAILABLE));
        }
        fs.add(b"/data", 0o100644, b"abc".to_vec()).unwrap();
        let input = fs.open(b"/data", 0).unwrap() as u64;
        assert_eq!(fs.duplicate_to(input, 0, false), Ok(0));
        assert_eq!(fs.read(0, 0), Ok(Vec::new()));
        assert_eq!(fs.read(0, 2), Ok(b"ab".to_vec()));
        fs.advance(0, 2);
        assert_eq!(fs.read(input, 9), Ok(b"c".to_vec()));
        fs.advance(input, 1);
        assert_eq!(fs.read(0, 1), Ok(Vec::new()));
        assert_eq!(fs.read(alias, 0), Err(UNAVAILABLE));
        assert_eq!(fs.close(alias), 0);
        assert_eq!(fs.read(alias, 0), Err(-9));
    }
    #[test]
    fn duplicate_shares_offset_not_descriptor_flags_or_path_replacement() {
        let mut fs = FileSystem::default();
        fs.add(b"/data", 0o100644, b"abcdef".to_vec()).unwrap();
        let a = fs.open(b"/data", 0x80000).unwrap() as u64;
        let b = fs.duplicate(a, 0, false).unwrap() as u64;
        assert_eq!(fs.descriptor_flags(a), Ok(1));
        assert_eq!(fs.descriptor_flags(b), Ok(0));
        assert_eq!(fs.read(a, 2).unwrap(), b"ab");
        fs.advance(a, 2);
        assert_eq!(fs.read(b, 2).unwrap(), b"cd");
        fs.add(b"/data", 0o100644, b"new".to_vec()).unwrap();
        assert_eq!(fs.read(b, 4).unwrap(), b"cdef");
        assert_eq!(fs.seek(b, 100, 0), Ok(100));
        assert_eq!(fs.read(a, 8).unwrap(), b"");
        assert_eq!(fs.close(a), 0);
        assert_eq!(fs.close(b), 0);
        assert_eq!(fs.close(0), 0);
        assert_eq!(fs.open(b"/data", 0), Ok(0));
    }
}

#[cfg(test)]
mod descriptor_allocation_tests {
    use super::*;
    #[test]
    fn bitmap_matches_lowest_free_slot_after_interleaved_holes_and_overwrites() {
        let mut fs = FileSystem::default();
        let mut occupied = [false; LIMIT];
        occupied[..3].fill(true);
        let mut seed = 7u32;
        for _ in 0..10000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let slot = (seed as usize >> 8) % LIMIT;
            match seed % 3 {
                0 => {
                    assert_eq!(fs.close(slot as u64), if occupied[slot] { 0 } else { -9 });
                    occupied[slot] = false;
                }
                1 if occupied[1] => {
                    let expected = (slot..LIMIT).find(|&i| !occupied[i]);
                    assert_eq!(
                        fs.duplicate(1, slot as u64, false),
                        expected.map(|n| n as i64).ok_or(-24)
                    );
                    if let Some(next) = expected {
                        occupied[next] = true;
                    }
                }
                _ if occupied[2] => {
                    assert_eq!(fs.duplicate_to(2, slot as u64, false), Ok(slot as i64));
                    occupied[slot] = true;
                }
                _ => {}
            }
            for (i, &used) in occupied.iter().enumerate() {
                assert_eq!(fs.descriptors[i].is_some(), used);
                assert_eq!(fs.free_descriptors & (1u64 << i) == 0, used);
            }
        }
    }
}

#[cfg(test)]
mod namespace_bounds_tests {
    use super::*;
    #[test]
    fn aggregate_limits_count_exact_names_and_content_transactionally() {
        let mut budget = NamespaceSize::default();
        assert_eq!(budget.names, 13);
        assert_eq!(budget.include(243, 16384), Ok(()));
        assert_eq!(
            (budget.entries, budget.names, budget.content),
            (1, 256, 16384)
        );
        assert_eq!(budget.include(1, 0), Err(-22));
        assert_eq!(budget.include(0, 1), Err(-22));
        assert_eq!(budget.include(usize::MAX, 0), Err(-22));
        assert_eq!(
            (budget.entries, budget.names, budget.content),
            (1, 256, 16384)
        );
        let mut count = NamespaceSize::default();
        for _ in 0..13 {
            assert_eq!(count.include(2, 0), Ok(()));
        }
        assert_eq!(count.include(2, 0), Err(-22));
    }
    #[test]
    fn metadata_only_open_does_not_consume_a_descriptor() {
        let file = InputEntry {
            path: b"/meta".to_vec(),
            mode: 0o100444,
            uid: 65534,
            gid: 65534,
            size: 0,
            bytes: None,
            complete: false,
        };
        let mut fs = FileSystem::from_entries(vec![file.clone()]).unwrap();
        let before = fs.free_descriptors;
        assert_eq!(fs.stat(b"/meta").unwrap().size, 0);
        assert_eq!(fs.open(b"/meta", 0), Err(UNAVAILABLE));
        assert_eq!(fs.free_descriptors, before);
        let mut empty = FileSystem::from_entries(vec![InputEntry {
            bytes: Some(Vec::new()),
            ..file
        }])
        .unwrap();
        assert_eq!(empty.open(b"/meta", 0), Ok(3));
        assert_eq!(empty.read(3, 1), Ok(Vec::new()));
    }
}

#[cfg(test)]
mod file_transfer_tests {
    use super::*;
    #[test]
    fn original_signed_range_precedes_output_validation_and_offer_clamping() {
        let mut fs = FileSystem::from_entries(vec![InputEntry {
            path: b"/data".to_vec(),
            mode: 0o100644,
            uid: 65534,
            gid: 65534,
            size: 6,
            bytes: Some(b"abcdef".to_vec()),
            complete: false,
        }])
        .unwrap();
        let input = fs.open(b"/data", 0).unwrap() as u64;
        let max = i64::MAX as u64;
        for (position, count, output, expected) in [
            (0, max, 1, Ok(6)),
            (1, max - 1, 1, Ok(5)),
            (1, max, 1, Err(-22)),
            (0, 1 << 63, 1, Err(-22)),
            (0, u64::MAX, 1, Err(-22)),
            (0, 1 << 63, 63, Err(-22)),
            (1, max, 63, Err(-22)),
            (0, 1, 63, Err(-9)),
            (6, 0, 63, Err(-9)),
            (6, max - 6, 1, Ok(0)),
            (6, max - 5, 1, Err(-22)),
            (0, max, input, Err(-9)),
            (0, 1 << 63, input, Err(-22)),
        ] {
            assert_eq!(fs.seek(input, position, 0), Ok(position));
            let mut offers = 0;
            let actual = fs.send_file(output, input, count, |stream, bytes| {
                offers += 1;
                assert_eq!(stream, 1);
                assert_eq!(bytes, &b"abcdef"[position as usize..]);
                bytes.len() as i64
            });
            assert_eq!(actual, expected, "position={position} count={count}");
            let committed = expected.unwrap_or(0);
            assert_eq!(offers, usize::from(committed > 0));
            assert_eq!(fs.seek(input, 0, 1), Ok(position + committed));
        }
        for input in [1, 63] {
            assert_eq!(
                fs.send_file(63, input, u64::MAX, |_, _| panic!("invalid input")),
                Err(-9)
            );
        }
    }
    #[test]
    fn accepted_prefix_alone_advances_shared_input_position() {
        let entry = InputEntry {
            path: b"/data".to_vec(),
            mode: 0o100644,
            uid: 65534,
            gid: 65534,
            size: 6,
            bytes: Some(b"abcdef".to_vec()),
            complete: false,
        };
        let mut fs = FileSystem::from_entries(vec![entry.clone()]).unwrap();
        let input = fs.open(b"/data", 0x80000).unwrap() as u64;
        let alias = fs.duplicate(input, 7, false).unwrap() as u64;
        assert_eq!(fs.duplicate_to(1, 9, false), Ok(9));
        assert_eq!(
            fs.send_file(9, input, 4, |stream, bytes| {
                assert_eq!(stream, 1);
                assert_eq!(bytes, b"abcd");
                2
            }),
            Ok(2)
        );
        assert_eq!(fs.seek(alias, 0, 1), Ok(2));
        for result in [i32::MIN as i64, -4096, -11, 0] {
            assert_eq!(
                fs.send_file(1, alias, 1 << 24, |_, bytes| {
                    assert_eq!(bytes, b"cdef");
                    result
                }),
                Ok(result)
            );
            assert_eq!(fs.seek(input, 0, 1), Ok(2));
        }
        assert_eq!(
            fs.send_file(2, alias, 3, |stream, bytes| {
                assert_eq!(stream, 2);
                assert_eq!(bytes, b"cde");
                3
            }),
            Ok(3)
        );
        assert_eq!(
            fs.send_file(1, input, 1 << 24, |_, bytes| {
                assert_eq!(bytes, b"f");
                1
            }),
            Ok(1)
        );
        assert_eq!(
            fs.send_file(1, input, 1, |_, _| panic!("EOF must not offer output")),
            Ok(0)
        );
        assert_eq!(fs.seek(input, 0, 0), Ok(0));
        assert_eq!(
            fs.send_file(1, input, 0, |_, _| panic!(
                "zero count must not offer output"
            )),
            Ok(0)
        );
        assert_eq!(fs.seek(alias, 0, 1), Ok(0));
        assert_eq!(fs.descriptor_flags(input), Ok(1));
        assert_eq!(fs.descriptor_flags(alias), Ok(0));
        assert_eq!(
            fs.send_file(input, alias, 1, |_, _| panic!("readonly output")),
            Err(-9)
        );
        assert_eq!(fs.close(input), 0);
        assert_eq!(
            fs.send_file(1, input, 1, |_, _| panic!("closed input")),
            Err(-9)
        );
        let mut independent = FileSystem::from_entries(vec![entry]).unwrap();
        let fresh = independent.open(b"/data", 0).unwrap() as u64;
        assert_eq!(
            independent.send_file(1, fresh, 2, |_, bytes| {
                assert_eq!(bytes, b"ab");
                2
            }),
            Ok(2)
        );
        assert_eq!(fs.seek(alias, 0, 1), Ok(0));
    }
}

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
