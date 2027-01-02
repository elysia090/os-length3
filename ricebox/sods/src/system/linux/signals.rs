//! Signals of one process: what is pending, what a handler finds on its
//! stack, and how it returns. The frame has the layout of x86-64 Linux.
use super::syscalls::LinuxProcessState;
use crate::{arch::x86::Cpu, exec::Io, mem::{Memory, index::SpanIndex}};

pub(crate) const CHILD: u32 = 17;
pub(crate) const PIPE: u32 = 13;
pub(crate) const ALARM: u32 = 14;
pub(crate) const SEGMENT: u32 = 11;
const RESTORER: u64 = 0x0400_0000;
const ONSTACK: u64 = 0x0800_0000;
const RESTART: u64 = 0x1000_0000;
const NODEFER: u64 = 0x4000_0000;
const RESETHAND: u64 = 0x8000_0000;
const AUTODISARM: u32 = 1 << 31;
/// Return address, ucontext and siginfo.
const FRAME: u64 = 8 + CONTEXT as u64 + 128;
const CONTEXT: usize = 304;
/// The order of the registers in a sigcontext, by their machine numbers.
const ORDER: [usize; 16] = [8, 9, 10, 11, 12, 13, 14, 15, 7, 6, 5, 3, 2, 0, 1, 4];
/// The flags a program can change.
const FLAGS: u64 = 0x24_0dd5;

/// The part of a siginfo behind its number.
#[derive(Clone, Copy, Default)]
pub(crate) struct Cause {
    pub code: i32,
    pub body: [u64; 2],
}
impl Cause {
    pub(crate) fn from(code: i32, pid: i32, status: i32) -> Self {
        Self { code, body: [pid as u32 as u64 | 65534 << 32, status as u32 as u64] }
    }
}

pub(crate) enum Action { Ignore, End, Stop, Handle }

impl LinuxProcessState {
    pub(crate) fn action(&self, signal: u32) -> Action {
        match (self.signal_actions[signal as usize][0], signal) {
            (0, 17 | 18 | 23 | 28) | (1, _) => Action::Ignore,
            (0, 19..=22) => Action::Stop,
            (0, _) => Action::End,
            _ => Action::Handle,
        }
    }
    pub(crate) fn send(&mut self, signal: u32, cause: Cause) {
        let bit = 1 << (signal - 1);
        if self.pending & bit != 0 || self.signal_mask & bit == 0 && matches!(self.action(signal), Action::Ignore) { return; }
        self.pending |= bit;
        self.causes.push((signal, cause));
    }
    /// The next signal that has an effect now.
    pub(crate) fn deliverable(&self) -> Option<u32> {
        let ready = self.pending & !self.signal_mask;
        (ready != 0).then(|| ready.trailing_zeros() + 1)
    }
    pub(crate) fn take_signal(&mut self) -> Option<(u32, Cause)> {
        while let Some(signal) = self.deliverable() {
            self.pending &= !(1 << (signal - 1));
            let at = self.causes.iter().position(|c| c.0 == signal);
            let cause = at.map_or_else(Cause::default, |at| self.causes.remove(at).1);
            if !matches!(self.action(signal), Action::Ignore) { return Some((signal, cause)); }
        }
        None
    }
    pub(crate) fn restarts(&self, signal: u32) -> bool { self.signal_actions[signal as usize][1] & RESTART != 0 }
    /// Would the parent want to know of its child's end?
    pub(crate) fn reaps(&self) -> bool {
        let [handler, flags, ..] = self.signal_actions[CHILD as usize];
        handler != 1 && flags & 2 == 0
    }
    /// The alarm clock has rung.
    pub(crate) fn check_alarm(&mut self, io: &mut impl Io) {
        if let Some(due) = self.alarm && io.clock(1).is_some_and(|now| (now.seconds, now.nanoseconds) >= due) {
            self.alarm = None;
            self.send(ALARM, Cause { code: 0x80, ..Cause::default() });
        }
    }

    /// Enter the handler. The state it interrupts is on its stack, with the
    /// mask that its return restores.
    pub(crate) fn handle(
        &mut self, signal: u32, cause: Cause, fault: Option<(u64, u64)>,
        cpu: &mut Cpu, memory: &mut Memory, index: &mut SpanIndex,
    ) -> Result<(), ()> {
        let row = &mut self.signal_actions[signal as usize];
        let [handler, flags, restorer, mask] = *row;
        if flags & RESTORER == 0 { return Err(()); }
        if flags & RESETHAND != 0 { row[0] = 0; }
        let (base, stack_flags, size) = self.signal_stack;
        let sp = cpu.registers[4];
        let inside = sp.wrapping_sub(base).wrapping_sub(1) < size;
        let top = if flags & ONSTACK != 0 && size != 0 && !inside { base + size } else { sp.wrapping_sub(128) };
        let fp = top.wrapping_sub(512) & !63;
        let frame = (fp.wrapping_sub(FRAME) & !15).wrapping_sub(8);
        cpu.fx_state(memory, index, fp, false, 16).map_err(|_| ())?;

        let mut bytes = [0u8; FRAME as usize];
        let mut put = |at: usize, value: u64| bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        put(0, restorer);
        put(8, 6); // The stack segment below is valid and to be restored.
        put(24, base);
        put(32, u64::from(stack_flags));
        put(40, size);
        for (i, r) in ORDER.into_iter().enumerate() { put(48 + i * 8, cpu.registers[r]); }
        put(48 + 128, cpu.pc);
        put(48 + 136, cpu.flags);
        put(48 + 144, 0x33 | 0x2b << 48);
        let old = self.saved_mask.take().unwrap_or(self.signal_mask);
        if let Some((error, address)) = fault {
            put(48 + 152, error);
            put(48 + 160, 14);
            put(48 + 176, address);
        }
        put(48 + 168, old);
        put(48 + 184, fp);
        put(8 + CONTEXT - 8, old);
        let info = 8 + CONTEXT;
        put(info, u64::from(signal));
        put(info + 8, cause.code as u32 as u64);
        put(info + 16, cause.body[0]);
        put(info + 24, cause.body[1]);
        memory.copy_to_user(frame, &bytes, index).map_err(|_| ())?;

        if stack_flags & AUTODISARM != 0 { self.signal_stack = (0, 2, 0); }
        self.signal_mask |= mask | if flags & NODEFER == 0 { 1 << (signal - 1) } else { 0 };
        cpu.registers[7] = u64::from(signal);
        cpu.registers[6] = frame + info as u64;
        cpu.registers[2] = frame + 8;
        cpu.registers[0] = 0;
        cpu.registers[4] = frame;
        cpu.flags &= !(1 << 8 | 1 << 10 | 1 << 16);
        cpu.pc = handler;
        Ok(())
    }

    /// `rt_sigreturn`: the handler's return address left the stack pointer
    /// at the saved context.
    pub(crate) fn unhandle(&mut self, cpu: &mut Cpu, memory: &mut Memory, index: &mut SpanIndex) -> Result<(), ()> {
        let bytes = memory.block::<CONTEXT>(cpu.registers[4]).map_err(|_| ())?;
        let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        let fp = word(40 + 184);
        if fp != 0 { cpu.fx_state(memory, index, fp, true, 16).map_err(|_| ())?; }
        for (i, r) in ORDER.into_iter().enumerate() { cpu.registers[r] = word(40 + i * 8); }
        cpu.pc = word(40 + 128);
        cpu.flags = cpu.flags & !FLAGS | word(40 + 136) & FLAGS;
        self.signal_stack = (word(16), word(24) as u32, word(32));
        self.signal_mask = word(CONTEXT - 8) & !(1 << 8 | 1 << 18);
        Ok(())
    }
}
