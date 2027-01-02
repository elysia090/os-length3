//! Loops the dispatcher itself keeps returning to. No compiled region
//! holds them: a jump table's arms were compiled alone, an instruction
//! has no generated form, or a system call ends each lap. The dispatcher
//! counts its arrivals; an address that recurs often is followed for a
//! lap to find the loop's head, and complete laps advance from there.
use super::cells::Whole;
use crate::exec::{Engine, Environment, PaidWork};

const SLOTS: usize = 256;
/// Arrivals before an address is followed.
const DUE: u32 = 256;
/// Instructions one attempt may follow.
const STEPS: usize = 1 << 12;
/// Loop heads kept, with their proofs.
const HEADS: usize = 16;

#[derive(Clone, Copy, Default)]
struct Slot {
    pc: u64,
    count: u32,
    due: u32,
}

pub(crate) struct Recur {
    slots: [Slot; SLOTS],
    heads: Vec<Head>,
    /// The head being walked to, and the steps left to reach it.
    seek: Option<(u64, u32)>,
    /// The address whose arrivals led to the last head.
    from: u64,
    /// The next arrival is the start of a grant. The host chose it, not
    /// a loop, so it counts only where laps already advance.
    pub(in crate::exec) granted: bool,
}

impl Default for Recur {
    fn default() -> Self { Self { slots: [Slot::default(); SLOTS], heads: Vec::new(), seek: None, from: 0, granted: false } }
}

impl Recur {
    /// Does this arrival deserve a look? One address owns a slot until
    /// others have arrived there as often.
    #[inline]
    fn arrive(&mut self, pc: u64) -> bool {
        let granted = std::mem::take(&mut self.granted);
        let slot = &mut self.slots[(pc ^ pc >> 8) as usize % SLOTS];
        if granted && (slot.pc != pc || slot.due != 1) { return false; }
        if slot.pc != pc {
            if slot.count > 0 { slot.count -= 1; } else { *slot = Slot { pc, count: 0, due: DUE }; }
            return false;
        }
        slot.count += 1;
        slot.count >= slot.due
    }

    /// The next look comes after as many arrivals again.
    fn postpone(&mut self, pc: u64) {
        let slot = &mut self.slots[(pc ^ pc >> 8) as usize % SLOTS];
        if slot.pc == pc {
            slot.count = 0;
            slot.due = slot.due.saturating_mul(2);
        }
    }

    /// A loop that advanced is looked at on its next arrival.
    fn advanced(&mut self, pc: u64) {
        for pc in [pc, self.from] {
            let slot = &mut self.slots[(pc ^ pc >> 8) as usize % SLOTS];
            if slot.pc == pc { slot.due = 1; }
        }
    }
}

struct Head {
    pc: u64,
    laps: Whole,
    /// How often its laps advanced. A loop that keeps ending may lie
    /// inside another.
    wins: u32,
    /// The head of a loop around it, once known.
    around: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Ordinary,
    Seeking,
    Advanced,
}

impl Engine {
    #[inline]
    pub(in crate::exec) fn run_recurring(&mut self, left: &mut u32) -> Step {
        let pc = self.cpu.pc;
        if self.recur.seek.is_none() && !self.recur.arrive(pc) { return Step::Ordinary; }
        self.recurring(pc, left)
    }

    // Complete laps end where they began, so a link or a queued entry, at
    // this address or another, means what it did.
    fn may_recur(&self) -> bool {
        self.can_group() && self.entry_proof == crate::exec::EntryProofState::Off
    }

    #[cold]
    #[inline(never)]
    fn recurring(&mut self, pc: u64, left: &mut u32) -> Step {
        if matches!(self.environment, Environment::Delegated) || !self.may_recur() {
            self.recur.seek = None;
            return Step::Ordinary;
        }
        let local = self.environment.local() && !self.acknowledged_enabled() && !self.processes.forked();
        let call = |n: u32| if local { crate::system::linux::syscalls::LinuxProcessState::constant(n) } else { None };
        match self.recur.seek {
            Some((head, _)) if head == pc => self.recur.seek = None,
            Some((_, 0)) => {
                self.recur.seek = None;
                return Step::Ordinary;
            }
            Some((head, n)) => {
                self.recur.seek = Some((head, n - 1));
                return Step::Seeking;
            }
            None if self.recur.heads.iter().any(|h| h.pc == pc) => {
                self.recur.from = pc;
                // The loop around it is solved and waited only for a grant.
                let limit = self.execution_limit(*left);
                let around = self.recur.heads.iter().find(|h| h.pc == pc).and_then(|h| h.around);
                if let Some(around) = around && self.recur.heads.iter().any(|h| h.pc == around && h.laps.waited(limit)) {
                    self.recur.seek = Some((around, STEPS as u32));
                    return Step::Seeking;
                }
                let head = self.recur.heads.iter_mut().find(|h| h.pc == pc).unwrap();
                if head.wins >= 4 && head.wins.is_power_of_two() {
                    head.wins += 1;
                    if let Some(outside) = Whole::outside(&self.cpu, &self.memory, &call, STEPS) {
                        head.around = Some(outside);
                        self.recur.seek = Some((outside, STEPS as u32));
                        return Step::Seeking;
                    }
                }
            }
            None => {
                self.recur.from = pc;
                let Some(head) = Whole::head(&self.cpu, &self.memory, &call, STEPS) else {
                    self.recur.postpone(pc);
                    return Step::Ordinary;
                };
                if head != pc {
                    // Whatever the head yields, this address waits.
                    self.recur.postpone(pc);
                    self.recur.seek = Some((head, STEPS as u32));
                    return Step::Seeking;
                }
            }
        }
        let limit = self.execution_limit(*left);
        let at = match self.recur.heads.iter().position(|h| h.pc == pc) {
            Some(at) => at,
            None => {
                if self.recur.heads.len() == HEADS { self.recur.heads.remove(0); }
                self.recur.heads.push(Head { pc, laps: Whole::new(pc, STEPS), wins: 0, around: None });
                self.recur.heads.len() - 1
            }
        };
        let done = self.recur.heads[at].laps.apply(&mut self.cpu, &mut self.memory, &mut self.index, &call, limit);
        let wanted = self.recur.heads[at].laps.wanted();
        if wanted != 0 { self.code.wanted.set(wanted); }
        let Some((paid, last)) = done else {
            if wanted == 0 { self.recur.postpone(pc); }
            return Step::Ordinary;
        };
        self.recur.advanced(pc);
        self.recur.heads[at].wins += 1;
        PaidWork::completed(paid).record(left, &mut self.work);
        self.work.compiled_retired += u64::from(paid);
        self.window.graph.compiled_exit(last, self.cpu.pc);
        Step::Advanced
    }
}
