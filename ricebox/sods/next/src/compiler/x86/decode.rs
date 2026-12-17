//! Byte stream to located typed operations. No transfer or state evaluation.
use super::{
    meaning::{Address, Arithmetic, BankSource, BankWrite, Base, ClearedFlag, Condition, ControlAccess, ControlRegister, FlagsStack, Gpr, Instruction, Load, Logic, Meaning, Operand, Operator, RegisterAccess, ReturnFrame, ScaledIndex, SegmentRegister, Select, SelectSource, Store, SynchronousFault, SystemEffect, TableRegister, Value, X87ControlOp, XmmWord},
    profile::{DecodeError, Outside, Prefixes, Width},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode { Long, Protected32 }

pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    start: usize,
    next: usize,
    base: u64,
    mode: Mode,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], base: u64) -> Self {
        Self { bytes, start: 0, next: 0, base, mode: Mode::Long }
    }

    pub(super) fn protected32(bytes: &'a [u8], base: u32) -> Self {
        Self { bytes, start: 0, next: 0, base: u64::from(base), mode: Mode::Protected32 }
    }

    pub(super) fn consumed(&self)->usize {self.next}

    pub fn read(&mut self) -> Result<Option<Meaning>, DecodeError> {
        if self.next == self.bytes.len() {
            return Ok(None);
        }
        self.start = self.next;
        let op = self.instruction()?;
        let next=self.base.checked_add(self.next as u64).ok_or(DecodeError::ScopeRange)?;
        let control = if self.mode == Mode::Long { Width::Qword } else { Width::Dword };
        Ok(Some(op.meaning(self.pc(),next,control)))
    }

    fn pc(&self) -> u64 {
        self.base + self.start as u64
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let consumed = self.next - self.start;
        let left = self.bytes.len() - self.next;
        if left < N && consumed + left < 15 {
            return Err(DecodeError::Truncated {
                pc: self.pc(), need: consumed+N, available: self.bytes.len()-self.start,
            });
        }
        if consumed + N > 15 {
            return Err(DecodeError::LengthLimit { pc: self.pc() });
        }
        let (head, _) = self.bytes[self.next..].split_first_chunk::<N>().expect("checked byte span");
        self.next += N;
        Ok(*head)
    }

    fn unsupported(&self, reason: Outside) -> DecodeError {
        DecodeError::OutsideProfile { pc: self.pc(), reason }
    }

    fn instruction(&mut self) -> Result<Instruction, DecodeError> {
        let mut p = Prefixes::default();
        let [mut opcode] = self.take()?;
        while (self.mode == Mode::Long || !(0x40..=0x4f).contains(&opcode)) && p.take(opcode) {
            [opcode] = self.take()?;
        }
        if p.cs()&&opcode!=0x0f {return Err(self.unsupported(Outside::PrefixOrOpcode(0x2e)));}
        if p.fs()&&(self.mode!=Mode::Long||opcode!=0x8b||p.cs()) {
            return Err(self.unsupported(Outside::PrefixOrOpcode(0x64)));
        }
        let width = p.width();
        match opcode {
            0xfc|0xfa if p.plain()=>Ok(Instruction::System(SystemEffect::ClearFlag(
                if opcode==0xfc {ClearedFlag::Direction} else {ClearedFlag::Interrupt}))),
            0x50..=0x57 if self.mode == Mode::Long && p.long_default_control() => Ok(Instruction::Push {
                src: Value::Register(Gpr::from_bits(opcode & 7,p.b())),width:Width::Qword,
            }),
            0x50..=0x57 if self.mode == Mode::Protected32 && p.plain() => Ok(Instruction::Push {
                src: Value::Register(Gpr::from_bits(opcode & 7, false)), width,
            }),
            0x68 | 0x6a if self.mode == Mode::Protected32 && p.plain() => {
                let value = if opcode == 0x6a { i32::from(i8::from_le_bytes(self.take()?)) }
                    else { i32::from_le_bytes(self.take()?) };
                Ok(Instruction::Push { src: Value::Immediate(u64::from(value as u32)), width })
            },
            0xc2 | 0xc3 if self.mode == Mode::Long && p.long_default_control() => {
                let release=if opcode==0xc2 {u16::from_le_bytes(self.take()?)} else {0};
                Ok(Instruction::Return {frame:ReturnFrame::Near,release})
            },
            0xc3 | 0xcb | 0xcf if self.mode == Mode::Protected32 && p.plain() => {
                let frame=match opcode {
                    0xc3=>ReturnFrame::Near, 0xcb=>ReturnFrame::Far, _=>ReturnFrame::Interrupt,
                };
                Ok(Instruction::Return {frame,release:0})
            },
            0x58..=0x5f if self.mode == Mode::Long && p.long_default_control() => Ok(Instruction::Pop {
                dst:Gpr::from_bits(opcode&7,p.b()),width:Width::Qword,
            }),
            0x58..=0x5f if self.mode == Mode::Protected32 && p.plain() => Ok(Instruction::Pop {
                dst: Gpr::from_bits(opcode & 7, false), width,
            }),
            0x90 if !p.b() => Ok(Instruction::Nop),
            0x90..=0x97 if width == Width::Qword => Ok(Instruction::Exchange {
                left: Gpr::from_bits(0, false),
                right: Gpr::from_bits(opcode & 7, p.b()),
            }),
            0x90..=0x97 => Err(self.unsupported(Outside::NarrowEffect)),
            0x0f => self.extended(p,false),
            0xf0 if self.mode == Mode::Protected32 && p.plain() => {
                let [escape]=self.take()?;
                if escape!=0x0f { return Err(self.unsupported(Outside::PrefixOrOpcode(0xf0))); }
                self.extended(p,true)
            },
            0xd9 | 0xdb | 0xdf if self.mode==Mode::Protected32 && p.plain() =>
                self.x87_control(opcode,p),
            0x9c | 0x9d if self.mode==Mode::Protected32 && p.plain() =>
                Ok(Instruction::FlagsStack(if opcode==0x9c { FlagsStack::Push } else { FlagsStack::Pop })),
            0x98 if width!=Width::Word =>Ok(Instruction::ExtendAccumulator{
                from:if width==Width::Qword {Width::Dword} else {Width::Word},to:width,
            }),
            0xb8..=0xbf => {
                let value = match width {
                    Width::Qword => u64::from_le_bytes(self.take()?),
                    Width::Dword => u64::from(u32::from_le_bytes(self.take()?)),
                    Width::Word => u64::from(u16::from_le_bytes(self.take()?)),
                    Width::Byte => unreachable!("prefixes select at least a word"),
                };
                Ok(Instruction::Move {
                    width,dst: Gpr::from_bits(opcode & 7, p.b()), src: Value::Immediate(value),
                })
            }
            0x8e if p.plain() || (self.mode==Mode::Long && p.long_default_control() && p.bits()==0x41) => {
                let [modrm] = self.take()?;
                let field = (modrm >> 3) & 7;
                let register = SegmentRegister::modrm(field)
                    .filter(|&s| s != SegmentRegister::Cs && modrm >> 6 == 3)
                    .ok_or_else(|| self.unsupported(Outside::OpcodeExtension { opcode, field }))?;
                let selector = Gpr::from_bits(modrm & 7, p.b());
                Ok(Instruction::System(SystemEffect::LoadSegment16 { register, selector }))
            },
            0x89 | 0x8b | 0x87 | 0x8d | 0xc7 => self.with_modrm(opcode,p),
            0xc6 if self.mode==Mode::Long=>self.with_modrm(opcode,p),
            0x63 if self.mode==Mode::Long && width==Width::Qword=>{
                let [modrm]=self.take()?;
                if modrm>>6!=3 {return Err(self.unsupported(Outside::NarrowEffect));}
                let src=Gpr::from_bits(modrm&7,p.b());
                let dst=Gpr::from_bits((modrm>>3)&7,p.r());
                Ok(Instruction::Move{width,dst,src:Value::SignExtend{register:src,from:Width::Dword}})
            }
            0xff if self.mode==Mode::Long && p.long_default_control()=>self.indirect(p),
            0xf6|0xf7 if self.mode==Mode::Long=>self.unary(opcode,p),
            0xf3 if self.mode==Mode::Long => self.repeated(p),
            0x70..=0x7f if p.plain()=>Ok(Instruction::Branch {
                displacement:i64::from(i8::from_le_bytes(self.take()?)),condition:Condition::decode(opcode&15),
            }),
            0xe8|0xe9|0xeb if p.plain()=>{
                let displacement=if opcode==0xeb {i64::from(i8::from_le_bytes(self.take()?))}
                    else {i64::from(i32::from_le_bytes(self.take()?))};
                Ok(Instruction::Direct {displacement,link:opcode==0xe8})
            }
            0x01|0x03|0x09|0x0b|0x21|0x23|0x29|0x2b|0x31|0x33|0x39|0x3b|0x80|0x81|0x83|0x84|0x85
                =>self.alu(opcode,p),
            _ => Err(self.unsupported(p.outside(opcode))),
        }
    }

    fn repeated(&mut self,mut p:Prefixes)->Result<Instruction,DecodeError> {
        // F3 is a legacy prefix, so a preceding REX does not select
        // the element width. A following effective REX may do so.
        p.legacy();
        let [mut op]=self.take()?;
        while p.take(op) {[op]=self.take()?;}
        let bytes=match op {
            0xaa if !p.cs()=>1,
            0xab if !p.cs()=>(p.width().bits()/8) as u8,
            _=>return Err(self.unsupported(Outside::PrefixOrOpcode(0xf3))),
        };
        Ok(Instruction::System(SystemEffect::RepeatedStore{
            first:Gpr::from_bits(7,false),count:Gpr::from_bits(1,false),value:Gpr::from_bits(0,false),
            width:std::num::NonZeroU8::new(bytes).unwrap(),
        }))
    }

    fn indirect(&mut self,p:Prefixes)->Result<Instruction,DecodeError> {
        let [modrm]=self.take()?;
        let extension=(modrm>>3)&7;
        if extension!=4 {return Err(self.unsupported(Outside::OpcodeExtension{opcode:0xff,field:extension}));}
        let mode=modrm>>6;
        let rm=modrm&7;
        let (target,load)=if mode==3 {(Operand::Register(Gpr::from_bits(rm,p.b())),None)}
        else {(Operand::Loaded,Some(Load{address:self.address(mode,rm,p)?,width:Width::Qword}))};
        Ok(Instruction::Indirect{target,load})
    }

    fn unary(&mut self,opcode:u8,p:Prefixes)->Result<Instruction,DecodeError> {
        let [modrm]=self.take()?;
        let field=(modrm>>3)&7;
        let mode=modrm>>6;
        let reg=modrm&7;
        let width=if opcode==0xf6 {Width::Byte} else {p.width()};
        if width==Width::Byte && mode==3 && !p.rex() && reg>=4 {
            return Err(self.unsupported(Outside::NarrowEffect));
        }
        let r=Gpr::from_bits(reg,p.b());
        match field {
            0=>{
                let (left,load)=if mode==3 {(Operand::Register(r),None)}
                    else {(Operand::Loaded,Some(Load{address:self.address(mode,reg,p)?,width}))};
                let immediate=self.move_imm(width)?;
                Ok(Instruction::Alu{width,operator:Operator::Logic(Logic::And),left,
                    right:Operand::Immediate(immediate),dst:None,load})
            }
            3 if mode==3=>Ok(Instruction::Alu {
                width,operator:Operator::Arithmetic(Arithmetic::Subtract),
                left:Operand::Immediate(0),right:Operand::Register(r),dst:Some(r),load:None,
            }),
            3=>Err(self.unsupported(Outside::MemoryArithmetic)),
            _=>Err(self.unsupported(Outside::OpcodeExtension{opcode,field})),
        }
    }

    fn alu(&mut self, opcode:u8,p:Prefixes)->Result<Instruction,DecodeError> {
        let [modrm]=self.take()?;
        let dir=(modrm>>3)&7;
        let width=if matches!(opcode,0x80|0x84) {Width::Byte} else {p.width()};
        let imm=matches!(opcode,0x80|0x81|0x83);
        let group=if imm {dir} else {(opcode>>3)&7};
        let (operator,write)=match (group,opcode) {
            (_,0x84|0x85)=>(Operator::Logic(Logic::And),false),
            (0,_) =>(Operator::Arithmetic(Arithmetic::Add),true),
            (1,_) =>(Operator::Logic(Logic::Or),true),
            (4,_) =>(Operator::Logic(Logic::And),true),
            (5|7,_) =>(Operator::Arithmetic(Arithmetic::Subtract),group!=7),
            (6,_) =>(Operator::Logic(Logic::Xor),true),
            _=>return Err(self.unsupported(Outside::OpcodeExtension{opcode,field:dir})),
        };
        let mode=modrm>>6;
        if width==Width::Byte && (self.mode!=Mode::Long ||
            (!p.rex()&&((!imm&&dir>=4)||(mode==3&&modrm&7>=4))))
        {
            // A legacy high-byte register is not the low byte of this
            // numeric GPR. Leave it outside this byte-view aperture.
            return Err(self.unsupported(Outside::NarrowEffect));
        }
        let left_is_rm=imm||opcode&2==0;
        let load=if mode==3 {None} else {
            if self.mode!=Mode::Long || (write && left_is_rm) {
                return Err(self.unsupported(match (operator,write) {
                    (Operator::Arithmetic(_),false)=>Outside::MemoryCompare,
                    (Operator::Arithmetic(_),true)=>Outside::MemoryArithmetic,
                    (Operator::Logic(_),_)=>Outside::MemoryLogic,
                }));
            }
            // ModR/M, SIB and displacement precede the immediate, including
            // RIP-relative forms whose base is after the whole instruction.
            Some(Load{address:self.address(mode,modrm&7,p)?,width})
        };
        let rm=Gpr::from_bits(modrm&7,p.b());
        let rg=Gpr::from_bits(dir,p.r());
        let rm_value=if load.is_some() {Operand::Loaded} else {Operand::Register(rm)};
        let (left,right)=match opcode {
            0x80|0x81|0x83=>{
                let imm=if opcode!=0x81 {i64::from(i8::from_le_bytes(self.take()?))} else {
                    match width {
                        Width::Word=>i64::from(u16::from_le_bytes(self.take()?)),
                        Width::Dword|Width::Qword=>i64::from(i32::from_le_bytes(self.take()?)),
                        Width::Byte=>unreachable!("81 selects at least a word"),
                    }
                };
                (rm_value,Operand::Immediate(imm as u64))
            }
            _ if left_is_rm => (rm_value,Operand::Register(rg)),
            _ => (Operand::Register(rg),rm_value),
        };
        let dst=write.then_some(if left_is_rm {rm} else {rg});
        Ok(Instruction::Alu {width,operator,left,right,dst,load})
    }

    fn x87_control(&mut self,opcode:u8,p:Prefixes)->Result<Instruction,DecodeError> {
        let [modrm]=self.take()?;
        let op=match (opcode,modrm) {
            (0xdb,0xe3)=>X87ControlOp::Initialize,
            (0xdf,0xe0)=>X87ControlOp::StoreStatusAx,
            (0xd9,byte) if byte>>6!=3 && (byte>>3)&7==7=>
                X87ControlOp::StoreControl(self.address(byte>>6,byte&7,p)?),
            _=>return Err(self.unsupported(Outside::PrefixOrOpcode(opcode))),
        };
        Ok(Instruction::System(SystemEffect::X87Control(op)))
    }

    fn extended(&mut self, p: Prefixes, locked: bool) -> Result<Instruction, DecodeError> {
        let [op] = self.take()?;
        if op==0xc7 && self.mode==Mode::Protected32 && p.plain() {
            let [modrm]=self.take()?;
            let mode=modrm>>6;
            let field=(modrm>>3)&7;
            if field!=1 || mode==3 {
                return Err(self.unsupported(Outside::OpcodeExtension{opcode:op,field}));
            }
            let address=self.address(mode,modrm&7,p)?;
            return Ok(Instruction::System(SystemEffect::CompareExchange8{address,locked}));
        }
        // No ordinary effect can accidentally consume a LOCK prefix.
        if locked { return Err(self.unsupported(Outside::PrefixOrOpcode(0xf0))); }
        if op==0x05 && self.mode==Mode::Long && p.plain() {
            return Ok(Instruction::System(SystemEffect::SystemCall64));
        }
        if op==0x11 && self.mode==Mode::Long && p.long_default_control() {
            let [modrm]=self.take()?;
            let mode=modrm>>6;
            let src=(modrm>>3)&7|if p.r(){8}else{0};
            let low=XmmWord::new(src,false).unwrap();
            let effect=if mode==3 {
                let dst=modrm&7|if p.b(){8}else{0};
                SystemEffect::XmmWords([false,true].map(|high|BankWrite{
                    dst:XmmWord::new(dst,high).unwrap(),
                    source:BankSource::Xmm(XmmWord::new(src,high).unwrap()),
                }))
            } else {
                SystemEffect::XmmStore{address:self.address(mode,modrm&7,p)?,low}
            };
            return Ok(Instruction::System(effect));
        }
        if self.mode==Mode::Long && p.operand16() && !p.cs() &&
            (op==0x6e && p.width()==Width::Qword || op==0x6c && p.bits()&8==0)
        {
            let [modrm]=self.take()?;
            if modrm>>6!=3 {return Err(self.unsupported(Outside::NarrowEffect));}
            let dst=(modrm>>3)&7|if p.r(){8}else{0};
            let src=modrm&7|if p.b(){8}else{0};
            let low=XmmWord::new(dst,false).unwrap();
            let high=XmmWord::new(dst,true).unwrap();
            let [lo,hi]=if op==0x6e {
                [BankSource::Gpr(Gpr::from_bits(src&7,p.b())),BankSource::Constant(0)]
            } else {
                [BankSource::Xmm(low),BankSource::Xmm(XmmWord::new(src,false).unwrap())]
            };
            return Ok(Instruction::System(SystemEffect::XmmWords([
                BankWrite{dst:low,source:lo},BankWrite{dst:high,source:hi},
            ])));
        }
        if self.mode==Mode::Protected32 && p.plain() {
            let system=match op {
                0xa2=>Some(SystemEffect::CpuId),
                0x0b=>Some(SystemEffect::Fault(SynchronousFault::InvalidOpcode)),
                _=>None,
            };
            if let Some(system)=system {return Ok(Instruction::System(system));}
        }
        if self.mode == Mode::Protected32 && p.plain() && matches!(op, 0x20|0x22|0x30|0x32) {
            let access = if matches!(op,0x20|0x32) { RegisterAccess::Read } else { RegisterAccess::Write };
            let effect = if matches!(op,0x30|0x32) { ControlAccess::Msr(access) } else {
                let [modrm] = self.take()?;
                // The MOD bits are ignored. These encodings have no memory operand.
                let field = (modrm >> 3) & 7;
                let register = match field {
                    0 => ControlRegister::Cr0,
                    3 => ControlRegister::Cr3,
                    4 => ControlRegister::Cr4,
                    _ => return Err(self.unsupported(Outside::OpcodeExtension {opcode:op,field})),
                };
                ControlAccess::Mov { register,gpr:Gpr::from_bits(modrm&7,false),access }
            };
            return Ok(Instruction::System(SystemEffect::Control(effect)));
        }
        if op == 0x01 && self.mode == Mode::Protected32 && p.plain() {
            let [modrm] = self.take()?;
            let addressing = modrm >> 6;
            let table = match ((modrm >> 3) & 7, addressing) {
                (2, 0..=2) => TableRegister::Gdt,
                (3, 0..=2) => TableRegister::Idt,
                _ => return Err(self.unsupported(Outside::After0F(op))),
            };
            let address = self.address(addressing,modrm&7,p)?;
            return Ok(Instruction::System(SystemEffect::LoadTable32 { table, address }));
        }
        if (0x40..=0x4f).contains(&op) && self.mode==Mode::Protected32 && !p.cs() {
            let [modrm]=self.take()?;
            let dst=Gpr::from_bits((modrm>>3)&7,false);
            let source=if modrm>>6==3 {
                SelectSource::Register(Gpr::from_bits(modrm&7,false))
            } else {
                SelectSource::Memory(self.address(modrm>>6,modrm&7,p)?)
            };
            let select=Select {condition:Condition::decode(op&15),dst,width:p.width(),source};
            return Ok(Instruction::System(SystemEffect::Select(select)));
        }
        if p.plain()&&(0x80..=0x8f).contains(&op) {
            return Ok(Instruction::Branch {displacement:i64::from(i32::from_le_bytes(self.take()?)),
                condition:Condition::decode(op&15)});
        }
        if matches!(op,0xb6|0xb7)&&self.mode==Mode::Long&&!p.cs()
            && matches!(p.width(),Width::Dword|Width::Qword)
        {
            let [modrm]=self.take()?;
            let mode=modrm>>6;
            if mode==3 {return Err(self.unsupported(Outside::NarrowEffect));}
            let dst=Gpr::from_bits((modrm>>3)&7,p.r());
            let address=self.address(mode,modrm&7,p)?;
            let from=if op==0xb6 {Width::Byte} else {Width::Word};
            return Ok(Instruction::LoadExtended{dst,width:p.width(),access:Load{address,width:from}});
        }
        if op != 0x1f {
            return Err(self.unsupported(Outside::After0F(op)));
        }
        let [modrm] = self.take()?;
        let group = (modrm >> 3) & 7;
        if group != 0 {
            return Err(self.unsupported(Outside::OpcodeExtension { opcode: op, field: group }));
        }
        // The addressing form sets instruction length, not a memory read.
        if modrm >> 6 != 3 {
            self.address(modrm >> 6, modrm & 7, p)?;
        }
        Ok(Instruction::Nop)
    }

    fn with_modrm(&mut self, opcode: u8, p: Prefixes) -> Result<Instruction, DecodeError> {
        let [modrm] = self.take()?;
        let mode = modrm >> 6;
        let reg = Gpr::from_bits((modrm >> 3) & 7, p.r());
        let rm = modrm & 7;
        let width=if opcode==0xc6 {Width::Byte}else{p.width()};
        if opcode == 0x8d {
            if mode == 3 { return Err(DecodeError::Ud { pc: self.pc() }); }
            return Ok(Instruction::Lea { width, dst: reg, address: self.address(mode,rm,p)? });
        }
        if matches!(opcode,0xc6|0xc7) && (modrm >> 3) & 7 != 0 {
            return Err(self.unsupported(Outside::OpcodeExtension { opcode, field: (modrm >> 3) & 7 }));
        }
        if mode!=3 {
            if opcode==0x87 {return Err(self.unsupported(Outside::MemoryExchange));}
            let address=self.address(mode,rm,p)?;
            return Ok(match opcode {
                0x8b=>Instruction::Load {dst:reg,access:Load{address,width},fs:p.fs()},
                0x89=>Instruction::Store(Store {address,width,value:Value::Register(reg)}),
                0xc6|0xc7=>Instruction::Store(Store {address,width,value:Value::Immediate(self.move_imm(width)?)}),
                _=>unreachable!("memory ModRM profile"),
            });
        }
        if p.fs() {return Err(self.unsupported(Outside::PrefixOrOpcode(0x64)));}
        let other = Gpr::from_bits(rm, p.b());
        if matches!(opcode,0xc6|0xc7) {
            if width==Width::Byte&&!p.rex()&&rm>=4 {
                return Err(self.unsupported(Outside::NarrowEffect));
            }
            return Ok(Instruction::Move {width,dst:other,src:Value::Immediate(self.move_imm(width)?)});
        }
        if opcode == 0x87 && width != Width::Qword {
            return Err(self.unsupported(Outside::NarrowEffect));
        }
        Ok(match opcode {
            0x89 => Instruction::Move { width,dst: other, src: Value::Register(reg) },
            0x8b => Instruction::Move { width,dst: reg, src: Value::Register(other) },
            0x87 => Instruction::Exchange { left: reg, right: other },
            _ => unreachable!("covered ModRM family"),
        })
    }

    fn move_imm(&mut self,width:Width)->Result<u64,DecodeError> {
        Ok(match width {
            Width::Qword=>i64::from(i32::from_le_bytes(self.take()?)) as u64,
            Width::Dword=>u64::from(u32::from_le_bytes(self.take()?)),
            Width::Word=>u64::from(u16::from_le_bytes(self.take()?)),
            Width::Byte=>u64::from(u8::from_le_bytes(self.take()?)),
        })
    }

    fn address(&mut self, mode: u8, rm: u8, p: Prefixes) -> Result<Address, DecodeError> {
        let (base, index) = if rm == 4 {
            let [sib] = self.take()?;
            let encoded_index = (sib >> 3) & 7;
            let index = (p.x() || encoded_index != 4).then(|| ScaledIndex {
                reg: Gpr::from_bits(encoded_index, p.x()), multiplier: 1 << (sib >> 6),
            });
            let encoded_base = sib & 7;
            let base = if mode == 0 && encoded_base == 5 { Base::None }
                else { Base::Register(Gpr::from_bits(encoded_base, p.b())) };
            (base, index)
        } else if mode == 0 && rm == 5 {
            (if self.mode == Mode::Long { Base::NextRip } else { Base::None }, None)
        } else {
            (Base::Register(Gpr::from_bits(rm, p.b())), None)
        };
        let displacement = match mode {
            1 => i64::from(i8::from_le_bytes(self.take()?)),
            2 => i64::from(i32::from_le_bytes(self.take()?)),
            0 if matches!(base, Base::None | Base::NextRip) => i64::from(i32::from_le_bytes(self.take()?)),
            _ => 0,
        };
        Ok(Address { base, index, displacement })
    }
}
