//! Raw flat protected-mode entrance. Physical RAM, machine flags, retirement
//! and interruptibility belong here, never to the ELF loader or userspace clock.
#[cfg(target_arch = "wasm32")]
mod exports;
#[cfg(feature = "protected-irq-boundary")]
mod interrupt_boundary;

use crate::cpu::Cpu;
use crate::fetch::{DecodeError, EXECUTE, Fault, InstructionBytes};
use crate::x86::{self, Alu, Instruction, Operand, Register, Width};

const PAGE: usize = 4096;
const IF: u64 = 1 << 9;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Stop {
    Running = 0,
    Halt = 1,
    Fault = 2,
    Unsupported = 3,
    Bus = 4,
    Window = 5,
}

#[derive(Clone, Copy)]
enum Source {
    Register(Register),
    Immediate(u64),
}
impl Source {
    fn from_operand(op: Operand) -> Result<Self, DecodeError> {
        match op {
            Operand::Register(r) => Ok(Self::Register(r)),
            Operand::Immediate(n) => Ok(Self::Immediate(n)),
            Operand::Memory(_) => Err(DecodeError::Unsupported),
        }
    }
    fn get(self, cpu: &Cpu) -> u64 {
        match self {
            Self::Register(r) => cpu.read(r, Width::Dword),
            Self::Immediate(v) => v,
        }
    }
}
#[derive(Clone, Copy)]
enum Action {
    Nop,
    Mov(Register, Source),
    Alu(Alu, Register, Source),
    LoadEax(u32),
    StoreEax(u32),
    Jump(i32),
    Branch(u8, i32),
    SetInterrupts(bool),
    Halt,
    Undefined,
}
const fn gpr(i: u8) -> Register {
    Register {
        index: i,
        high: false,
    }
}
struct Fetch<'a> {
    ram: &'a [u8],
    ip: u32,
    bytes: u8,
}
impl InstructionBytes for Fetch<'_> {
    fn consumed(&self) -> u8 {
        self.bytes
    }
    fn byte(&mut self) -> Result<u8, DecodeError> {
        if self.bytes == 15 {
            return Err(DecodeError::TooLong);
        }
        let address = u64::from(self.ip) + u64::from(self.bytes);
        let v = usize::try_from(address)
            .ok()
            .and_then(|i| self.ram.get(i))
            .copied()
            .ok_or(DecodeError::Fault(Fault {
                address,
                access: EXECUTE,
                present: false,
            }))?;
        self.bytes += 1;
        Ok(v)
    }
}
fn decode(ram: &[u8], ip: u32) -> Result<(Action, u32), DecodeError> {
    use Action as A;
    let mut stream = Fetch { ram, ip, bytes: 0 };
    let lead = stream.byte()?;
    let action = match lead {
        0xfa | 0xfb => A::SetInterrupts(lead == 0xfb),
        0xf4 => A::Halt,
        0x0f => {
            if stream.byte()? == 0x0b {
                A::Undefined
            } else {
                return Err(DecodeError::Unsupported);
            }
        }
        0xa1 => A::LoadEax(stream.immediate(4)? as u32),
        0xa3 => A::StoreEax(stream.immediate(4)? as u32),
        // These are single-byte register operations in protected mode, not long-mode prefixes.
        0x40..=0x4f => A::Alu(
            if lead < 0x48 { Alu::Inc } else { Alu::Dec },
            gpr(lead & 7),
            Source::Immediate(1),
        ),
        0x90
        | 0xb8..=0xbf
        | 0x89
        | 0x8b
        | 0x01
        | 0x03
        | 0x05
        | 0x09
        | 0x0b
        | 0x0d
        | 0x11
        | 0x13
        | 0x15
        | 0x19
        | 0x1b
        | 0x1d
        | 0x21
        | 0x23
        | 0x25
        | 0x29
        | 0x2b
        | 0x2d
        | 0x31
        | 0x33
        | 0x35
        | 0x39
        | 0x3b
        | 0x3d
        | 0x85
        | 0xa9
        | 0x70..=0x7f
        | 0xe9
        | 0xeb => match x86::decode_plain(&mut stream, lead)? {
            Instruction::Nop => A::Nop,
            Instruction::Mov(Width::Dword, Operand::Register(r), s) => {
                A::Mov(r, Source::from_operand(s)?)
            }
            Instruction::Alu(op, Width::Dword, Operand::Register(r), s) => {
                A::Alu(op, r, Source::from_operand(s)?)
            }
            Instruction::Jump(d) => A::Jump(d as i32),
            Instruction::Branch(cc, d) => A::Branch(cc, d as i32),
            _ => return Err(DecodeError::Unsupported),
        },
        _ => return Err(DecodeError::Unsupported),
    };
    Ok((action, ip.wrapping_add(u32::from(stream.bytes))))
}
/// Cached segment fields, not a GDT lookup. The direct boot contract starts
/// with valid, flat code/data caches and no loaded task or descriptor tables.
#[derive(Clone, Copy, Default)]
struct Segment {
    selector: u16,
    base: u64,
    limit: u32,
    attributes: u16,
}
impl Segment {
    fn field(&self, field: u32) -> u64 {
        match field {
            0 => self.selector.into(),
            1 => self.base,
            2 => self.limit.into(),
            3 => self.attributes.into(),
            _ => 0,
        }
    }
}
#[derive(Clone, Copy, Default)]
struct DescriptorTable {
    base: u64,
    limit: u16,
}
struct ProtectedState {
    // X86 segment numbering: ES, CS, SS, DS, FS, GS.
    segments: [Segment; 6],
    gdt: DescriptorTable,
    idt: DescriptorTable,
    task: Segment,
    cr0: u32,
}
impl ProtectedState {
    fn flat() -> Self {
        let data = Segment {
            selector: 16,
            base: 0,
            limit: u32::MAX,
            attributes: 0xc093,
        };
        let code = Segment {
            selector: 8,
            attributes: 0xc09b,
            ..data
        };
        Self {
            segments: [data, code, data, data, data, data],
            gdt: DescriptorTable::default(),
            idt: DescriptorTable::default(),
            task: Segment::default(),
            cr0: 0x11,
        }
    }
}
#[derive(Clone, Copy)]
enum StepMode {
    Direct,
    #[cfg(feature = "protected-irq-boundary")]
    Boundary {
        space: bool,
        prefix: bool,
    },
}
enum Step {
    Retired,
    AttemptedStop,
    DecodeStop,
    #[cfg(feature = "protected-irq-boundary")]
    Fence,
    #[cfg(feature = "protected-irq-boundary")]
    Clock,
    #[cfg(feature = "protected-irq-boundary")]
    GateRetired,
}

struct Machine {
    cpu: Cpu,
    protected: ProtectedState,
    ram: Vec<u8>,
    stop: Stop,
    vector: u32,
    shadow: bool,
    watch_window: bool,
    retired: u64,
    dispatches: u64,
    decoded: u64,
    #[cfg(feature = "protected-irq-boundary")]
    irq_boundary: Option<interrupt_boundary::Boundary>,
}
impl Machine {
    fn new(ram: Vec<u8>, entry: u32, argument: u32) -> Self {
        let mut cpu = Cpu {
            flags: 2,
            pc: u64::from(entry),
            ..Cpu::default()
        };
        cpu.write(gpr(6), Width::Dword, u64::from(argument));
        Self {
            cpu,
            protected: ProtectedState::flat(),
            ram,
            stop: Stop::Running,
            vector: 0,
            shadow: false,
            watch_window: false,
            retired: 0,
            dispatches: 0,
            decoded: 0,
            #[cfg(feature = "protected-irq-boundary")]
            irq_boundary: None,
        }
    }
    fn request_window(&mut self, yes: bool) {
        self.watch_window = yes;
        if self.stop == Stop::Window {
            self.stop = Stop::Running;
        }
        self.check_window();
    }
    fn check_window(&mut self) {
        if self.stop == Stop::Running
            && self.watch_window
            && self.cpu.flags & IF != 0
            && !self.shadow
        {
            self.stop = Stop::Window;
        }
    }
    // One directly decoded instruction is one unit in this bounded backend. An
    // operand bus error can use a unit without retiring. An undecoded instruction
    // issues no unit. Neither case advances the x86 IP.
    fn run(&mut self, limit: u32) -> u32 {
        if limit == 0 || self.stop != Stop::Running {
            return 0;
        }
        self.dispatches = self.dispatches.saturating_add(1);
        let mut issued = 0;
        while issued < limit && self.stop == Stop::Running {
            match self.step(StepMode::Direct) {
                Step::Retired => {
                    issued += 1;
                    self.check_window();
                }
                Step::AttemptedStop => {
                    issued += 1;
                    break;
                }
                Step::DecodeStop => break,
                #[cfg(feature = "protected-irq-boundary")]
                Step::Fence | Step::Clock | Step::GateRetired => {
                    unreachable!("direct stepping has no grant fence")
                }
            }
        }
        issued
    }
    // The precise action is shared. It is the only place to commit IP, flags,
    // RAM and the retirement counter. A decoder or operand stop cannot retire.
    fn step(
        &mut self,
        #[cfg_attr(not(feature = "protected-irq-boundary"), expect(unused_variables))]
        mode: StepMode,
    ) -> Step {
        let (op, mut next) = match decode(&self.ram, self.cpu.pc as u32) {
            Ok(ins) => ins,
            Err(DecodeError::Fault(_)) => {
                self.stop = Stop::Bus;
                return Step::DecodeStop;
            }
            Err(DecodeError::TooLong) => {
                self.stop = Stop::Fault;
                self.vector = 13;
                return Step::DecodeStop;
            }
            Err(DecodeError::Unsupported) => {
                #[cfg(feature = "protected-irq-boundary")]
                if matches!(mode, StepMode::Boundary { .. }) {
                    return Step::Fence;
                }
                self.stop = Stop::Unsupported;
                return Step::DecodeStop;
            }
        };
        #[cfg(feature = "protected-irq-boundary")]
        let end_prefix = if let StepMode::Boundary { space, prefix } = mode {
            if matches!(
                op,
                Action::Jump(_) | Action::Branch(_, _) | Action::Undefined | Action::Halt
            ) {
                return Step::Fence;
            }
            if prefix && matches!(op, Action::LoadEax(_) | Action::StoreEax(_)) {
                return Step::Fence; // periodic setup has no data or device authority
            }
            if !space {
                return Step::Clock;
            }
            prefix && matches!(op, Action::SetInterrupts(_))
        } else {
            false
        };
        self.decoded = self.decoded.saturating_add(1);
        let mut next_shadow = false;
        match op {
            Action::Nop => (),
            Action::Mov(r, s) => self.cpu.write(r, Width::Dword, s.get(&self.cpu)),
            Action::Alu(op, r, s) => {
                let rhs = s.get(&self.cpu);
                let lhs = self.cpu.read(r, Width::Dword);
                let v = self.cpu.arithmetic(op, Width::Dword, lhs, rhs);
                if !matches!(op, Alu::Compare | Alu::Test) {
                    self.cpu.write(r, Width::Dword, v);
                }
            }
            Action::Jump(d) => next = next.wrapping_add_signed(d),
            Action::Branch(cc, d) => {
                if self.cpu.condition(cc) {
                    next = next.wrapping_add_signed(d)
                }
            }
            Action::SetInterrupts(true) => {
                // STI creates the one-successor inhibition only on IF 0→1.
                // A second STI sees IF=1 and must not extend the first shadow.
                next_shadow = self.cpu.flags & IF == 0;
                self.cpu.flags |= IF;
            }
            Action::SetInterrupts(false) => self.cpu.flags &= !IF,
            Action::LoadEax(addr) | Action::StoreEax(addr) => {
                let start = addr as usize;
                let Some(range) = start
                    .checked_add(4)
                    .and_then(|end| self.ram.get_mut(start..end))
                else {
                    self.stop = Stop::Bus;
                    return Step::AttemptedStop;
                };
                if matches!(op, Action::StoreEax(_)) {
                    range.copy_from_slice(&(self.cpu.registers[0] as u32).to_le_bytes())
                } else {
                    self.cpu.registers[0] =
                        u64::from(u32::from_le_bytes(range.try_into().unwrap()));
                }
            }
            Action::Undefined => {
                self.stop = Stop::Fault;
                self.vector = 6;
                return Step::AttemptedStop;
            }
            Action::Halt => self.stop = Stop::Halt,
        }
        self.cpu.pc = u64::from(next);
        self.retired = self.retired.saturating_add(1);
        self.shadow = next_shadow;
        #[cfg(feature = "protected-irq-boundary")]
        if end_prefix {
            return Step::GateRetired;
        }
        Step::Retired
    }
}
