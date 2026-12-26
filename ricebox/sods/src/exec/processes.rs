//! The processes of one run. One of them owns the engine's processor and
//! memory. The others wait in a ring with their own; a switch exchanges
//! them. All run one program, so its translations serve every process.
//! A call that must wait is simply made again at the process's next turn.
use super::*;
use super::programs::Programs;
use crate::system::linux::{
    random::Random,
    files::{ProgramFile, UNAVAILABLE},
    signals::{self, Action, Cause},
    syscalls::{LinuxProcessState, SyscallOutcome},
};
use std::collections::VecDeque;

/// The first process. Its end ends the run.
pub(crate) const ROOT: i32 = 1;
const LIMIT: usize = 64;
/// The longest turn while another process waits.
const TURN: u32 = 1 << 22;
/// Longest argument and environment strings together.
const STRINGS: usize = 120 * 1024;

/// Why the guest left its processor in the middle of a grant.
#[derive(Clone, Copy)]
pub(super) enum Event {
    /// A system call about processes, at the current instruction.
    Call { next: u64 },
    /// A system call that has to be made again later.
    Wait { next: u64 },
    /// A signal became deliverable.
    Signal,
    /// The process ended with this wait status.
    End(u32),
}

struct Process {
    state: LinuxProcessState,
    cpu: Cpu,
    repeat_flags: Option<(u64, u64)>,
    /// Lent to a child of `vfork` until it ends or executes a program.
    memory: Option<Memory>,
}

const WNOHANG: u32 = 1;
const WNOWAIT: u32 = 0x0100_0000;
enum Children { Any, Pid(i32), Group(i32) }

fn child_cause(pid: i32, status: u32) -> Cause {
    let (code, value) = if status & 0x7f == 0 { (1, status >> 8) } else { (2, status & 0x7f) };
    Cause::from(code, pid, value as i32)
}

struct Ended { pid: i32, parent: i32, group: i32, status: u32 }

#[derive(Default)]
pub(crate) struct Processes {
    pub(super) event: Option<Event>,
    others: VecDeque<Process>,
    ended: Vec<Ended>,
    last_pid: i32,
    pub(super) programs: Programs,
    /// One stream serves every process, so no two see the same bytes.
    pub(super) random: Random,
    /// The memories do not agree on executable pages.
    diverged: bool,
    /// Turns in a row that achieved nothing, and the work at the last one.
    idle: usize,
    seen: u64,
}

impl Processes {
    pub(super) fn alone(&self) -> bool { self.others.is_empty() }
    /// Has the first process ever had company?
    pub(crate) fn forked(&self) -> bool { self.last_pid != 0 }
}

impl Engine {
    /// Spend a grant on the processes that can run.
    pub(crate) fn enter_guest(&mut self, mut budget: u32, io: &mut impl Io) -> Result<(), Stop> {
        if !self.processes.alone() { budget = budget.min(TURN); }
        if let Some(event) = self.processes.event.take() { self.advance(event, io)?; }
        loop {
            let result = self.enter_process(&mut budget, io);
            let Some(event) = self.processes.event.take() else {
                if let Err(stop) = &result {
                    if self.raise(stop) { continue; }
                } else if !self.processes.alone() {
                    self.turn(io);
                }
                return result;
            };
            self.advance(event, io)?;
            if budget == 0 { return Ok(()); }
        }
    }

    #[cold]
    #[inline(never)]
    fn advance(&mut self, event: Event, io: &mut impl Io) -> Result<(), Stop> {
        match event {
            Event::Call { next } => match self.call(next)? {
                SyscallOutcome::Value(value) => self.complete(next, value),
                SyscallOutcome::Again => return self.wait(next, io),
                SyscallOutcome::Unsupported => return Err(Stop::Unsupported),
                SyscallOutcome::Yielded => return Ok(()),
                // The call left the processor as it has to be.
                _ => {}
            },
            Event::Wait { next } => return self.wait(next, io),
            Event::Signal => {}
            Event::End(status) => return self.end(status),
        }
        self.deliver()
    }

    fn complete(&mut self, next: u64, value: i64) {
        self.cpu.registers[0] = value as u64;
        self.cpu.registers[1] = next;
        self.cpu.registers[11] = self.cpu.flags;
        self.cpu.pc = next;
        self.relink();
    }

    /// The processor stands somewhere no instruction led to.
    fn relink(&mut self) {
        let follows = self.follows();
        let pc = self.cpu.pc;
        if let Some(linked) = &mut self.linked { linked.at = follows.then_some(pc); }
    }

    fn switched(&mut self) {
        self.stream = None;
        self.recur = Default::default();
        self.handoff_lap = None;
        self.cold_entry = None;
        self.resident_once = None;
        if self.entry_proof != EntryProofState::Bound { self.entry_proof = EntryProofState::Off; }
        self.hot.leave();
        self.window.graph.leave();
        self.relink();
    }

    /// Does the text of the memories still agree? If not, no translation
    /// made for one process may serve another.
    fn compare_text(&mut self) {
        self.processes.diverged |= self.memory.take_retext();
        if self.processes.diverged { self.index.remap_run(0, u32::MAX); }
    }

    /// Run `next`. The process that ran becomes the answer.
    fn resume(&mut self, mut next: Process) -> Process {
        if let Some(memory) = &mut next.memory {
            self.compare_text();
            self.memory.exchange(memory);
        }
        std::mem::swap(&mut self.process, &mut next.state);
        std::mem::swap(&mut self.cpu, &mut next.cpu);
        std::mem::swap(&mut self.repeat_flags, &mut next.repeat_flags);
        self.switched();
        next
    }

    fn next_process(&mut self) -> Option<Process> {
        let at = self.processes.others.iter().position(|p| p.memory.is_some())?;
        self.processes.others.remove(at)
    }

    /// The next process's turn.
    fn turn(&mut self, io: &mut impl Io) {
        if let Some(next) = self.next_process() {
            let last = self.resume(next);
            self.processes.others.push_back(last);
        }
        self.process.check_alarm(io);
        // A call that waited is made again and meets the signal there.
        if !std::mem::take(&mut self.process.waits) && self.process.deliverable().is_some() {
            self.processes.event = Some(Event::Signal);
        }
    }

    fn wait(&mut self, next: u64, io: &mut impl Io) -> Result<(), Stop> {
        self.process.check_alarm(io);
        while let Some((signal, cause)) = self.process.take_signal() {
            match self.process.action(signal) {
                Action::Handle => {
                    let number = self.cpu.registers[0] as u32;
                    let restarts = matches!(number, 0 | 1 | 19 | 20 | 40 | 61 | 247) && self.process.restarts(signal);
                    let part = self.process.interrupt(&self.cpu, &mut self.memory, &mut self.index, io);
                    if part != 0 { self.complete(next, part); }
                    else if !restarts { self.complete(next, -4); }
                    self.handle(signal, cause, None)?;
                    return self.deliver();
                }
                Action::Stop => return Err(Stop::Unsupported),
                _ => return self.end(signal),
            }
        }
        if self.processes.alone() { return Ok(()); }
        // One attempt costs one unit. More is progress.
        let moved = self.work.units.wrapping_sub(self.processes.seen) > 1;
        self.processes.idle = if moved { 0 } else { self.processes.idle + 1 };
        self.process.waits = true;
        self.turn(io);
        self.processes.seen = self.work.units;
        if self.processes.idle > self.processes.others.len() + 1 {
            // Everyone waits for time to pass. Let the host have it.
            self.processes.idle = 0;
            return Err(Stop::Budget);
        }
        if let Some(event) = self.processes.event.take() { return self.advance(event, io); }
        Ok(())
    }

    /// Act on every signal that is not blocked.
    fn deliver(&mut self) -> Result<(), Stop> {
        while let Some((signal, cause)) = self.process.take_signal() {
            match self.process.action(signal) {
                Action::Handle => self.handle(signal, cause, None)?,
                Action::Stop => return Err(Stop::Unsupported),
                _ => return self.end(signal),
            }
        }
        Ok(())
    }

    fn handle(&mut self, signal: u32, cause: Cause, fault: Option<(u64, u64)>) -> Result<(), Stop> {
        let entered = self.process.handle(signal, cause, fault, &mut self.cpu, &mut self.memory, &mut self.index);
        self.relink();
        if entered.is_err() { self.end(signals::SEGMENT) } else { Ok(()) }
    }

    /// Turn an exception into the signal Linux sends for it. The host
    /// learns directly of one that the first process does not handle.
    fn raise(&mut self, stop: &Stop) -> bool {
        if !self.environment.local() { return false; }
        let (signal, code, address, fault) = match *stop {
            Stop::Fault(f) => {
                let error = u64::from(f.present) | u64::from(f.access & crate::mem::WRITE != 0) << 1 | 4
                    | u64::from(f.access & crate::mem::EXECUTE != 0) << 4;
                (signals::SEGMENT, 1 + i32::from(f.present), f.address, Some((error, f.address)))
            }
            Stop::GeneralProtection => (signals::SEGMENT, 0x80, 0, None),
            Stop::DivideError => (8, 1, self.cpu.pc, None),
            Stop::FloatingPoint(_) => (8, 7, self.cpu.pc, None),
            Stop::InvalidOpcode => (4, 2, self.cpu.pc, None),
            _ => return false,
        };
        let handled = matches!(self.process.action(signal), Action::Handle) && !self.process.blocks(signal);
        if self.process.pid == ROOT && !handled { return false; }
        self.terminal = None;
        let result = if handled {
            self.handle(signal, Cause { code, body: [address, 0] }, fault)
        } else { self.end(signal) };
        result.is_ok()
    }

    /// The running process ends. Its parent learns of it, its children
    /// belong to the first process, and another process runs.
    fn end(&mut self, status: u32) -> Result<(), Stop> {
        let (pid, parent) = (self.process.pid, self.process.parent);
        if pid == ROOT {
            let stop = Stop::Exit(if status & 0x7f != 0 { 128 + (status & 0x7f) as u8 } else { (status >> 8) as u8 });
            self.terminal = Some(stop.clone());
            return Err(stop);
        }
        let all = &mut self.processes;
        for p in &mut all.others { if p.state.parent == pid { p.state.parent = ROOT; } }
        for p in &mut all.ended { if p.parent == pid { p.parent = ROOT; } }
        let signal = self.process.exit_signal;
        let mut keep = true;
        if let Some(p) = all.others.iter_mut().find(|p| p.state.pid == parent) {
            keep = signal != signals::CHILD || p.state.reaps();
            if signal != 0 { p.state.send(signal, child_cause(pid, status)); }
        }
        if keep { all.ended.push(Ended { pid, parent, group: self.process.group, status }); }
        let next = match all.others.iter().position(|p| p.memory.is_none() && p.state.borrower == pid) {
            Some(at) => {
                let mut lender = all.others.remove(at).unwrap();
                lender.state.space = std::mem::take(&mut self.process.space);
                lender
            }
            None => self.next_process().expect("the first process waits"),
        };
        drop(self.resume(next));
        if std::mem::take(&mut self.process.waits) { Ok(()) } else { self.deliver() }
    }

    fn call(&mut self, next: u64) -> Result<SyscallOutcome, Stop> {
        use SyscallOutcome::{Unsupported, Value};
        let r = self.cpu.registers;
        let [a, b, c, d, e] = [r[7], r[6], r[2], r[10], r[8]];
        const VFORK: u64 = 0x4100;
        Ok(match r[0] as u32 {
            318 => {
                const FLAGS: u64 = 7;
                if c & 0xffff_ffff & !FLAGS != 0 || c & 6 == 6 { return Ok(Value(-22)); }
                let (count, mut done) = (b.min(0x7fff_ffff), 0);
                let mut bytes = [0; 4096];
                while done < count {
                    let part = &mut bytes[..(count - done).min(4096) as usize];
                    self.processes.random.fill(part);
                    let copied = self.memory.write_file_prefix(a.wrapping_add(done), part, &mut self.index);
                    done += copied as u64;
                    if copied < part.len() { break; }
                }
                Value(if done == 0 && count != 0 { -14 } else { done as i64 })
            }
            15 => {
                if self.process.unhandle(&mut self.cpu, &mut self.memory, &mut self.index).is_err() {
                    self.end(signals::SEGMENT)?;
                } else { self.relink(); }
                SyscallOutcome::Resumed
            }
            24 => {
                self.complete(next, 0);
                if let Some(other) = self.next_process() {
                    let last = self.resume(other);
                    self.processes.others.push_back(last);
                    // Whoever runs now has not made a call.
                    if std::mem::take(&mut self.process.waits) { return Ok(SyscallOutcome::Yielded); }
                }
                SyscallOutcome::Resumed
            }
            56 => self.fork(next, a, b, c, d, e),
            57 => self.fork(next, u64::from(signals::CHILD), 0, 0, 0, 0),
            58 => self.fork(next, VFORK | u64::from(signals::CHILD), 0, 0, 0, 0),
            59 => self.execute(a, b, c)?,
            61 => {
                if c as u32 & !(0xe000_0000 | 3 | 8) != 0 { return Ok(Value(-22)); }
                let children = match a as i32 {
                    -1 => Children::Any,
                    0 => Children::Group(self.process.group),
                    n if n < 0 => Children::Group(n.wrapping_neg()),
                    n => Children::Pid(n),
                };
                let (pid, status) = match self.child_exit(children, c as u32) {
                    Ok(Some(result)) => result,
                    Ok(None) => return Ok(Value(0)),
                    Err(outcome) => return Ok(outcome),
                };
                let copied = (b == 0 || self.memory.copy_to_user(b, &status.to_le_bytes(), &mut self.index).is_ok())
                    && (d == 0 || self.memory.copy_to_user(d, &[0; 144], &mut self.index).is_ok());
                Value(if copied { i64::from(pid) } else { -14 })
            }
            247 => self.waitid(a as u32, b as i32, c, d as u32, e),
            62 => Value(self.kill(a as i32, b as u32)),
            200 => Value(if a as i32 <= 0 { -22 } else { self.kill(a as i32, b as u32) }),
            234 => Value(if a as i32 <= 0 || b as i32 <= 0 { -22 } else if a as u32 != b as u32 { -3 } else { self.kill(b as i32, c as u32) }),
            109 => {
                let me = self.process.pid;
                let pid = if a as i32 == 0 { me } else { a as i32 };
                let group = if b as i32 == 0 { pid } else { b as i32 };
                if group < 0 { return Ok(Value(-22)); }
                let known = group == pid || self.states().any(|s| s.group == group);
                let Some(s) = self.states_mut().find(|s| s.pid == pid && (pid == me || s.parent == me)) else { return Ok(Value(-3)) };
                if !known || s.session == pid && group != pid { return Ok(Value(-1)); }
                s.group = group;
                Value(0)
            }
            121 | 124 => {
                let pid = if a as i32 == 0 { self.process.pid } else { a as i32 };
                Value(self.states().find(|s| s.pid == pid).map_or(-3, |s| i64::from(if r[0] as u32 == 121 { s.group } else { s.session })))
            }
            112 => {
                let pid = self.process.pid;
                if self.states().any(|s| s.group == pid) { return Ok(Value(-1)); }
                (self.process.group, self.process.session) = (pid, pid);
                Value(i64::from(pid))
            }
            _ => Unsupported,
        })
    }

    /// Both wait calls observe the same children. WNOWAIT leaves the
    /// status for a later call. Only WNOHANG can return an empty result.
    fn child_exit(&mut self, children: Children, options: u32) -> Result<Option<(i32, u32)>, SyscallOutcome> {
        let mine = |pid, parent, group| parent == self.process.pid && match children {
            Children::Any => true,
            Children::Pid(id) => pid == id,
            Children::Group(id) => group == id,
        };
        let all = &mut self.processes;
        if let Some(at) = all.ended.iter().position(|p| mine(p.pid, p.parent, p.group)) {
            let Ended { pid, status, .. } = all.ended[at];
            if options & WNOWAIT == 0 { all.ended.remove(at); }
            Ok(Some((pid, status)))
        } else if !all.others.iter().any(|p| mine(p.state.pid, p.state.parent, p.state.group)) {
            Err(SyscallOutcome::Value(-10))
        } else if options & WNOHANG != 0 {
            Ok(None)
        } else {
            Err(SyscallOutcome::Again)
        }
    }

    fn waitid(&mut self, kind: u32, id: i32, info: u64, options: u32, usage: u64) -> SyscallOutcome {
        use SyscallOutcome::{Unsupported, Value};
        const WEXITED: u32 = 4;
        if options & !(WNOHANG | WEXITED | WNOWAIT | 2 | 8 | 0xe000_0000) != 0
            || options & (WEXITED | 2 | 8) == 0 { return Value(-22); }
        // Job control and pidfds are outside the process profile.
        if options & !(WNOHANG | WEXITED | WNOWAIT) != 0 { return Unsupported; }
        let children = match kind {
            0 => Children::Any,
            1 if id > 0 => Children::Pid(id),
            2 if id >= 0 => Children::Group(if id == 0 { self.process.group } else { id }),
            3 if id >= 0 => return Unsupported,
            _ => return Value(-22),
        };
        let (signal, cause) = match self.child_exit(children, options) {
            Err(outcome) => return outcome,
            Ok(None) => (0, Cause::default()),
            Ok(Some((pid, status))) => {
                if usage != 0 && self.memory.copy_to_user(usage, &[0; 144], &mut self.index).is_err() {
                    return Value(-14);
                }
                (signals::CHILD, child_cause(pid, status))
            }
        };
        // Linux permits a null siginfo pointer (glibc uses it after a
        // failed spawn). Otherwise only six fields of siginfo_t are set.
        if info != 0 {
            let [identity, status] = cause.body;
            for (off, word) in [(0, signal), (4, 0), (8, cause.code as u32),
                (16, identity as u32), (20, (identity >> 32) as u32), (24, status as u32)]
            {
                if self.memory.write(info.wrapping_add(off), 4, u64::from(word), &mut self.index).is_err() {
                    return Value(-14);
                }
            }
        }
        Value(0)
    }

    fn states(&self) -> impl Iterator<Item = &LinuxProcessState> {
        std::iter::once(&self.process).chain(self.processes.others.iter().map(|p| &p.state))
    }
    fn states_mut(&mut self) -> impl Iterator<Item = &mut LinuxProcessState> {
        std::iter::once(&mut self.process).chain(self.processes.others.iter_mut().map(|p| &mut p.state))
    }

    fn kill(&mut self, target: i32, signal: u32) -> i64 {
        if signal > 64 { return -22; }
        let (me, group) = (self.process.pid, self.process.group);
        let hit = |pid: i32, of: i32| match target {
            0 => of == group,
            -1 => pid != me && pid != ROOT,
            n if n < 0 => of == n.wrapping_neg(),
            n => pid == n,
        };
        let mut found = self.processes.ended.iter().any(|p| hit(p.pid, p.group));
        for s in self.states_mut().filter(|s| hit(s.pid, s.group)) {
            found = true;
            if signal != 0 { s.send(signal, Cause::from(0, me, 0)); }
        }
        if found { 0 } else { -3 }
    }

    fn fork(&mut self, next: u64, flags: u64, stack: u64, parent_tid: u64, child_tid: u64, tls: u64) -> SyscallOutcome {
        use SyscallOutcome::{Resumed, Unsupported, Value};
        const SHARED: u64 = 0x100;
        const LENT: u64 = 0x4000;
        const TLS: u64 = 0x8_0000;
        const PARENT_TID: u64 = 0x10_0000;
        const CLEAR_TID: u64 = 0x20_0000;
        const CHILD_TID: u64 = 0x100_0000;
        if flags & !(0xff | SHARED | LENT | TLS | PARENT_TID | CLEAR_TID | CHILD_TID | 0x40_0000) != 0
            || (flags & SHARED != 0) != (flags & LENT != 0)
            || !self.memory.local_read_scope() || self.acknowledged_enabled()
        {
            return Unsupported;
        }
        if flags & LENT == 0 && self.process.space.shared { return Unsupported; }
        if flags as u32 & 0xff > 64 { return Value(-22); }
        if self.processes.others.len() + 1 >= LIMIT { return Value(-11); }
        // The answers of getpid and its like stop being constant.
        self.recur = Default::default();
        self.compare_text();
        if self.processes.alone() { self.processes.diverged = self.memory.writable_text(); }
        let pid = self.processes.last_pid.max(ROOT) + 1;
        self.processes.last_pid = pid;

        let mut state = self.process.fork(pid);
        state.exit_signal = flags as u32 & 0xff;
        state.tid_address = if flags & CLEAR_TID != 0 { child_tid } else { 0 };
        self.complete(next, 0);
        let mut cpu = self.cpu.clone();
        if stack != 0 { cpu.registers[4] = stack; }
        if flags & TLS != 0 { cpu.fs_base = tls; }
        self.cpu.registers[0] = pid as u64;
        let id = (pid as u32).to_le_bytes();
        if flags & PARENT_TID != 0 { let _ = self.memory.copy_to_user(parent_tid, &id, &mut self.index); }

        if flags & LENT != 0 {
            state.space = std::mem::take(&mut self.process.space);
            self.process.borrower = pid;
            let parent = self.resume(Process { state, cpu, repeat_flags: None, memory: None });
            self.processes.others.push_back(parent);
            if flags & CHILD_TID != 0 { let _ = self.memory.copy_to_user(child_tid, &id, &mut self.index); }
        } else {
            let mut memory = self.memory.fork();
            state.space = self.process.space.fork(&memory);
            if flags & CHILD_TID != 0 { let _ = memory.copy_to_user(child_tid, &id, &mut self.index); }
            self.processes.others.push_front(Process { state, cpu, repeat_flags: None, memory: Some(memory) });
        }
        Resumed
    }

    /// A string array of the caller, or the error of reading it.
    fn strings(&self, mut at: u64, size: &mut usize) -> Result<Vec<Vec<u8>>, i64> {
        let mut list = Vec::new();
        while at != 0 {
            let mut address = self.memory.read(at, 8).map_err(|_| -14)?;
            if address == 0 { break; }
            let mut string = Vec::new();
            loop {
                let n = 4096 - (address as usize & 4095);
                let bytes = self.memory.bytes(address, n).map_err(|_| -14)?;
                let end = bytes.iter().position(|&b| b == 0);
                string.extend_from_slice(&bytes[..end.unwrap_or(n)]);
                if *size + string.len() > STRINGS || list.len() >= 4096 { return Err(-7); }
                if end.is_some() { break; }
                address += n as u64;
            }
            *size += string.len() + 9;
            list.push(string);
            at += 8;
        }
        Ok(list)
    }

    /// Start the program again in this process, or the interpreter that
    /// the first line of a script names.
    fn execute(&mut self, path: u64, argv: u64, envp: u64) -> Result<SyscallOutcome, Stop> {
        use SyscallOutcome::{Resumed, Unsupported, Value};
        let mut size = 0;
        let read = self.memory.pathname(path).and_then(|path| {
            Ok((path, self.strings(argv, &mut size)?, self.strings(envp, &mut size)?))
        });
        let (mut path, mut args, env) = match read { Ok(read) => read, Err(e) => return Ok(Value(e)) };
        if args.is_empty() { args.push(Vec::new()); }
        let mut program = None;
        for depth in 0.. {
            let script = match self.process.files.program(&path) {
                Ok(ProgramFile::Running) => break,
                Ok(ProgramFile::First) => { program = Some(0); break; }
                Ok(ProgramFile::Content { inode, bytes }) => {
                    program = self.processes.programs.of_file(inode);
                    if program.is_some() { break; }
                    bytes
                }
                Err(UNAVAILABLE) => return Ok(Unsupported),
                Err(e) => return Ok(Value(e)),
            };
            if script.starts_with(b"\x7fELF") { return Ok(Unsupported); }
            let Some(line) = script.strip_prefix(b"#!").and_then(|s| s.split(|&b| b == b'\n').next()) else { return Ok(Value(-8)) };
            let line = line.trim_ascii();
            let split = line.iter().position(|b| b" \t".contains(b)).unwrap_or(line.len());
            let (interpreter, rest) = (line[..split].to_vec(), line[split..].trim_ascii().to_vec());
            if interpreter.is_empty() { return Ok(Value(-8)); }
            if depth == 4 { return Ok(Value(-40)); }
            args.splice(..1, [Some(interpreter.clone()), (!rest.is_empty()).then_some(rest), Some(path)].into_iter().flatten());
            path = interpreter;
        }
        if self.acknowledged_enabled() { return Ok(Unsupported); }
        let program = program.unwrap_or(self.process.program);

        // From here on nothing is left to return to.
        let pid = self.process.pid;
        if let Some(lender) = self.processes.others.iter_mut().find(|p| p.memory.is_none() && p.state.borrower == pid) {
            let mut own = self.memory.fork();
            self.memory.exchange(&mut own);
            lender.memory = Some(own);
            lender.state.space = std::mem::take(&mut self.process.space);
        }
        // Its data has other pages now, and a process other than the first
        // may run code whose words were constant.
        self.processes.last_pid = self.processes.last_pid.max(ROOT);
        let loaded = self.load_program(program);
        self.process.execute(program, loaded.unwrap_or(0));
        let list: Vec<&[u8]> = args.iter().chain(&env).map(Vec::as_slice).collect();
        let random = self.processes.random.image();
        if loaded.is_err() || self.start_slices(args.len(), &list, random).is_err() {
            self.end(9)?;
            return Ok(Resumed);
        }
        self.followed = self.work.units + FOLLOWED;
        self.switched();
        Ok(Resumed)
    }
}
