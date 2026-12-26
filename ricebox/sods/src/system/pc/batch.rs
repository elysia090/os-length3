//! Fixed request boundary shared by native and Wasm machines. The checkpoint
//! owns architectural state. Translations and compiled bindings stay with the
//! machine and must prove their permissions again after rollback.
use super::{Board, Cpu, Engine, Environment, memory::Control};
use crate::mem::PAGE;

pub(super) const ROOT: usize = 1 << 30;
pub(super) const IO: usize = 2 << 30;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase { Boot, Ready, Running, Finished }

#[derive(Clone)]
pub(super) struct Checkpoint {
    board: Board,
    control: Control,
    cpu: Cpu,
    work: crate::exec::rules::Work,
}

impl Board {
    pub(crate) fn batch_enabled(&self) -> bool { self.batch.is_some() }

    /// A page lookup cannot fault, walk PTEs or set guest A/D bits.
    /// Return the physical byte only for a committed, immutable mapping.
    pub(crate) fn image_pc(&self, pc: u64) -> Option<u32> {
        self.batch?;
        let space = self.ram.0.borrow();
        let (base, len) = space.batch?;
        let frame = space.cached_page(pc, crate::mem::EXECUTE)?;
        let at = frame * PAGE + pc as usize % PAGE;
        (base..base + len).contains(&at).then_some(at as u32)
    }

    /// A TLB replacement must not erase an observation. The caller can
    /// select a plan by this identity but must check every mapping at bind.
    pub(crate) fn image_start(&self, pc: u64, h: crate::mem::index::SpanHandle,
                                index: &crate::mem::index::SpanIndex) -> Option<u32> {
        self.batch?;
        let source = index.page_source(h, pc)?;
        let (base, len) = self.ram.0.borrow().batch?;
        let at = source.frame as usize * PAGE + usize::from(source.offset);
        (base..base + len).contains(&at).then_some(at as u32)
    }

    pub(super) fn batch_signal(&mut self, port: u16) -> bool {
        self.batch = match (self.batch, port) {
            (Some(Phase::Boot), 0x502) => Some(Phase::Ready),
            (Some(Phase::Running), 0x502) if !self.prepared => {
                self.prepared = true;
                Some(Phase::Ready)
            }
            (Some(Phase::Running | Phase::Boot), 0x501) => Some(Phase::Finished),
            _ => return false,
        };
        true
    }
}

impl Engine {
    pub fn batch_ready(&self) -> bool {
        matches!(&self.environment, Environment::Guest(b) if b.batch == Some(Phase::Ready))
    }

    /// A stopped, unsuccessful request can be rolled back just like a
    /// completed one. Never cancel a pending compilation behind its owner.
    pub fn abandon_batch(&mut self) {
        if self.pending_request() == 0 && let Environment::Guest(b) = &mut self.environment
            && b.batch == Some(Phase::Running) {
            b.batch = Some(Phase::Finished);
        }
    }

    /// Give back everything the last request wrote. The next one starts
    /// from the same point and finds nothing left to restore.
    pub fn settle_batch(&mut self) {
        let Environment::Guest(b) = &mut self.environment else { return };
        if b.batch != Some(Phase::Finished) { return; }
        let Some(saved) = &b.checkpoint else { return };
        let mut mem = b.ram.0.borrow_mut();
        mem.roll_back(&saved.control);
        mem.pages.forget_copies();
    }

    /// Start one request at the guest's ready barrier. Returns the exact
    /// number of restored frames. Arguments are a NUL-terminated argv vector.
    ///
    /// Without `input` the program runs until it first looks at its input,
    /// which is the next ready barrier. There, a request supplies only the
    /// input: `args` is empty, and every later one restarts from there.
    pub fn submit_batch(&mut self, args: &[u8], input: Option<&[u8]>, seed: &[u8; 32]) -> Option<usize> {
        let prepared = matches!(&self.environment, Environment::Guest(b) if b.prepared);
        if prepared != args.is_empty() || prepared && input.is_none()
            || !prepared && (args.last() != Some(&0) || args.first() == Some(&0))
            || args.len() > 3840 || args.iter().filter(|&&c| c == 0).count() > 256
            || input.is_some_and(|data| data.len() > PAGE) {
            return None;
        }
        let Environment::Guest(b) = &mut self.environment else { return None };
        let ram = b.ram.clone();
        let mut mem = ram.0.borrow_mut();
        let (bytes, image) = mem.batch?;
        let count = match b.batch? {
            Phase::Ready => {
                mem.pages.checkpoint();
                b.checkpoint = Some(Box::new(Checkpoint {
                    board: (**b).clone(), control: mem.control.clone(),
                    cpu: self.cpu.clone(), work: self.work,
                }));
                self.replays.checkpoint(self.work.units);
                0
            }
            Phase::Finished => {
                let saved = b.checkpoint.take()?;
                let count = mem.roll_back(&saved.control);
                self.cpu.clone_from(&saved.cpu);
                self.replays.restart(self.work.units, self.work.promoted - saved.work.promoted);
                self.work = saved.work;
                **b = saved.board.clone();
                b.checkpoint = Some(saved);
                count
            }
            _ => return None,
        };
        let io = bytes + image;
        let data = input.unwrap_or(&[]);
        mem.put(io + 32, &(data.len() as u32).to_le_bytes());
        mem.put(io + 40, &u32::from(input.is_none()).to_le_bytes());
        mem.put(io + 44, &1u32.to_le_bytes());
        if !prepared {
            mem.put(io + 112, &(args.len() as u32).to_le_bytes());
            mem.put(io + 116, args);
        }
        mem.put(io + 3956, seed);
        mem.put(io + PAGE, data);
        b.batch = Some(Phase::Running);
        drop(mem);
        self.resume_batch();
        Some(count)
    }
}

impl Engine {
    /// Read a stopped request in one pass. The host supplies the offsets
    /// and sizes of all three buffers. Guest lengths never select a page.
    pub fn batch_output(&self) -> Option<(u8, Vec<u8>, Vec<u8>)> {
        let Environment::Guest(b) = &self.environment else { return None };
        if b.batch != Some(Phase::Finished) { return None; }
        let m = b.ram.0.borrow();
        let (ram, len) = m.batch?;
        let base = (ram + len) / PAGE;
        let header = m.pages.data(base);
        let field = |i: usize| u32::from_le_bytes(header[i..i+4].try_into().unwrap());
        if &header[..4] != b"SODS" || field(4) != 1 || field(8) != 0 || field(12) as usize != len
            || field(16) != 1 || field(20) & !0xff00 != 0 || field(28) != 0
            || field(32) as usize > PAGE || field(36) > field(32) || field(44) != 1
            || field(52) != 0 || field(68) != 0 {
            return None;
        }
        let output = m.pages.data(base + 2).get(..field(48) as usize)?;
        let errors = m.pages.data(base + 3).get(..field(64) as usize)?;
        Some(((field(20) >> 8) as u8, output.to_vec(), errors.to_vec()))
    }
}
