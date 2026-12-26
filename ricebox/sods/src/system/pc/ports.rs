//! PC ports. The UARTs and the virtio bus connect to the host. Polling reads
//! and writes are CPU effects, never Linux process reads or writes.
use crate::{
    exec::{Engine, Environment, Stop},
    arch::x86::decode::Width,
};
use std::collections::VecDeque;

/// First port and interrupt line of each serial line.
const SERIAL: [(u16, u8); 2] = [(0x3f8, 4), (0x2f8, 3)];

#[derive(Default, Clone)]
pub(super) struct Ports {
    pic: [super::pic::Pic; 2],
    serial_irq: [bool; 2],
    post: u8,
    rtc: super::rtc::Rtc,
    timer: super::timer::Timer,
    pub(super) bus: super::virtio::Bus,
    serial: [Uart; 2],
}

#[derive(Default, Clone)]
struct Uart {
    divisor: [u8; 2],
    enable: u8,
    line: u8,
    modem: u8,
    scratch: u8,
    fifo: bool,
    tx_irq: bool,
    rx: VecDeque<u8>,
    tx: VecDeque<u8>,
}

impl Ports {
    fn update(&mut self, cycles: u64) {
        if self.timer.edge(cycles) {
            self.pic[0].raise(0);
        }
        for ((uart, last), (_, line)) in self.serial.iter().zip(&mut self.serial_irq).zip(SERIAL) {
            let irq = uart.modem & 8 != 0 && uart.interrupt() != 1;
            if irq && !*last {
                self.pic[0].raise(line);
            }
            *last = irq;
        }
        if self.bus.raised != 0 {
            let lines = std::mem::take(&mut self.bus.raised);
            for line in 0..8 {
                if lines >> line & 1 != 0 { self.pic[0].raise(line); }
            }
        }
    }

    /// Run the clock `1 << faster` times faster, from this wall time.
    pub fn set_clock(&mut self, faster: u8, epoch: u64) {
        self.timer.divisor <<= faster;
        self.rtc.faster = faster;
        self.rtc.epoch = epoch;
    }

    pub fn next(&mut self, cycles: u64) -> Option<(u8, u8)> {
        self.update(cycles);
        self.pic[0].next()
    }
    pub fn acknowledge(&mut self, line: u8) {
        self.pic[0].acknowledge(line);
    }
    pub fn deadline(&self) -> Option<u64> {
        self.timer.next.filter(|_| self.pic[0].enabled(0))
    }

    pub fn access(&mut self, port: u16, width: Width, out: Option<u32>, cycles: u64) -> Result<u32, Stop> {
        self.update(cycles);
        match port {
            0x20 | 0x21 | 0x40..=0x43 | 0x61 | 0x70 | 0x71 | 0x80 | 0xa0 | 0xa1 | 0x2f8..=0x2ff | 0x3f8..=0x3ff
                if width != Width::Byte =>
            {
                Err(Stop::Unsupported)
            }
            0x20 | 0x21 | 0xa0 | 0xa1 => {
                self.pic[(port >> 7) as usize].access(port & 1 != 0, out.map(|b| b as u8)).map(u32::from)
            }
            0x70 | 0x71 => self.rtc.access(port, out.map(|v| v as u8), cycles).map(u32::from),
            0x40..=0x43 | 0x61 => self.timer.access(port, out.map(|v| v as u8), cycles).map(u32::from),
            0x80 => {
                if let Some(byte) = out {
                    self.post = byte as u8;
                }
                Ok(self.post as u32)
            }
            0x2f8..=0x2ff | 0x3f8..=0x3ff => {
                let uart = &mut self.serial[usize::from(port < 0x300)];
                uart.access(usize::from(port & 7), out.map(|v| v as u8)).map(u32::from)
            }
            // No other ISA devices are installed. An unclaimed port has
            // pulled-up data lines and no write target. A device that owns
            // the port must answer or explicitly refuse its own operation.
            _ => Ok(self.bus.access(port, width, out).unwrap_or(width.mask() as u32)),
        }
    }
}

impl Uart {
    fn interrupt(&self) -> u8 {
        if !self.rx.is_empty() && self.enable & 1 != 0 {
            4
        } else if self.tx_irq && self.enable & 2 != 0 {
            2
        } else {
            1
        }
    }
    fn receive(&mut self, byte: u8) -> bool {
        if self.rx.len() >= if self.fifo { 16 } else { 1 } {
            return false;
        }
        self.rx.push_back(byte);
        true
    }

    fn access(&mut self, index: usize, out: Option<u8>) -> Result<u8, Stop> {
        if index < 2 && self.line & 0x80 != 0 {
            if let Some(byte) = out {
                self.divisor[index] = byte;
            }
            return Ok(self.divisor[index]);
        }
        let loopback = self.modem & 0x10 != 0;
        if let Some(byte) = out {
            match index {
                0 if loopback => {
                    if !self.receive(byte) {
                        return Err(Stop::Capacity);
                    }
                }
                0 if self.tx.len() == 65536 => return Err(Stop::Capacity),
                0 => {
                    self.tx.push_back(byte);
                    self.tx_irq = true;
                }
                1 => {
                    if byte & 2 != 0 && self.enable & 2 == 0 {
                        self.tx_irq = true;
                    }
                    self.enable = byte & 15;
                }
                2 => {
                    let fifo = byte & 1 != 0;
                    if fifo != self.fifo || byte & 2 != 0 {
                        self.rx.clear();
                    }
                    self.fifo = fifo;
                }
                3 => self.line = byte,
                4 => self.modem = byte & 31,
                7 => self.scratch = byte,
                _ => {} // LSR and MSR are read-only.
            }
            return Ok(0);
        }
        // A transmitted byte has reached the host queue synchronously.
        let ready = !self.rx.is_empty();
        Ok(match index {
            0 => self.rx.pop_front().unwrap_or(0),
            1 => self.enable,
            2 => {
                let irq = self.interrupt();
                if irq == 2 {
                    self.tx_irq = false;
                }
                irq | if self.fifo { 0xc0 } else { 0 }
            }
            3 => self.line,
            4 => self.modem,
            5 => 0x60 | u8::from(ready),
            6 if loopback => ((self.modem & 2) << 3) | ((self.modem & 1) << 5) | ((self.modem & 12) << 4),
            6 => 0xb0, // connected terminal, CTS, DSR and carrier asserted
            _ => self.scratch,
        })
    }
}

impl Engine {
    /// One byte from the guest on this serial line.
    pub fn transmit(&mut self, line: usize) -> Option<u8> {
        let Environment::Guest(b) = &mut self.environment else {
            return None;
        };
        b.ports.serial.get_mut(line)?.tx.pop_front()
    }

    pub fn receive(&mut self, line: usize, byte: u8) -> bool {
        let Environment::Guest(b) = &mut self.environment else {
            return false;
        };
        b.ports.serial.get_mut(line).is_some_and(|uart| uart.modem & 0x10 == 0 && uart.receive(byte))
    }
}
