//! Virtio devices on a PCI bus, in the port-mapped layout every Linux
//! driver accepts. This file owns the bus and the queues. What a device
//! does with a request is the host's: it takes the request's bytes and
//! answers now or later. Device memory is ordinary RAM, so no guest access
//! traps except the port writes that announce new requests.
use super::{Board, Engine, Environment, memory::Space};
use crate::{arch::x86::decode::Width, mem::PAGE};

/// Kind 1 is a network card, 2 a disk, 3 a console, 9 a file server.
#[derive(Clone)]
pub struct Device {
    kind: u32,
    features: u32,
    accepted: u32,
    config: Vec<u8>,
    queues: Vec<Queue>,
    selected: u16,
    status: u8,
    interrupt: u8,
    command: u16,
    base: u16,
    sizing: bool,
}

#[derive(Clone, Default)]
struct Queue {
    size: u16,
    frame: u32,
    seen: u16,
    used: u16,
    kicked: bool,
    /// Requests the host holds. A saved machine hands them out again.
    held: Vec<u16>,
}

/// A request in guest order: its bytes, then room for an answer.
pub struct Request {
    pub device: u32,
    pub queue: u32,
    pub token: u32,
    pub room: u32,
    pub bytes: Vec<u8>,
}

const SPACE: u16 = 256;
const FIRST: u16 = 0xc000;
const CONFIG: usize = 20;
/// Interrupt lines no other board device uses.
const LINES: [u8; 3] = [5, 6, 7];
const NEXT: u16 = 1;
const WRITABLE: u16 = 2;
/// A chain may not make the host allocate without bound.
const LARGEST: usize = 4 << 20;

impl Device {
    pub fn new(kind: u32, features: u32, sizes: &[u16], config: &[u8]) -> Option<Self> {
        let usable = |n: &u16| n.is_power_of_two() && *n <= 1024;
        if !matches!(kind, 1 | 2 | 3 | 9) || sizes.is_empty() || sizes.len() > 8 || !sizes.iter().all(usable)
            || config.len() > SPACE as usize - CONFIG { return None; }
        Some(Self {
            kind, features, accepted: 0, config: config.to_vec(),
            queues: sizes.iter().map(|&size| Queue { size, ..Queue::default() }).collect(),
            selected: 0, status: 0, interrupt: 0, command: 0, base: 0, sizing: false,
        })
    }

    fn reset(&mut self) {
        (self.accepted, self.selected, self.status, self.interrupt) = (0, 0, 0, 0);
        for q in &mut self.queues { *q = Queue { size: q.size, ..Queue::default() }; }
    }

    fn identity(&self, line: u8, at: u16) -> u32 {
        let legacy = match self.kind { 1 => 0, 2 => 1, 3 => 3, _ => 9 };
        let class = match self.kind { 1 => 0x0200, 2 => 0x0100, 3 => 0x0780, _ => 0x0002 };
        match at {
            0x00 => 0x1000_1af4 + (legacy << 16),
            0x04 => u32::from(self.command),
            0x08 => class << 16,
            0x10 if self.sizing => u32::from(!(SPACE - 1)) | 0xffff_0001,
            0x10 => u32::from(self.base) | 1,
            0x2c => self.kind << 16 | 0x1af4,
            0x3c => 0x100 | u32::from(line),
            _ => 0,
        }
    }

    fn register(&mut self, at: usize, width: usize, out: Option<u32>) -> u32 {
        let count = self.queues.len() as u16;
        let queue = self.queues.get_mut(usize::from(self.selected));
        match (at, width, out) {
            (0, 4, None) => self.features,
            (4, 4, None) => self.accepted,
            (4, 4, Some(v)) => { self.accepted = v & self.features; 0 }
            (8, 4, None) => queue.map_or(0, |q| q.frame),
            (8, 4, Some(frame)) => {
                if let Some(q) = queue { *q = Queue { size: q.size, frame, ..Queue::default() }; }
                0
            }
            (12, 2, None) => queue.map_or(0, |q| q.size.into()),
            (14, 2, None) => self.selected.into(),
            (14, 2, Some(v)) => { self.selected = v as u16; 0 }
            (16, 2, Some(v)) if v < u32::from(count) => { self.queues[v as usize].kicked = true; 0 }
            (18, 1, None) => self.status.into(),
            (18, 1, Some(0)) => { self.reset(); 0 }
            (18, 1, Some(v)) => { self.status = v as u8; 0 }
            // Reading the cause of an interrupt withdraws it.
            (19, 1, None) => std::mem::take(&mut self.interrupt).into(),
            (_, _, None) if at >= CONFIG => {
                (0..width).fold(0, |v, i| {
                    v | u32::from(self.config.get(at - CONFIG + i).copied().unwrap_or(0)) << (8 * i)
                })
            }
            _ => 0,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Bus {
    devices: Vec<Device>,
    address: u32,
    /// Lines with a cause the interrupt controller has not seen.
    pub(super) raised: u8,
}

impl Bus {
    fn attach(&mut self, mut device: Device) -> bool {
        if self.devices.len() == 16 { return false; }
        // Firmware leaves every device decoding its ports and bus mastering.
        device.base = FIRST + SPACE * self.devices.len() as u16;
        device.command = 5;
        self.devices.push(device);
        true
    }
    fn line(index: usize) -> u8 { LINES[index % LINES.len()] }

    fn interrupt(&mut self, index: usize, cause: u8) {
        self.devices[index].interrupt |= cause;
        self.raised |= 1 << Self::line(index);
    }

    /// PCI configuration mechanism 1, and the ports of the devices.
    /// `None`: no device owns this port.
    pub(super) fn access(&mut self, port: u16, width: Width, out: Option<u32>) -> Option<u32> {
        let bytes = width.bits() as usize / 8;
        match port {
            0xcf8 if width == Width::Dword => {
                if let Some(value) = out { self.address = value & 0x80ff_fffc; }
                Some(self.address)
            }
            0xcfc..=0xcff if usize::from(port) + bytes <= 0xd00 => {
                let shift = 8 * u32::from(port - 0xcfc);
                let at = (self.address & 0xfc) as u16;
                let slot = (self.address >> 8 & 0xffff) as usize;
                let all = width.mask() as u32;
                if self.address >> 31 == 0 || slot % 8 != 0 || self.devices.is_empty() || slot / 8 > self.devices.len() {
                    return Some(all);
                }
                let Some(index) = (slot / 8).checked_sub(1) else {
                    // The bridge between the processor and the bus.
                    return Some(match at { 0 => 0x1237_8086, 8 => 0x0600_0000, _ => 0 } >> shift & all);
                };
                let device = &mut self.devices[index];
                let Some(value) = out else { return Some(device.identity(Self::line(index), at) >> shift & all) };
                match (at, shift, bytes) {
                    (4, 0, 2 | 4) => device.command = value as u16 & 0x405,
                    (0x10, 0, 4) => {
                        device.sizing = value == u32::MAX;
                        if !device.sizing { device.base = value as u16 & !(SPACE - 1); }
                    }
                    _ => {}
                }
                Some(0)
            }
            _ => {
                let device = self.devices.iter_mut().find(|d| d.command & 1 != 0 && port & !(SPACE - 1) == d.base)?;
                Some(device.register(usize::from(port - device.base), bytes, out))
            }
        }
    }

    pub(super) fn waiting(&self) -> bool {
        self.devices.iter().any(|d| d.queues.iter().any(|q| q.kicked))
    }
}

// The three parts of a ring in the one layout this transport knows.
struct Ring { size: u16, base: usize }
impl Ring {
    fn of(q: &Queue, space: &Space) -> Option<Self> {
        let base = q.frame as usize * PAGE;
        let ring = Self { size: q.size, base };
        (q.frame != 0 && ring.used() + 6 + 8 * usize::from(q.size) <= limit(space)).then_some(ring)
    }
    fn available(&self) -> usize { self.base + 16 * usize::from(self.size) }
    fn used(&self) -> usize { (self.available() + 6 + 2 * usize::from(self.size)).next_multiple_of(PAGE) }

    /// Visit the chain at `head`: address, length and whether the device writes it.
    fn chain(&self, space: &Space, head: u16, mut visit: impl FnMut(usize, usize, bool)) -> Option<()> {
        let mut at = head;
        for _ in 0..self.size {
            if at >= self.size { return None; }
            let d = self.base + 16 * usize::from(at);
            let address = usize::try_from(number(space, d, 8)).ok()?;
            let length = number(space, d + 8, 4) as usize;
            let flags = number(space, d + 12, 2) as u16;
            if address.checked_add(length)? > limit(space) { return None; }
            visit(address, length, flags & WRITABLE != 0);
            if flags & NEXT == 0 { return Some(()); }
            at = number(space, d + 14, 2) as u16;
        }
        None
    }
}

fn limit(space: &Space) -> usize { space.batch.map_or(space.pages.state.len() * PAGE, |(ram, _)| ram) }
fn number(space: &Space, at: usize, bytes: usize) -> u64 {
    (0..bytes).fold(0, |v, i| v | u64::from(space.byte((at + i) as u64).unwrap_or(0)) << (8 * i))
}
fn take(space: &Space, mut at: usize, mut n: usize, out: &mut Vec<u8>) {
    while n != 0 {
        let part = n.min(PAGE - at % PAGE);
        out.extend_from_slice(&space.pages.data(at / PAGE)[at % PAGE..][..part]);
        (at, n) = (at + part, n - part);
    }
}

impl Engine {
    fn guest(&mut self) -> Option<&mut Board> {
        match &mut self.environment { Environment::Guest(b) => Some(b), _ => None }
    }

    pub fn attach_device(&mut self, device: Device) -> bool {
        self.guest().is_some_and(|b| b.ports.bus.attach(device))
    }

    /// The next request the guest announced, in the order of each queue.
    pub fn device_request(&mut self) -> Option<Request> {
        let b = self.guest()?;
        let space = b.ram.0.borrow();
        for (index, device) in b.ports.bus.devices.iter_mut().enumerate() {
            for (n, q) in device.queues.iter_mut().enumerate().filter(|(_, q)| q.kicked) {
                if let Some(ring) = Ring::of(q, &space) {
                    let available = ring.available();
                    while q.seen != number(&space, available + 2, 2) as u16 {
                        let head = number(&space, available + 4 + 2 * usize::from(q.seen % q.size), 2) as u16;
                        q.seen = q.seen.wrapping_add(1);
                        let (mut length, mut room) = (0usize, 0usize);
                        let sound = !q.held.contains(&head) && ring.chain(&space, head, |_, n, w| {
                            *if w { &mut room } else { &mut length } += n;
                        }).is_some();
                        // A driver that breaks its own ring gets no answer.
                        if !sound || length.max(room) > LARGEST { continue; }
                        let mut bytes = Vec::with_capacity(length);
                        ring.chain(&space, head, |at, n, w| if !w { take(&space, at, n, &mut bytes); });
                        q.held.push(head);
                        return Some(Request {
                            device: index as u32, queue: n as u32, token: head.into(), room: room as u32, bytes,
                        });
                    }
                }
                q.kicked = false;
            }
        }
        None
    }

    /// Answer a held request. `false`: the guest withdrew it by a reset, or
    /// the answer does not fit.
    pub fn device_reply(&mut self, device: u32, queue: u32, token: u32, mut bytes: &[u8]) -> bool {
        let Some(b) = self.guest() else { return false };
        let ram = b.ram.clone();
        let mut space = ram.0.borrow_mut();
        let bus = &mut b.ports.bus;
        let Some(q) = bus.devices.get_mut(device as usize).and_then(|d| d.queues.get_mut(queue as usize)) else { return false };
        let Some(place) = q.held.iter().position(|&h| u32::from(h) == token) else { return false };
        let Some(ring) = Ring::of(q, &space) else { return false };
        let (mut parts, mut room) = (Vec::new(), 0);
        if ring.chain(&space, token as u16, |at, n, w| if w { room += n; parts.push((at, n)); }).is_none()
            || bytes.len() > room { return false; }
        q.held.remove(place);
        let length = bytes.len() as u32;
        for (at, n) in parts {
            let (now, rest) = bytes.split_at(n.min(bytes.len()));
            space.put(at, now);
            bytes = rest;
        }
        let used = ring.used();
        let entry = used + 4 + 8 * usize::from(q.used % q.size);
        space.put(entry, &token.to_le_bytes());
        space.put(entry + 4, &length.to_le_bytes());
        q.used = q.used.wrapping_add(1);
        space.put(used + 2, &q.used.to_le_bytes());
        let silent = number(&space, ring.available(), 2) & 1 != 0;
        if !silent { bus.interrupt(device as usize, 1); }
        true
    }

    /// Change what a device says of itself, and tell its driver.
    pub fn device_config(&mut self, device: u32, at: u32, bytes: &[u8]) -> bool {
        let Some(b) = self.guest() else { return false };
        let bus = &mut b.ports.bus;
        let Some(to) = bus.devices.get_mut(device as usize)
            .and_then(|d| d.config.get_mut(at as usize..(at as usize).checked_add(bytes.len())?)) else { return false };
        to.copy_from_slice(bytes);
        bus.interrupt(device as usize, 3);
        true
    }

    /// A resumed machine has a new host. It is handed what the last one held.
    pub fn device_restart(&mut self) {
        let Some(b) = self.guest() else { return };
        let ram = b.ram.clone();
        let mut space = ram.0.borrow_mut();
        for q in b.ports.bus.devices.iter_mut().flat_map(|d| &mut d.queues) {
            let Some(ring) = Ring::of(q, &space) else { continue };
            // The driver never rereads a slot it filled before it has all
            // of them back, so the slots before `seen` are free to refill.
            for head in std::mem::take(&mut q.held).into_iter().rev() {
                q.seen = q.seen.wrapping_sub(1);
                space.put(ring.available() + 4 + 2 * usize::from(q.seen % q.size), &head.to_le_bytes());
            }
            q.kicked = true;
        }
    }

    /// The machine follows a real clock: idle time is the host's to pass.
    /// `epoch` is the wall time at power-on, in seconds since 2000.
    pub fn follow_clock(&mut self, epoch: u64) -> bool {
        const FASTER: u8 = 4;
        let Some(b) = self.guest() else { return false };
        if !std::mem::replace(&mut b.live, true) { b.ports.set_clock(FASTER, epoch); }
        self.cpu.clock = FASTER;
        true
    }

    /// Of a live machine: units until something is due by itself, and
    /// `u64::MAX` for never; none while it has work. `None` if it is dead:
    /// halted where no interrupt can wake it.
    pub fn idle(&mut self) -> Option<u64> {
        let now = self.work.units;
        let flags = self.cpu.flags;
        let b = self.guest()?;
        if !b.live || b.halted && !b.accepts_interrupts(flags) { return None; }
        if !b.halted || b.ports.next(now).is_some() { return Some(0); }
        Some(b.ports.deadline().map_or(u64::MAX, |at| at.saturating_sub(now)))
    }

    /// Time that passed without the processor working.
    pub fn elapse(&mut self, units: u64) {
        if self.guest().is_some_and(|b| b.live) { self.work.units = self.work.units.saturating_add(units); }
    }
}
