//! The userspace Linux contract owns syscall state. CPU execution remains
//! independent of host services; the only host operation here transports bytes.
use crate::{mem::index::SpanIndex, arch::x86::Cpu, mem::Memory, exec::Io};
pub(crate) const USER_END: u64 = (1u64 << 47) - 4096;
#[derive(Debug)]
pub(crate) enum SyscallOutcome {
    Value(i64),
    Exit(u8),
    Unsupported,
    /// Ask again. The process waits for time to pass or for another process.
    Again,
    /// The call is about processes. Their owner makes it.
    Processes,
    /// The processor already stands where the call leaves it.
    Resumed,
    /// The same, for a process that waits in a call.
    Yielded,
}
/// The program break and where the next mapping goes. They belong to a
/// memory, which a child of `vfork` borrows from its parent.
#[derive(Default)]
pub(crate) struct Space {
    heap_base: u64,
    heap_end: u64,
    heap_region: Option<crate::mem::AnonymousRegion>,
    mmap_next: u64,
    /// Some mapping has to stay common to this process and its children.
    pub(crate) shared: bool,
}
impl Space {
    fn new(heap_base: u64) -> Self {
        Self { heap_base, heap_end: heap_base, heap_region: None, mmap_next: 0x70000000, shared: false }
    }
    pub(crate) fn fork(&self, memory: &Memory) -> Self {
        Self { heap_region: self.heap_region.as_ref().map(|r| memory.fork_region(r)), ..*self }
    }
}
#[derive(Default)]
pub(crate) struct LinuxProcessState {
    pub(crate) pid: i32,
    pub(crate) parent: i32,
    pub(crate) group: i32,
    pub(crate) session: i32,
    /// What its parent receives when it ends.
    pub(crate) exit_signal: u32,
    /// The child of `vfork` that runs in this process's memory.
    pub(crate) borrower: i32,
    /// The program it runs.
    pub(crate) program: usize,
    /// It has to make its last call again.
    pub(crate) waits: bool,
    umask: u32,
    /// The end of the sleep in progress, on the clock it uses.
    wake: Option<(i64, u32)>,
    pub(super) alarm: Option<(i64, u32)>,
    /// Bytes that the write in progress has already moved.
    sent: u64,
    pub(crate) tid_address: u64,
    pub(crate) files: crate::system::linux::files::FileSystem,
    pub(crate) space: Space,
    pub(super) signal_mask: u64,
    /// The mask to restore after a wait with another one.
    pub(super) saved_mask: Option<u64>,
    pub(super) pending: u64,
    pub(super) causes: Vec<(u32, super::signals::Cause)>,
    pub(super) signal_actions: Vec<[u64; 4]>,
    /// Base, flags and size, as sigaltstack keeps them. Size 0 means none.
    pub(super) signal_stack: (u64, u32, u64),
    undumpable: bool,
}
/// The most one read or write moves, whatever the caller asks for.
const MAX_RW_COUNT: u64 = (i32::MAX as u64) & !(crate::mem::PAGE as u64 - 1);
/// Flags an action keeps (UAPI_SA_FLAGS), and every signal but KILL and STOP.
const ACTION_FLAGS: u64 = 0xdc00_0807;
const BLOCKABLE: u64 = !(1 << 8 | 1 << 18);

impl LinuxProcessState {
    pub fn new(heap_base: u64) -> Self {
        Self {
            pid: 1,
            group: 1,
            session: 1,
            space: Space::new(heap_base),
            signal_actions: vec![[0; 4]; 65],
            umask: 0o22,
            ..Self::default()
        }
    }
    /// A child as `fork` leaves it, still without a memory of its own.
    pub(crate) fn fork(&self, pid: i32) -> Self {
        Self {
            pid,
            parent: self.pid,
            group: self.group,
            session: self.session,
            umask: self.umask,
            files: self.files.clone(),
            signal_mask: self.signal_mask,
            signal_actions: self.signal_actions.clone(),
            signal_stack: self.signal_stack,
            undumpable: self.undumpable,
            ..Self::default()
        }
    }
    /// What a new program does not inherit.
    pub(crate) fn execute(&mut self, program: usize, heap_base: u64) {
        self.program = program;
        self.space = Space::new(heap_base);
        self.files.close_on_exec();
        for action in &mut self.signal_actions { *action = [u64::from(action[0] == 1), 0, 0, 0]; }
        self.signal_stack = (0, 0, 0);
        self.undumpable = false;
        self.tid_address = 0;
    }
    pub(crate) fn blocks(&self, signal: u32) -> bool { self.signal_mask & 1 << (signal - 1) != 0 }
    /// A signal ends the wait of this call. A write that moved something
    /// answers how much; a sleep tells what is left of it.
    pub(crate) fn interrupt(&mut self, cpu: &Cpu, memory: &mut Memory, index: &mut SpanIndex, io: &mut impl Io) -> i64 {
        let r = &cpu.registers;
        if let Some(wake) = self.wake.take() {
            let (clock, left) = match r[0] as u32 { 35 => (1, r[6]), 230 if r[6] & 1 == 0 => (r[7] as u32, r[10]), _ => (1, 0) };
            if left != 0 && let Some(now) = io.clock(clock.min(1)) {
                let ns = ((wake.0 - now.seconds) * 1_000_000_000 + i64::from(wake.1) - i64::from(now.nanoseconds)).max(0);
                let mut bytes = [0; 16];
                bytes[..8].copy_from_slice(&(ns / 1_000_000_000).to_le_bytes());
                bytes[8..].copy_from_slice(&(ns % 1_000_000_000).to_le_bytes());
                if memory.copy_to_user(left, &bytes, index).is_err() { return -14; }
            }
        }
        std::mem::take(&mut self.sent) as i64
    }
    pub fn grant(&mut self, path: &[u8], mode: u32, bytes: Vec<u8>) -> Result<(), i64> {
        self.files.add(path, mode, bytes)
    }
    fn path(memory: &Memory, address: u64) -> Result<Vec<u8>, i64> {
        memory.pathname(address)
    }
    pub fn namespace(&mut self, entries: Vec<crate::system::linux::files::InputEntry>) -> Result<(), i64> {
        self.files = crate::system::linux::files::FileSystem::from_entries(entries)?;
        Ok(())
    }
    pub fn syscall(
        &mut self,
        cpu: &mut Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
        io: &mut impl Io,
    ) -> SyscallOutcome {
        match self.call(cpu, memory, index, io) {
            SyscallOutcome::Value(crate::system::linux::files::UNAVAILABLE) => SyscallOutcome::Unsupported,
            SyscallOutcome::Value(crate::system::linux::files::WAITING) => SyscallOutcome::Again,
            other => other,
        }
    }
    #[inline(never)]
    fn call(
        &mut self,
        cpu: &mut Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
        io: &mut impl Io,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;
        let a = cpu.registers[7];
        let b = cpu.registers[6];
        let c = cpu.registers[2];
        // Linux's x86-64 entry selects a signed-32-bit syscall number. Widths
        // of arguments belong to each service; pointers/counts remain u64.
        let number = cpu.registers[0] as u32;
        let fd = a as u32 as u64;
        match number {
            60 | 231 => Exit(a as u8),
            1 => {
                let stream = match self.files.output(fd) {
                    Ok(stream) => stream,
                    Err(e) => return self.write_pipe(fd, &[(b, c.min(MAX_RW_COUNT))], memory).unwrap_or(Value(e)),
                };
                if b >= USER_END || c > USER_END - b {
                    return Value(-14);
                }
                // Linux caps a transfer and offers the pages before a fault.
                let sent = if c > MAX_RW_COUNT { None } else {
                    output_bytes(memory, io, stream, b, c as usize).ok()
                };
                let Some(value) = sent else {
                    return Self::offer(stream, vec![(b, c.min(MAX_RW_COUNT))], memory, io);
                };
                if value < i32::MIN as i64
                    || value > i32::MAX as i64
                    || value >= 0 && value as u64 > c
                {
                    Unsupported
                } else {
                    Value(value)
                }
            }
            _ => self.call_other(number, cpu, memory, index, io),
        }
    }

    /// The answer of a call that reads no argument and changes nothing,
    /// while the first process is the only one: its ids and its user's.
    pub(crate) fn constant(number: u32) -> Option<i64> {
        match number {
            39 | 111 | 186 => Some(1),
            110 => Some(0),
            102 | 104 | 107 | 108 => Some(65534),
            _ => None,
        }
    }

    // The ordinary first write must not make a lazy Wasm compiler compile
    // every supported syscall. Each other domain remains an ordinary route
    // with precisely its original argument widths and commit/error order.
    #[cold]
    #[inline(never)]
    fn call_other(
        &mut self,
        number: u32,
        cpu: &mut Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
        io: &mut impl Io,
    ) -> SyscallOutcome {
        match number {
            7 => self.sys_poll(cpu, memory, index, io),
            22 | 293 => self.sys_pipe(number, cpu, memory, index),
            15 | 24 | 56..=59 | 61 | 62 | 109 | 112 | 121 | 124 | 200 | 234 | 247 | 318 => SyscallOutcome::Processes,
            // Linux before clone3 answers like this, and libraries then use clone.
            435 => SyscallOutcome::Value(-38),
            34 | 37 | 130 => self.sys_await(number, cpu, memory, io),
            20 => self.sys_writev(
                cpu.registers[7] as u32 as u64,
                cpu.registers[6],
                cpu.registers[2] as u32,
                memory,
                io,
            ),
            0 | 2 | 3 | 4 | 5 | 6 | 8 | 16 | 17 | 19 | 21 | 32 | 33 | 40 | 72 | 79 | 80 | 81 | 89
            | 137 | 138 | 217 | 257 | 262 | 267 | 269 | 292 | 439 => self.sys_fs(number, cpu, memory, index, io),
            9..=12 | 25 => self.sys_mm(number, cpu, memory, index),
            13 | 14 | 127 | 131 => self.sys_signal(number, cpu, memory, index),
            35 | 230 => self.sys_sleep(number, cpu, memory, io),
            96 | 100 | 201 | 228 | 229 => self.sys_time(number, cpu, memory, index, io),
            39 | 63 | 95 | 97 | 98 | 102 | 104 | 107 | 108 | 110 | 111 | 115 | 118 | 120 | 41 | 157 | 158 | 186 | 202 | 204 | 218 | 273 | 302 | 334 => self.sys_process(number, cpu, memory, index),
            _ => SyscallOutcome::Unsupported,
        }
    }

    #[inline(never)]
    fn sys_writev(
        &mut self,
        fd: u64,
        iov: u64,
        count: u32,
        memory: &Memory,
        io: &mut impl Io,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;

        let stream = match self.files.output(fd) {
            Ok(stream) => Some(stream),
            Err(e) => match self.files.sink(fd, 0) {
                Some(Ok(_)) => None,
                Some(Err(e)) => return Value(e),
                None => return Value(e),
            },
        };
        if count == 0 {
            return Value(0);
        }
        if count > 1024 {
            return Value(-22);
        }
        if iov > USER_END - u64::from(count) * 16 {
            return Value(-14);
        }

        // Snapshot both words before offering any data. A negative ssize_t
        // fails during import, before the base checks on the imported array.
        let mut vectors = Vec::with_capacity(count as usize);
        for i in 0..count {
            let Ok(pair) = memory.read_vector(iov + u64::from(i) * 16) else {
                return Value(-14);
            };
            let address = u64::from_le_bytes(pair[..8].try_into().unwrap());
            let length = u64::from_le_bytes(pair[8..].try_into().unwrap());
            if length > i64::MAX as u64 {
                return Value(-22);
            }
            vectors.push((address, length));
        }
        let mut total = 0;
        for (address, length) in &mut vectors {
            // Linux caps a single buffer before checking its address. For
            // multiple buffers check each original range, including empty ones.
            if count == 1 {
                *length = (*length).min(MAX_RW_COUNT);
            }
            if *address > USER_END || *length > USER_END - *address {
                return Value(-14);
            }
            *length = (*length).min(MAX_RW_COUNT - total);
            total += *length;
        }

        let Some(stream) = stream else { return self.write_pipe(fd, &vectors, memory).unwrap() };
        Self::offer(stream, vectors, memory, io)
    }

    /// Write to a pipe or `/dev/null` or `/dev/zero`. A call that has to wait starts again
    /// behind the bytes it has moved. `None` is any other file.
    #[cold]
    #[inline(never)]
    fn write_pipe(&mut self, fd: u64, vectors: &[(u64, u64)], memory: &Memory) -> Option<SyscallOutcome> {
        use SyscallOutcome::*;
        let total: u64 = vectors.iter().map(|v| v.1).sum();
        loop {
            let left = total - self.sent;
            // Only the first attempt can be a write that is not split.
            let asked = if self.sent == 0 { left } else { left.max(super::pipe::ATOMIC as u64 + 1) };
            let n = match self.files.sink(fd, asked)? {
                Ok(n) => (n as u64).min(left),
                Err(super::files::WAITING) => return Some(Again),
                Err(e) => {
                    let sent = std::mem::take(&mut self.sent);
                    if e == -32 { self.send(super::signals::PIPE, super::signals::Cause::from(0, self.pid, 0)); }
                    return Some(Value(if sent != 0 { sent as i64 } else { e }));
                }
            };
            if self.files.discards(fd) || left == 0 {
                self.sent = 0;
                return Some(Value(total as i64));
            }
            let (mut skip, mut need, mut fault) = (self.sent, n, false);
            let mut bytes = Vec::with_capacity(n as usize);
            for &(address, length) in vectors {
                let from = skip.min(length);
                skip -= from;
                let part = (length - from).min(need);
                if part == 0 { continue; }
                let readable = memory.prefix(address + from, part as usize, crate::mem::READ);
                bytes.extend_from_slice(&memory.bytes(address + from, readable).unwrap_or_default());
                need -= part;
                if (readable as u64) < part { fault = true; break; }
            }
            self.files.fill(fd, &bytes);
            self.sent += bytes.len() as u64;
            if fault || self.sent == total {
                let sent = std::mem::take(&mut self.sent);
                return Some(Value(if sent == 0 { -14 } else { sent as i64 }));
            }
        }
    }

    #[inline(never)]
    fn sys_pipe(&mut self, number: u32, cpu: &Cpu, memory: &mut Memory, index: &mut SpanIndex) -> SyscallOutcome {
        use SyscallOutcome::*;
        let flags = if number == 22 { 0 } else { cpu.registers[6] as u32 };
        let [read, write] = match self.files.pipe(flags) { Ok(pair) => pair, Err(e) => return Value(e) };
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&(read as u32).to_le_bytes());
        bytes[4..].copy_from_slice(&(write as u32).to_le_bytes());
        if memory.copy_to_user(cpu.registers[7], &bytes, index).is_ok() { return Value(0); }
        self.files.close(read as u64);
        self.files.close(write as u64);
        Value(-14)
    }

    /// `poll`: what each descriptor is ready for, or a wait for it.
    #[inline(never)]
    fn sys_poll(&mut self, cpu: &Cpu, memory: &mut Memory, index: &mut SpanIndex, io: &mut impl Io) -> SyscallOutcome {
        use SyscallOutcome::*;
        let [list, count, timeout] = [7, 6, 2].map(|r| cpu.registers[r]);
        let (count, timeout) = (count as u32, timeout as i32);
        if count as usize > super::files::LIMIT { return Value(-22); }
        let mut ready = 0;
        for at in (0..u64::from(count)).map(|i| list.wrapping_add(i * 8)) {
            let Ok(entry) = memory.block::<8>(at) else { return Value(-14) };
            let fd = i32::from_le_bytes(entry[..4].try_into().unwrap());
            let asked = u32::from(u16::from_le_bytes([entry[4], entry[5]]));
            let events = if fd < 0 { 0 } else {
                match self.files.events(fd as u64, asked) { Ok(events) => events, Err(-9) => 0x20, Err(e) => return Value(e) }
            };
            ready += i64::from(events != 0);
            if memory.copy_to_user(at.wrapping_add(6), &(events as u16).to_le_bytes(), index).is_err() { return Value(-14); }
        }
        if ready == 0 && timeout != 0 {
            if timeout < 0 { return Again; }
            let Some(now) = io.clock(1) else { return Unsupported };
            let wake = *self.wake.get_or_insert_with(|| later(now, i64::from(timeout) * 1_000_000));
            if (now.seconds, now.nanoseconds) < wake { return Again; }
        }
        self.wake = None;
        Value(ready)
    }

    /// `pause`, `alarm` and `rt_sigsuspend`.
    #[inline(never)]
    fn sys_await(&mut self, number: u32, cpu: &Cpu, memory: &Memory, io: &mut impl Io) -> SyscallOutcome {
        use SyscallOutcome::*;
        let [a, b] = [7, 6].map(|r| cpu.registers[r]);
        match number {
            34 => Again,
            37 => {
                let Some(now) = io.clock(1) else { return Unsupported };
                let left = self.alarm.take().map_or(0, |(s, ns)| {
                    ((s - now.seconds) * 1000 + (i64::from(ns) - i64::from(now.nanoseconds)) / 1_000_000 + 500).max(1000) / 1000
                });
                if a as u32 != 0 { self.alarm = Some(later(now, i64::from(a as u32) * 1_000_000_000)); }
                Value(left)
            }
            _ => {
                if b != 8 { return Value(-22); }
                let Ok(mask) = memory.read(a, 8) else { return Value(-14) };
                if self.saved_mask.is_none() {
                    self.saved_mask = Some(self.signal_mask);
                    self.signal_mask = mask & BLOCKABLE;
                }
                Again
            }
        }
    }

    /// Offer checked ranges to a pipe, which accepts one page at a time.
    #[cold]
    #[inline(never)]
    fn offer(stream: u32, vectors: Vec<(u64, u64)>, memory: &Memory, io: &mut impl Io) -> SyscallOutcome {
        use crate::mem::PAGE;
        use SyscallOutcome::*;
        let total: u64 = vectors.iter().map(|v| v.1).sum();
        let mut sent = 0usize;
        let mut chunk = Vec::with_capacity(PAGE.min(total as usize));
        for (mut address, length) in vectors {
            let mut left = length as usize;
            while left != 0 {
                let n = left.min(PAGE - chunk.len());
                // Never give the raw host a pointer into a guest frame.
                // A fault discards only the unoffered partial pipe chunk.
                match memory.output_slice(address, n) {
                    Ok(Some(bytes)) => chunk.extend_from_slice(bytes),
                    Ok(None) => match memory.bytes(address, n) {
                        Ok(bytes) => chunk.extend_from_slice(&bytes),
                        Err(_) => return Value(if sent == 0 { -14 } else { sent as i64 }),
                    },
                    Err(_) => return Value(if sent == 0 { -14 } else { sent as i64 }),
                }
                left -= n;
                address += n as u64;
                if chunk.len() == PAGE || sent + chunk.len() == total as usize {
                    let reply = io.write(stream, &chunk);
                    if reply < i32::MIN as i64 || reply > chunk.len() as i64 {
                        return Unsupported;
                    }
                    if reply < 0 {
                        return Value(if sent == 0 { reply } else { sent as i64 });
                    }
                    sent += reply as usize;
                    if reply as usize != chunk.len() {
                        return Value(sent as i64);
                    }
                    chunk.clear();
                }
            }
        }
        Value(sent as i64)
    }

    #[inline(never)]
    fn sys_fs(
        &mut self,
        number: u32,
        cpu: &Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
        io: &mut impl Io,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;
        let a = cpu.registers[7];
        let b = cpu.registers[6];
        let c = cpu.registers[2];
        let fd = a as u32 as u64;
        match number {
            79 => {
                // This is the raw Linux syscall, not libc's getcwd wrapper:
                // even a zero-sized buffer is smaller than the NUL-terminated path.
                let mut path = self.files.cwd().to_vec();
                path.push(0);
                if b < path.len() as u64 {
                    return Value(-34);
                }
                Value(if memory.copy_to_user(a, &path, index).is_ok() {
                    path.len() as i64
                } else {
                    -14
                })
            }
            80 => Value(
                match Self::path(memory, a).and_then(|p| self.files.chdir(&p)) {
                    Ok(()) => 0,
                    Err(e) => e,
                },
            ),
            81 => Value(match self.files.fchdir(fd) {
                Ok(()) => 0,
                Err(e) => e,
            }),
            40 => {
                // The read-only namespace admits file -> bound byte-stream
                // sendfile with the shared input position. Explicit offsets and
                // other source/destination kinds need a separate service contract.
                if c != 0 {
                    return Unsupported;
                }
                Value(
                    self.files
                        .send_file(fd, b as u32 as u64, cpu.registers[10], |stream, bytes| {
                            io.write(stream, bytes)
                        })
                        .unwrap_or_else(|error| error),
                )
            }
            2 | 257 => {
                if !self.files.has_free_descriptor() {
                    return Value(-24);
                }
                let (fd, address, flags) = if number == 2 {
                    (-100, a, b)
                } else {
                    (a as i32, b, c)
                };
                match Self::path(memory, address)
                    .and_then(|p| self.files.open_at(fd, &p, flags as u32))
                {
                    Ok(fd) => Value(fd),
                    Err(e) => Value(e),
                }
            }
            4 | 5 | 6 | 262 => {
                let (metadata, out) = if number == 5 {
                    (self.files.stat_fd(fd), b)
                } else if number == 262 {
                    let flags = cpu.registers[10];
                    if flags & !(0x100 | 0x800 | 0x1000) != 0 {
                        return Value(-22);
                    }
                    let metadata = Self::path(memory, b).and_then(|p| {
                        if p.is_empty() && flags & 0x1000 != 0 {
                            self.files.stat_empty(a as i32)
                        } else {
                            self.files.stat_at(a as i32, &p)
                        }
                    });
                    (metadata, c)
                } else {
                    (Self::path(memory, a).and_then(|p| self.files.stat(&p)), b)
                };
                Value(match metadata {
                    Err(e) => e,
                    Ok(metadata) => {
                        if memory.write_block(out, &metadata.encode(), index).is_ok() {
                            0
                        } else {
                            -14
                        }
                    }
                })
            }
            8 => Value(
                self.files
                    .seek(fd, b as i64, c as u32 as u64)
                    .unwrap_or_else(|e| e),
            ),
            21 => Value(
                match Self::path(memory, a).and_then(|p| self.files.access(&p, b)) {
                    Ok(()) => 0,
                    Err(e) => e,
                },
            ),
            269 | 439 => {
                let flags = if number == 439 { cpu.registers[10] } else { 0 };
                if c & !7 != 0 || flags & !(0x100 | 0x200 | 0x1000) != 0 {
                    return Value(-22);
                }
                Value(
                    match Self::path(memory, b).and_then(|path| {
                        if path.is_empty() && flags & 0x1000 != 0 {
                            self.files.access_empty(a as i32, c)
                        } else {
                            self.files
                                .resolve_at(a as i32, &path)
                                .and_then(|p| self.files.access(&p, c))
                        }
                    }) {
                        Ok(()) => 0,
                        Err(e) => e,
                    },
                )
            }
            32 => Value(self.files.duplicate(fd, 0, false).unwrap_or_else(|e| e)),
            33 | 292 => {
                if number == 292 && (fd == b as u32 as u64 || c as u32 & !0x80000 != 0) {
                    return Value(-22);
                }
                Value(
                    self.files
                        .duplicate_to(fd, b as u32 as u64, number == 292 && c as u32 != 0)
                        .unwrap_or_else(|e| e),
                )
            }
            3 => Value(self.files.close(fd)),
            17 => {
                if cpu.registers[10] as i64 <= -1 { return Value(-22); }
                Value(match self.files.read_at(fd, c.min(MAX_RW_COUNT) as usize, cpu.registers[10]) {
                    Ok(bytes) => {
                        let n = memory.write_file_prefix(b, &bytes, index);
                        if n == 0 && !bytes.is_empty() { -14 } else { n as i64 }
                    }
                    Err(e) => e,
                })
            }
            19 => {
                let count = c as u32;
                if count > 1024 { return Value(-22); }
                if b > USER_END - u64::from(count) * 16 { return Value(-14); }
                let mut total = 0;
                for i in 0..u64::from(count) {
                    let Ok(pair) = memory.read_vector(b + i * 16) else {
                        return Value(if total == 0 { -14 } else { total });
                    };
                    let [address, length] = [0, 8].map(|at| u64::from_le_bytes(pair[at..at + 8].try_into().unwrap()));
                    if length > i64::MAX as u64 { return Value(-22); }
                    let bytes = match self.files.read(fd, length.min(MAX_RW_COUNT - total as u64) as usize) {
                        Ok(bytes) => bytes,
                        Err(e) => return Value(if total == 0 { e } else { total }),
                    };
                    let n = memory.write_file_prefix(address, &bytes, index);
                    self.files.advance(fd, n);
                    total += n as i64;
                    if n < bytes.len() { return Value(if total == 0 { -14 } else { total }); }
                    if (n as u64) < length { break; }
                }
                Value(total)
            }
            // The namespace holds no symbolic link.
            89 | 267 => {
                let (at, name, size) = if number == 89 { (-100, a, c) } else { (a as i32, b, cpu.registers[10]) };
                if size as i32 <= 0 { return Value(-22); }
                let found = Self::path(memory, name).and_then(|p| self.files.stat_at(at, &p));
                Value(found.map_or_else(|e| e, |_| -22))
            }
            137 | 138 => {
                let found = if number == 138 { self.files.stat_fd(fd) }
                    else { Self::path(memory, a).and_then(|p| self.files.stat(&p)) };
                if let Err(e) = found { return Value(e); }
                // Type ramfs, 4 KiB blocks without a count, read only.
                let mut out = [0; 120];
                for (at, value) in [(0, 0x8584_58f6u64), (8, 4096), (64, 255), (72, 4096), (80, 0x21)] {
                    out[at..at + 8].copy_from_slice(&value.to_le_bytes());
                }
                Value(if memory.copy_to_user(b, &out, index).is_ok() { 0 } else { -14 })
            }
            217 => Value(match self.files.list(fd, c as u32 as usize) {
                Err(e) => e,
                Ok((bytes, entries)) => if memory.copy_to_user(b, &bytes, index).is_ok() {
                    self.files.advance(fd, entries);
                    bytes.len() as i64
                } else { -14 },
            }),
            0 => {
                match self.files.read(fd, c.min(MAX_RW_COUNT) as usize) {
                    Ok(bytes) => {
                        let n = memory.write_file_prefix(b, &bytes, index);
                        self.files.advance(fd, n);
                        Value(if n == 0 && !bytes.is_empty() { -14 } else { n as i64 })
                    }
                    Err(e) => Value(e),
                }
            }
            16 => match self.files.flags(fd) {
                Err(e) => Value(e),
                Ok(status) => self.ioctl(fd, status, b as u32, c, memory, index),
            },
            72 => {
                if let Err(e) = self.files.descriptor_flags(fd) {
                    return Value(e);
                }
                match b as u32 {
                    0 | 1030 => Value(
                        self.files
                            .duplicate(fd, c as u32 as u64, b as u32 == 1030)
                            .unwrap_or_else(|e| e),
                    ),
                    2 => Value(match self.files.set_descriptor_flags(fd, c as u32) {
                        Ok(()) => 0,
                        Err(e) => e,
                    }),
                    1 => self
                        .files
                        .descriptor_flags(fd)
                        .map_or_else(Value, |v| Value(v as i64)),
                    3 => self.files.flags(fd).map_or_else(Value, |v| Value(v as i64)),
                    4 => Value(self.files.set_flags(fd, c as u32).unwrap_or_else(|e| e)),
                    1032 => Value(self.files.pipe_size(fd).unwrap_or_else(|e| e)),
                    _ => Unsupported,
                }
            }
            _ => Unsupported,
        }
    }

    /// Commands every file has, then those of its driver. No descriptor
    /// here is a terminal, a socket or a device, so another driver's
    /// command gets the answer Linux gives: ENOTTY.
    #[cold]
    #[inline(never)]
    fn ioctl(
        &mut self, fd: u64, status: u32, command: u32, argument: u64,
        memory: &mut Memory, index: &mut SpanIndex,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;
        const NONBLOCK: u32 = 0x800;
        Value(match command {
            // FIONCLEX and FIOCLEX.
            0x5450 | 0x5451 => self.files.set_descriptor_flags(fd, command & 1).map_or_else(|e| e, |()| 0),
            // FIONBIO.
            0x5421 => match memory.read(argument, 4) {
                Err(_) => -14,
                Ok(on) => {
                    let on = if on as u32 != 0 { NONBLOCK } else { 0 };
                    self.files.set_flags(fd, status & !NONBLOCK | on).unwrap_or_else(|e| e)
                }
            },
            // FIONREAD.
            0x541b => match self.files.available(fd) {
                Err(e) => e,
                Ok(n) if memory.write(argument, 4, u64::from(n as u32), index).is_ok() => 0,
                Ok(_) => -14,
            },
            // FIOASYNC, FIOQSIZE and the commands of file systems, pipes
            // and block devices (FIBMAP, FIGETBSZ, 'W', 'X', 'f', 0x12,
            // 0x15 and 0x94).
            1 | 2 | 0x5452 | 0x5460 => return Unsupported,
            _ if matches!((command >> 8) as u8, 0x12 | 0x15 | b'W' | b'X' | b'f' | 0x94) => return Unsupported,
            _ => -25,
        })
    }

    #[inline(never)]
    fn sys_mm(
        &mut self,
        number: u32,
        cpu: &Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;
        let a = cpu.registers[7];
        let b = cpu.registers[6];
        let c = cpu.registers[2];
        match number {
            12 => {
                if a == 0 {
                    return Value(self.space.heap_end as i64);
                }
                if a < self.space.heap_base || a.saturating_sub(self.space.heap_base) > 256 * 1024 * 1024 {
                    return Value(self.space.heap_end as i64);
                }
                let old = (self.space.heap_end + 4095) & !4095;
                let new = (a + 4095) & !4095;
                if new != old {
                    let base = (self.space.heap_base + 4095) & !4095;
                    let result = if let Some(region) = &mut self.space.heap_region {
                        memory.resize_anonymous(region, new - base, index)
                    } else if new > old {
                        if memory.overlaps(old, new) {
                            Err(())
                        } else {
                            memory
                                .anonymous(base, new - base, 3, true, index)
                                .map(|region| {
                                    self.space.heap_region = Some(region);
                                })
                        }
                    } else {
                        Ok(())
                    };
                    if result.is_err() {
                        return Value(self.space.heap_end as i64);
                    }
                }
                self.space.heap_end = a;
                Value(a as i64)
            }
            9 => {
                let flags = cpu.registers[10];
                let fd = cpu.registers[8];
                let offset = cpu.registers[9];
                const SHARED: u64 = 0x1;
                const PRIVATE: u64 = 0x2;
                const FIXED: u64 = 0x10;
                const ANONYMOUS: u64 = 0x20;
                const NOREPLACE: u64 = 0x100000;
                // DENYWRITE, EXECUTABLE, NORESERVE, POPULATE, NONBLOCK and
                // STACK change nothing a program can see. Growth, locking,
                // huge pages and the low 2 GiB must not silently become
                // ordinary mappings.
                const HINTS: u64 = 0x800 | 0x1000 | 0x4000 | 0x8000 | 0x10000 | 0x20000;
                let anonymous = flags & ANONYMOUS != 0;
                if offset & 4095 != 0 { return Value(-22); }
                // Linux looks up the file after the offset's alignment and
                // before everything else.
                if !anonymous && let Err(e) = self.files.flags(fd as u32 as u64) { return Value(e); }
                if flags & !(SHARED | PRIVATE | FIXED | ANONYMOUS | NOREPLACE | HINTS) != 0 { return Unsupported; }
                // Only a child could share an anonymous mapping, and a fork
                // is refused once one exists, so it is a private one. A
                // shared file mapping also limits later mprotect calls.
                if !anonymous && flags & SHARED != 0 { return Unsupported; }
                if !matches!(flags & (SHARED | PRIVATE), SHARED | PRIVATE) || b == 0 || c & !7 != 0 {
                    return Value(-22);
                }
                let fixed = flags & (FIXED | NOREPLACE) != 0;
                if b > 256 * 1024 * 1024 {
                    return Value(-12);
                }
                let length = (b + 4095) & !4095;
                let mut address = if fixed {
                    a
                } else if a >= 4096 {
                    a & !4095
                } else {
                    self.space.mmap_next
                };
                if address & 4095 != 0
                    || address < 4096
                    || address >= USER_END
                    || length > USER_END - address
                {
                    return Value(-22);
                }
                if flags & NOREPLACE != 0 && memory.overlaps(address, address + length) {
                    return Value(-17);
                }
                let content = if anonymous { &[] } else {
                    match self.files.mapped(fd as u32 as u64) {
                        Err(e) => return Value(e),
                        // A page wholly past the end raises SIGBUS.
                        Ok(bytes) if offset + length > (bytes.len() as u64).next_multiple_of(4096) => return Unsupported,
                        Ok(bytes) => &bytes[offset as usize..bytes.len().min((offset + length) as usize)],
                    }
                };
                if !fixed {
                    let Some(free) = memory.vacant(address, length, USER_END) else { return Value(-12) };
                    address = free;
                }
                let rights = crate::mem::page_rights(c as u8);
                let first = if content.is_empty() { rights } else { crate::mem::READ | crate::mem::WRITE };
                if memory.anonymous(address, length, first, false, index).is_err() {
                    return Value(-12);
                }
                if first != rights || !content.is_empty() {
                    let n = memory.write_file_prefix(address, content, index);
                    debug_assert_eq!(n, content.len());
                    memory.protect_pages(address >> 12, (address + length) >> 12, rights, index)
                        .expect("the mapping was just made");
                }
                self.space.shared |= flags & SHARED != 0;
                self.space.mmap_next = (address + length).max(self.space.mmap_next);
                Value(address as i64)
            }
            10 | 11 => {
                if a & 4095 != 0
                    || b == 0
                    || a >= USER_END
                    || b > USER_END - a
                    || c & !7 != 0 && number == 10
                {
                    return Value(-22);
                }
                let end = (a + b + 4095) & !4095;
                if number == 10 {
                    if memory.protect_pages(a >> 12, end >> 12, crate::mem::page_rights(c as u8), index).is_err() {
                        return Value(-12);
                    }
                } else {
                    memory.unmap_range(a, end, index);
                }
                Value(0)
            }
            25 => {
                const MAYMOVE: u64 = 1;
                const FIXED: u64 = 2;
                const DONTUNMAP: u64 = 4;
                const MOST: u64 = 256 * 1024 * 1024;
                let (flags, to) = (cpu.registers[10], cpu.registers[8]);
                if flags & !7 != 0 || flags & (FIXED | DONTUNMAP) != 0 && flags & MAYMOVE == 0
                    || flags & DONTUNMAP != 0 && b != c || a & 4095 != 0 { return Value(-22); }
                let round = |n: u64| n.checked_add(4095).map(|n| n & !4095).filter(|&n| n <= USER_END);
                let (Some(old), Some(new)) = (round(b), round(c)) else { return Value(-22) };
                if new == 0 { return Value(-22); }
                // Nothing would be a second mapping of the same pages.
                if old == 0 { return if memory.overlaps(a, a + 4096) { Unsupported } else { Value(-14) }; }
                if a >= USER_END || old > USER_END - a { return Value(-14); }
                if flags & FIXED != 0 {
                    if to & 4095 != 0 || to > USER_END - new || (a < to + new && to < a + old) { return Value(-22); }
                    if to < 4096 { return Value(-1); }
                }
                let staying = old.min(new);
                let Some(rights) = memory.uniform_rights(a, a + staying) else { return Value(-14) };
                if new > MOST { return Value(-12); }
                if flags & (FIXED | DONTUNMAP) == 0 {
                    if new <= old {
                        memory.unmap_range(a + new, a + old, index);
                        return Value(a as i64);
                    }
                    if memory.uniform_rights(a, a + old) != Some(rights) { return Value(-14); }
                    let (end, more) = (a + old, new - old);
                    if more <= USER_END - end && !memory.overlaps(end, end + more) {
                        if memory.anonymous(end, more, rights, false, index).is_err() { return Value(-12); }
                        self.space.mmap_next = (end + more).max(self.space.mmap_next);
                        return Value(a as i64);
                    }
                    if flags & MAYMOVE == 0 { return Value(-12); }
                }
                let to = if flags & FIXED != 0 { to } else {
                    let Some(free) = memory.vacant(self.space.mmap_next, new, USER_END) else { return Value(-12) };
                    free
                };
                if memory.anonymous(to, new, crate::mem::READ | crate::mem::WRITE, false, index).is_err() { return Value(-12); }
                memory.copy_pages(a, to, staying, index);
                memory.protect_pages(to >> 12, (to + new) >> 12, rights, index).expect("the mapping was just made");
                memory.unmap_range(a, a + old, index);
                if flags & DONTUNMAP != 0 && memory.anonymous(a, old, rights, false, index).is_err() { return Value(-12); }
                self.space.mmap_next = (to + new).max(self.space.mmap_next);
                Value(to as i64)
            }
            _ => Unsupported,
        }
    }

    #[inline(never)]
    fn sys_signal(
        &mut self,
        number: u32,
        cpu: &Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;
        let a = cpu.registers[7];
        let b = cpu.registers[6];
        let c = cpu.registers[2];
        match number {
            // Size, then the input, then the number: Linux copies the new
            // action before it looks at the signal. The old one is copied out
            // last, after the new one is in effect.
            13 => {
                if cpu.registers[10] != 8 {
                    return Value(-22);
                }
                let new = if b == 0 { None } else {
                    let Ok(bytes) = memory.block::<32>(b) else { return Value(-14) };
                    let word = |i: usize| u64::from_le_bytes(bytes[i * 8..][..8].try_into().unwrap());
                    Some([word(0), word(1) & ACTION_FLAGS, word(2), word(3) & BLOCKABLE])
                };
                let signal = a as i32;
                if !(1..=64).contains(&signal) || new.is_some() && matches!(signal, 9 | 19) {
                    return Value(-22);
                }
                let row = &mut self.signal_actions[signal as usize];
                let old = *row;
                if let Some(action) = new {
                    *row = action;
                }
                let mut bytes = [0; 32];
                for (out, word) in bytes.chunks_exact_mut(8).zip(old) {
                    out.copy_from_slice(&word.to_le_bytes());
                }
                Value(if c == 0 || memory.copy_to_user(c, &bytes, index).is_ok() { 0 } else { -14 })
            }
            14 => {
                if cpu.registers[10] != 8 {
                    return Value(-22);
                }
                let old = self.signal_mask;
                if b != 0 {
                    let Ok(value) = memory.read(b, 8) else { return Value(-14) };
                    let value = value & BLOCKABLE;
                    self.signal_mask = match a as i32 {
                        0 => old | value,
                        1 => old & !value,
                        2 => value,
                        _ => return Value(-22),
                    };
                }
                Value(if c == 0 || memory.copy_to_user(c, &old.to_le_bytes(), index).is_ok() { 0 } else { -14 })
            }
            127 => {
                if b > 8 {
                    return Value(-22);
                }
                Value(if memory.copy_to_user(a, &(self.pending & self.signal_mask).to_le_bytes()[..b as usize], index).is_ok() { 0 } else { -14 })
            }
            131 => {
                const ONSTACK: u32 = 1;
                const DISABLE: u32 = 2;
                const AUTODISARM: u32 = 1 << 31;
                let new = if a == 0 { None } else {
                    let Ok(bytes) = memory.block::<24>(a) else { return Value(-14) };
                    let word = |i: usize| u64::from_le_bytes(bytes[i..][..8].try_into().unwrap());
                    Some((word(0), word(8) as u32, word(16)))
                };
                let (base, flags, size) = self.signal_stack;
                let inside = cpu.registers[4].wrapping_sub(base);
                let state = if size == 0 { DISABLE } else { u32::from(inside != 0 && inside <= size) * ONSTACK };
                if let Some(new) = new {
                    let mode = new.1 & !AUTODISARM;
                    if state == ONSTACK && flags & AUTODISARM == 0 {
                        return Value(-1);
                    }
                    if !matches!(mode, 0 | ONSTACK | DISABLE) {
                        return Value(-22);
                    }
                    self.signal_stack = if mode == DISABLE {
                        (0, new.1, 0)
                    } else if new.2 < 2048 {
                        return Value(-12);
                    } else {
                        new
                    };
                }
                let mut old = [0; 24];
                old[..8].copy_from_slice(&base.to_le_bytes());
                old[8..12].copy_from_slice(&(state | flags & AUTODISARM).to_le_bytes());
                old[16..].copy_from_slice(&size.to_le_bytes());
                Value(if b == 0 || memory.copy_to_user(b, &old, index).is_ok() { 0 } else { -14 })
            }
            _ => Unsupported,
        }
    }

    #[inline(never)]
    fn sys_sleep(&mut self, number: u32, cpu: &Cpu, memory: &Memory, io: &mut impl Io) -> SyscallOutcome {
        use SyscallOutcome::*;
        let r = &cpu.registers;
        let (clock, absolute, request) = if number == 35 { (1, false, r[7]) } else { (r[7] as i32, r[6] & 1 != 0, r[2]) };
        let source = match clock { 0 => 0, 1 | 7 => 1, 10 | 12.. => return Value(-22), _ => return Unsupported };
        let Ok(pair) = memory.read_vector(request) else { return Value(-14) };
        let [seconds, nanoseconds] = [0, 8].map(|at| i64::from_le_bytes(pair[at..at + 8].try_into().unwrap()));
        if seconds < 0 || !(0..1_000_000_000).contains(&nanoseconds) { return Value(-22); }
        if !absolute && seconds == 0 && nanoseconds == 0 { return Value(0); }
        let Some(now) = io.clock(source) else { return Unsupported };
        let wake = *self.wake.get_or_insert_with(|| if absolute { (seconds, nanoseconds as u32) } else {
            let (s, ns) = later(now, nanoseconds);
            (s.saturating_add(seconds), ns)
        });
        if (now.seconds, now.nanoseconds) < wake { return Again; }
        self.wake = None;
        Value(0)
    }

    #[inline(never)]
    fn sys_time(
        &self,
        number: u32,
        cpu: &Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
        io: &mut impl Io,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;
        let a = cpu.registers[7];
        let b = cpu.registers[6];
        match number {
            228 => {
                // clockid_t is a signed Linux int, not the full register.
                // The host has a realtime and a monotonic source. The raw, coarse
                // and boot-time clocks are the same time here. CPU time, alarm
                // and TAI clocks are not provided.
                let source = match a as i32 {
                    0 | 5 => 0,
                    1 | 4 | 6 | 7 => 1,
                    10 | 12.. => return Value(-22),
                    _ => return Unsupported,
                };
                let Some(time) = io.clock(source) else {
                    return Unsupported;
                };
                let mut bytes = [0; 16];
                bytes[..8].copy_from_slice(&time.seconds.to_le_bytes());
                bytes[8..].copy_from_slice(&(time.nanoseconds as i64).to_le_bytes());
                Value(if memory.write_time(b, &bytes, index).is_ok() {
                    0
                } else {
                    -14
                })
            }
            // Milliseconds are the finest a host promises for every clock.
            229 => {
                let source = match a as i32 { 0 | 1 | 4..=7 => true, 10 | 12.. => return Value(-22), _ => false };
                if !source { return Unsupported; }
                let mut bytes = [0; 16];
                bytes[8..].copy_from_slice(&1_000_000i64.to_le_bytes());
                Value(if b == 0 || memory.write_time(b, &bytes, index).is_ok() { 0 } else { -14 })
            }
            // CPU time is not measured and reads as zero.
            100 => {
                let Some(time) = io.clock(1) else { return Unsupported };
                if a != 0 && memory.copy_to_user(a, &[0; 32], index).is_err() { return Value(-14); }
                Value(time.seconds * 100 + time.nanoseconds as i64 / 10_000_000)
            }
            96 | 201 => {
                let Some(ns) = io.clock(0) else {
                    return Unsupported;
                };
                let seconds = ns.seconds as u64;
                if a != 0
                    && (memory.write(a, 8, seconds, index).is_err()
                        || number == 96
                            && memory
                                .write(a + 8, 8, (ns.nanoseconds as u64) / 1000, index)
                                .is_err())
                {
                    return Value(-14);
                }
                if number == 96 {
                    if b != 0 && memory.write(b, 8, 0, index).is_err() {
                        return Value(-14);
                    }
                    Value(0)
                } else {
                    Value(seconds as i64)
                }
            }
            _ => Unsupported,
        }
    }

    #[inline(never)]
    fn sys_process(
        &mut self,
        number: u32,
        cpu: &mut Cpu,
        memory: &mut Memory,
        index: &mut SpanIndex,
    ) -> SyscallOutcome {
        use SyscallOutcome::*;
        let a = cpu.registers[7];
        let b = cpu.registers[6];
        let c = cpu.registers[2];
        match number {
            // Nothing here creates a file for the mask to change.
            95 => Value(std::mem::replace(&mut self.umask, a as u32 & 0o777) as i64),
            // CPU time and faults are not measured and read as zero.
            98 => Value(match a as i32 {
                -1..=1 if memory.copy_to_user(b, &[0; 144], index).is_ok() => 0,
                -1..=1 => -14,
                _ => -22,
            }),
            // One processor.
            204 => {
                if b & 7 != 0 || b as u32 == 0 { return Value(-22); }
                if a as i32 != 0 && a as i32 != self.pid { return Value(-3); }
                Value(if memory.copy_to_user(c, &1u64.to_le_bytes(), index).is_ok() { 8 } else { -14 })
            }
            // The only thread leaves no lock behind for another.
            273 => Value(if b == 24 { 0 } else { -22 }),
            // Restartable sequences are an optional kernel feature.
            334 => Value(-38),
            63 => {
                // This identifies the declared virtual userspace, not the host OS. A
                // C library may refuse to start below the release it was built for.
                let names: [&[u8]; 6] = [
                    b"Linux",
                    b"sods",
                    b"5.10.0",
                    b"Sods user-space ABI",
                    b"x86_64",
                    b"(none)",
                ];
                let mut uts = [0u8; 390];
                for (i, name) in names.iter().enumerate() {
                    uts[i * 65..i * 65 + name.len()].copy_from_slice(name);
                }
                Value(if memory.copy_to_user(a, &uts, index).is_ok() {
                    0
                } else {
                    -14
                })
            }
            158 => match a as u32 {
                0x1001 | 0x1002 => {
                    if b >= USER_END {
                        return Value(-1);
                    }
                    if a as u32 == 0x1002 {
                        cpu.fs_base = b;
                    } else {
                        cpu.gs_base = b;
                    }
                    Value(0)
                }
                0x1003 | 0x1004 => {
                    let v = if a as u32 == 0x1003 {
                        cpu.fs_base
                    } else {
                        cpu.gs_base
                    };
                    Value(if memory.write(b, 8, v, index).is_ok() {
                        0
                    } else {
                        -14
                    })
                }
                _ => Value(-22),
            },
            218 => {
                self.tid_address = a;
                Value(i64::from(self.pid))
            }
            // Only one task exists, so a wake finds no waiter. A wait returns
            // at once if the word has changed, and would never return otherwise.
            202 => {
                const WAIT: u32 = 0;
                const WAKE: u32 = 1;
                const WAIT_BITSET: u32 = 9;
                const WAKE_BITSET: u32 = 10;
                const PRIVATE: u32 = 128;
                const REALTIME: u32 = 256;
                let operation = b as u32 & !(PRIVATE | REALTIME);
                let waits = matches!(operation, WAIT | WAIT_BITSET);
                if !waits && !matches!(operation, WAKE | WAKE_BITSET) {
                    return Unsupported;
                }
                // Linux reads the timeout first, whatever the word holds.
                if waits && cpu.registers[10] != 0 {
                    let Ok(time) = memory.block::<16>(cpu.registers[10]) else { return Value(-14) };
                    let word = |i: usize| i64::from_le_bytes(time[i..][..8].try_into().unwrap());
                    if word(0) < 0 || !(0..1_000_000_000).contains(&word(8)) {
                        return Value(-22);
                    }
                }
                if b as u32 & REALTIME != 0 && !waits {
                    return Value(-38);
                }
                let bitset = matches!(operation, WAIT_BITSET | WAKE_BITSET);
                if bitset && cpu.registers[9] as u32 == 0 || a & 3 != 0 {
                    return Value(-22);
                }
                if a >= USER_END {
                    return Value(-14);
                }
                if !waits && b as u32 & PRIVATE != 0 {
                    return Value(0);
                }
                match memory.read(a, 4) {
                    Err(_) => Value(-14),
                    Ok(_) if !waits => Value(0),
                    Ok(value) if value as u32 != c as u32 => Value(-11),
                    Ok(_) => Unsupported,
                }
            }
            // PR_GET_DUMPABLE and PR_SET_DUMPABLE.
            157 if a as i32 == 3 => Value(i64::from(!self.undumpable)),
            157 if a as i32 == 4 => {
                if b > 1 {
                    return Value(-22);
                }
                self.undumpable = b == 0;
                Value(0)
            }
            // PR_GET_TID_ADDRESS. Other options are not provided.
            157 if a as i32 == 40 => {
                Value(if memory.write(b, 8, self.tid_address, index).is_ok() { 0 } else { -14 })
            }
            // socket, as in a kernel with no protocol family. Linux checks
            // the flags, the range of families, the type, then the family.
            41 => {
                let kind = b as u32;
                let range = (0..46).contains(&(a as i32));
                Value(if kind & !(0xf | 0x80000 | 0x800) != 0 || range && kind & 0xf >= 11 { -22 } else { -97 })
            }
            39 | 186 => Value(i64::from(self.pid)),
            110 => Value(i64::from(self.parent)),
            111 => Value(i64::from(self.group)),
            102 | 104 | 107 | 108 => Value(Self::constant(number).unwrap()),
            115 => Value(0),
            118 | 120 => {
                for address in [a, b, c] {
                    if memory.write_id(address, 65534, index).is_err() {
                        return Value(-14);
                    }
                }
                Value(0)
            }
            97 | 302 => {
                let (resource, new, out) = if number == 97 {
                    (a as u32, 0, b)
                } else {
                    if a as i32 != 0 && a as i32 != self.pid {
                        return Value(-3);
                    }
                    (b as u32, c, cpu.registers[10])
                };
                if new != 0 {
                    return Unsupported;
                }
                let limit = match resource {
                    3 => (8 * 1024 * 1024, u64::MAX),
                    6 => (64, 64), // As many processes as one run admits.
                    7 => (crate::system::linux::files::LIMIT as u64, crate::system::linux::files::LIMIT as u64),
                    8 => (65536, 65536),
                    0..=15 => (u64::MAX, u64::MAX),
                    _ => return Value(-22),
                };
                if (number == 97 || out != 0)
                    && (memory.write(out, 8, limit.0, index).is_err()
                        || memory.write(out + 8, 8, limit.1, index).is_err())
                {
                    return Value(-14);
                }
                Value(0)
            }
            _ => Unsupported,
        }
    }
}

/// The time `nanoseconds` after `now`.
fn later(now: crate::exec::TimeSample, nanoseconds: i64) -> (i64, u32) {
    let ns = i64::from(now.nanoseconds) + nanoseconds;
    (now.seconds.saturating_add(ns.div_euclid(1_000_000_000)), ns.rem_euclid(1_000_000_000) as u32)
}

/// Only an explicit snapshot sink may observe borrowed resident bytes.
#[inline(always)]
fn output_bytes(
    memory: &Memory, io: &mut impl Io, stream: u32, address: u64, length: usize,
) -> Result<i64, crate::mem::Fault> {
    let Some(snapshot)=io.snapshot_sink() else {
        return output_owned(memory,io,stream,address,length);
    };
    match memory.output_slice(address,length)? {
        Some(bytes)=>Ok(snapshot(io,stream,bytes)),
        None=>output_owned(memory,io,stream,address,length),
    }
}
#[cold]
#[inline(never)]
fn output_owned(
    memory: &Memory, io: &mut impl Io, stream: u32, address: u64, length: usize,
) -> Result<i64, crate::mem::Fault> {
    let bytes = memory.bytes(address, length)?;
    Ok(io.write(stream, &bytes))
}

#[cfg(feature = "acknowledged-output")]
pub(crate) fn byte_write_range(address: u64, count: u64) -> bool {
    address < USER_END && count <= USER_END - address
}
#[cfg(feature = "acknowledged-output")]
impl LinuxProcessState {
    pub(crate) fn has_acknowledged_stdout(&self, fd: u64) -> bool {
        self.files.output(fd) == Ok(1)
    }
}

#[cfg(test)]
#[path = "../../../test/unit/system/linux/syscalls/path_resolution.rs"]
mod path_resolution_tests;

#[cfg(test)]
#[path = "../../../test/unit/system/linux/syscalls/output.rs"]
mod output_tests;

#[cfg(test)]
#[path = "../../../test/unit/system/linux/syscalls/coverage.rs"]
mod coverage_tests;
