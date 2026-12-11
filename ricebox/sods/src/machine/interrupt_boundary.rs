//! This feature tells the supervisor where a single known notification can
//! be considered. There is no controller, device mode, IRQ delivery, or host
//! clock. A periodic idempotent latch has a bounded straight-line scheduler;
//! the one-shot path remains an exact per-instruction reference.
use super::{IF, Machine, Step, StepMode, Stop};
use std::num::NonZeroU64;
mod periodic;
use periodic::Periodic;

#[derive(Clone, Copy)]
struct Token {
    id: u64,
    due: u64,
}

#[derive(Clone, Copy)]
enum Awaited {
    Scheduled(Token),
    Pending(u64),
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub(super) enum Outcome {
    Disabled = 0,
    Budget = 1,
    Offer = 2,
    PreciseFence = 3,
    ClockLimit = 4,
    MachineStop = 5,
    AwaitSupervisor = 6,
    NoticeLimit = 7,
}

pub(super) struct Boundary {
    now: u64,
    next_identity: u64,
    awaited: Option<Awaited>,
    timer: Option<Periodic>,
    notification: Option<u64>,
    #[cfg(feature = "protected-irq-boundary-meter")]
    offers: u64,
    issued: u32,
    retired: u32,
}
impl Boundary {
    fn new(now: u64) -> Self {
        Self {
            now,
            next_identity: 0,
            awaited: None,
            timer: None,
            notification: None,
            #[cfg(feature = "protected-irq-boundary-meter")]
            offers: 0,
            issued: 0,
            retired: 0,
        }
    }
    fn idle(&self) -> bool {
        self.awaited.is_none() && self.notification.is_none() && self.timer.is_none()
    }
    fn allocate(&mut self) -> Option<u64> {
        let id = self.next_identity.checked_add(1)?;
        self.next_identity = id;
        Some(id)
    }
    fn offer(&mut self, id: u64) {
        // Each offer has a distinct allocated identity; offers cannot overflow
        // their identity space and reading the slot does not allocate an ID.
        self.notification = Some(id);
        #[cfg(feature = "protected-irq-boundary-meter")]
        {
            self.offers += 1;
        }
    }
    fn arm(&mut self, due: u64) -> u64 {
        if !self.idle() {
            return 0;
        }
        let Some(id) = self.allocate() else {
            return 0;
        };
        self.awaited = Some(Awaited::Scheduled(Token { id, due }));
        id
    }
    /// Caller supplies the machine's actually reached boundary, not a
    /// predicted next retirement. Hold the stopped position until the
    /// supervisor takes the immutable one-shot notification.
    fn reached(&mut self, interruptible: bool) -> bool {
        if let Some(Awaited::Scheduled(token)) = self.awaited
            && token.due <= self.now
        {
            self.awaited = Some(Awaited::Pending(token.id));
        }
        if interruptible && let Some(Awaited::Pending(id)) = self.awaited {
            self.awaited = None;
            self.offer(id);
            return true;
        }
        false
    }
    pub(super) fn field(&self, which: u32) -> u64 {
        match which {
            0 => self.now,
            1 => self.issued.into(),
            2 => self.retired.into(),
            #[cfg(feature = "protected-irq-boundary-meter")]
            3 => self.offers,
            4 if self.notification.is_some() => 3,
            4 if self.timer.is_some() => self.timer.as_ref().map_or(0, Periodic::phase),
            4 => match self.awaited {
                Some(Awaited::Scheduled(_)) => 1,
                Some(Awaited::Pending(_)) => 2,
                None => 0,
            },
            _ => self.timer.as_ref().map_or(0, |timer| timer.value(which)),
        }
    }
}

impl Machine {
    pub(super) fn enable_irq_boundary(&mut self, now: u64) -> bool {
        if self.irq_boundary.is_some()
            || self.stop != Stop::Running
            || self.watch_window
            || self.dispatches != 0
        {
            return false;
        }
        self.irq_boundary = Some(Boundary::new(now));
        true
    }

    // Declining the opt-in profile must not silently drop a pending or
    // offered obligation. After real work it is not possible to reenable it
    // on this CPU and pretend a new retirement clock starts mid-guest.
    pub(super) fn leave_irq_boundary(&mut self) -> bool {
        if self.irq_boundary.as_ref().is_some_and(Boundary::idle) {
            self.irq_boundary = None;
            true
        } else {
            false
        }
    }

    pub(super) fn arm_irq_boundary(&mut self, due: u64) -> u64 {
        if self.stop != Stop::Running {
            return 0;
        }
        self.irq_boundary.as_mut().map_or(0, |b| b.arm(due))
    }

    pub(super) fn arm_periodic_boundary(&mut self, first: u64, period: u64) -> bool {
        let Some(b) = self.irq_boundary.as_mut() else {
            return false;
        };
        if self.stop != Stop::Running || !b.idle() || first < b.now {
            return false;
        }
        let Some(period) = NonZeroU64::new(period) else {
            return false;
        };
        b.timer = Some(Periodic::new(first, period));
        true
    }

    pub(super) fn disarm_periodic_boundary(&mut self) -> bool {
        let Some(b) = self.irq_boundary.as_mut() else {
            return false;
        };
        if b.notification.is_some() || !b.timer.as_ref().is_some_and(|t| t.removable(b.now)) {
            return false;
        }
        b.timer = None;
        true
    }

    pub(super) fn take_irq_boundary(&mut self) -> u64 {
        self.irq_boundary
            .as_mut()
            .and_then(|b| b.notification.take())
            .unwrap_or(0)
    }

    pub(super) fn drive_irq_boundary(&mut self, limit: u32, inspect_only: bool) -> Outcome {
        let Some(mut boundary) = self.irq_boundary.take() else {
            return Outcome::Disabled;
        };
        let result = self.drive_reached(&mut boundary, limit, inspect_only);
        self.irq_boundary = Some(boundary);
        result
    }

    fn drive_reached(&mut self, b: &mut Boundary, limit: u32, inspect_only: bool) -> Outcome {
        if self.stop != Stop::Running {
            return Outcome::MachineStop;
        }
        if limit == 0 && !inspect_only {
            return Outcome::Budget; // raw zero-grant no-op, including diagnostics
        }
        if b.notification.is_some() {
            return Outcome::AwaitSupervisor;
        }
        b.issued = 0;
        b.retired = 0;
        if let Some(mut timer) = b.timer.take() {
            let result = self.drive_periodic(b, &mut timer, limit);
            b.timer = Some(timer);
            return result;
        }
        loop {
            // A real boundary wins before budget or the next precise fence.
            if b.reached(self.cpu.flags & IF != 0 && !self.shadow) {
                return Outcome::Offer;
            }
            if b.issued >= limit {
                return Outcome::Budget;
            }
            if b.issued == 0 {
                self.dispatches = self.dispatches.saturating_add(1);
            }
            let space = b.now < u64::MAX;
            match self.step(StepMode::Boundary {
                space,
                prefix: false,
            }) {
                Step::Retired => {
                    b.issued += 1;
                    b.retired += 1;
                    // Positive virtual cost belongs to the committed instruction.
                    b.now += 1;
                }
                Step::AttemptedStop => {
                    b.issued += 1;
                    return Outcome::MachineStop;
                }
                Step::DecodeStop => return Outcome::MachineStop,
                Step::Fence => return Outcome::PreciseFence,
                Step::Clock => return Outcome::ClockLimit,
                Step::GateRetired => unreachable!("scalar drive has no grouped gates"),
            }
        }
    }
    /// Same reached-boundary policy as the one-shot reference, but event
    /// planning and elapsed time settle per committed prefix. There is no
    /// timer lookup in the ordinary instruction body.
    fn drive_periodic(&mut self, b: &mut Boundary, timer: &mut Periodic, limit: u32) -> Outcome {
        let mut attempted = false;
        loop {
            let enabled = self.cpu.flags & IF != 0;
            timer.advance(b.now);
            if enabled && !self.shadow && timer.pending() {
                let Some(id) = b.allocate() else {
                    return Outcome::NoticeLimit;
                };
                timer.consume();
                b.offer(id);
                return Outcome::Offer;
            }
            let remaining = limit - b.issued;
            if remaining == 0 {
                return Outcome::Budget;
            }
            let cap = timer.prefix(remaining, b.now, enabled, self.shadow);
            if !attempted {
                self.dispatches = self.dispatches.saturating_add(1);
                attempted = true;
            }
            // With a zero clock horizon a reached static fence still belongs
            // to the precise side. Classify this instruction but do not issue
            // a positive-cost action; the executor cannot retire it.
            if cap == 0 {
                debug_assert_eq!(b.now, u64::MAX);
                return match self.step(StepMode::Boundary {
                    space: false,
                    prefix: true,
                }) {
                    Step::Fence => Outcome::PreciseFence,
                    Step::Clock => Outcome::ClockLimit,
                    Step::DecodeStop => Outcome::MachineStop,
                    _ => unreachable!("no positive action fits this clock horizon"),
                };
            }

            let mut completed = 0;
            let result = loop {
                match self.step(StepMode::Boundary {
                    space: true,
                    prefix: true,
                }) {
                    Step::Retired => {
                        completed += 1;
                        if completed == cap {
                            break None;
                        }
                    }
                    Step::GateRetired => {
                        completed += 1;
                        break None; // reopen the scheduler at this actual retirement
                    }
                    Step::Fence => break Some((Outcome::PreciseFence, 0)),
                    Step::DecodeStop => break Some((Outcome::MachineStop, 0)),
                    Step::AttemptedStop => break Some((Outcome::MachineStop, 1)),
                    Step::Clock => unreachable!("ordinary prefix bounded by the clock"),
                }
            };

            b.now += u64::from(completed);
            b.retired += completed;
            b.issued += completed;
            if let Some((outcome, tried)) = result {
                b.issued += tried;
                // A concealed due event can be latched at the reached
                // boundary without issuing a supposed future retirement.
                timer.advance(b.now);
                return outcome;
            }
        }
    }
}
