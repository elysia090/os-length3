//! One mode-checked boot interval through its first typed effect.

use super::{exception, far, paged_effect, DeliveryError, Fault, InterruptReturnError, PagedDescriptorError, PagedOperandError, PagedReturnError, ProtectedOwner, WideRegisters};
use crate::{
    compiler::{self, x86::{RegisterWrite, ReturnFrame, SegmentRegister, Select, SynchronousFault, Value, TableRegister, protected::{
        self, After, Effect, Known, Layout, Operation, Outside, ReadTarget, WriteSource, DF, DF_SLOT, FLAG_SNAPSHOT, IF, IF_SLOT,
        MEMORY_ADDRESS, MEMORY_VALUE, WIDE_WORDS, X87Target,
    }}},
    execution::{Execution, Stop as CoreStop, x86::project_flags},
    model::{Algebra, Cell, Cursor, Phase, Source},
    verifieder::{self, boot::{control, paging, x87, ControlError, CpuIdError, DescriptorError, EXCLUDED_FLAGS, FlagsError, GdtSlot, LongSegment, ProtectedEntry, Segment, SegmentUse,
            PAGE, PageError, RF, admit_stack_flags, stack_image}},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Budget,
    PageBoundary,
    PageWalk(PageError),
    ModeTransition,
    OutsideLongEffect { byte:u8 },
    OutsideLongProjection { byte:u8 },
    PagedReturn(PagedReturnError),
    LongDescriptor(PagedDescriptorError),
    LongRead(PagedOperandError),
    OutsideCompatibilityEffect { byte:u8 },
    AlgebraBoundary,
    Control,
    ConditionUndetermined { false_flags:u32, true_flags:u32 },
    Selection,
    Memory,
    System,
    OutsideInstructionWindow,
    OutsideEncoding,
    OutsideMode,
    OutsideOpcode { byte: u8 },
    OutsideAlgebra { byte: u8 },
    OutsidePrivilege,
    Fetch(Fault),
    Stack(Fault),
    Data(Fault),
    OutsideStackSegment,
    OutsideDataSegment,
    Descriptor(DescriptorError),
    DescriptorRam(Fault),
    OutsideInterruptShadow,
    Flags(FlagsError),
    ControlState(ControlError),
    CpuId(CpuIdError),
    X87(x87::X87Error),
    Exception { cause:SynchronousFault, origin:u32 },
    ExceptionDenied { cause:SynchronousFault, reason:DeliveryError },
    InterruptReturnDenied(InterruptReturnError),
    CheckedCut,
}
impl From<Outside> for Stop {
    fn from(outside: Outside) -> Self {
        match outside {
            Outside::InstructionWindow { .. } => Self::OutsideInstructionWindow,
            Outside::Encoding => Self::OutsideEncoding,
            Outside::Opcode(byte) => Self::OutsideOpcode { byte },
            Outside::LongEffect(byte)=>Self::OutsideLongEffect {byte},
            Outside::Privilege => Self::OutsidePrivilege,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    pub eip: u32,
    pub flags: u32,
    pub undefined_rflags: u32,
    pub ss_shadow: bool,
    pub used: u32,
    pub retired: u32,
    pub total_retired: u64,
    pub stop: Stop,
    pub kernel_calls: u128,
    pub basis: Option<Algebra>,
    pub read: u8,
    pub written: u8,
}

#[derive(Default)]
struct Bytes { read: u8, written: u8 }

enum Publication {
    Retired(Stop,Bytes),
    Delivered { cause:SynchronousFault, origin:u32, bytes:Bytes },
}

enum Frontier {
    Boundary(Stop),
    Effect { next: u32, action: Effect },
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum CodeProfile { Protected32, Compatibility32, Long64 }

impl CodeProfile {
    fn layout(self)->Layout {
        match self {Self::Long64=>Layout::Wide,_=>Layout::Narrow}
    }
}

#[derive(Clone,Copy)]
struct Window { physical:u32, end:u32, code:CodeProfile }

struct Attempt {
    word: Vec<u64>,
    instructions: u32,
    calls: u128,
}

const BASES: [Algebra;2] = [Algebra::Affine,Algebra::BitLinear];

/// Preserve exactly the intersection of the admitted source bases. The
/// unselected rows are never bound, evaluated or used as an alternative VM.
struct Scope {
    bases:[Option<Vec<Cell>>;2],
    known:Option<Known>,
}

impl Scope {
    fn new(known:Option<Known>)->Self { Self {bases:[Some(Vec::new()),Some(Vec::new())],known} }

    fn push(&mut self,op:Operation) -> Result<After,Stop> {
        let before=self.known;
        let mut missing=false;
        let mut candidate=|a|{
            let row=op.lower(a)?;
            let known=if let Some(prior)=before {
                let Some(next)=op.prove(a,&row,prior) else {missing=true; return None};
                Some(next)
            } else {None};
            Some((row,known))
        };
        let rows=std::array::from_fn::<_,2,_>(|i| self.bases[i].as_ref().and_then(|_|candidate(BASES[i])));
        let Some((_,known))=rows.iter().flatten().next() else {
            let for_fresh=(0..BASES.len()).any(|i|self.bases[i].is_none() && candidate(BASES[i]).is_some());
            return Err(if for_fresh { Stop::AlgebraBoundary }
                else if missing {Stop::OutsideLongProjection {byte:op.opcode}}
                else {Stop::OutsideAlgebra {byte:op.opcode}});
        };
        self.known=*known;
        for (out,row) in self.bases.iter_mut().zip(rows) {
            if let (Some(cells),Some((cell,known)))=(&mut *out,row) {
                debug_assert_eq!(known,self.known);
                cells.push(cell);
            } else { *out=None; }
        }
        Ok(op.after)
    }

    fn select(self)->(Algebra,Vec<Cell>) {
        BASES.into_iter().zip(self.bases).find_map(|(a,rows)|Some((a,rows?)))
            .expect("rejected source leaves the previous scope unchanged")
    }
}

impl ProtectedOwner<'_> {
    pub fn run(&mut self, budget: u32) -> Cut {
        if budget == 0 { return self.result(0, 0, Stop::Budget, 0, None, Bytes::default()); }
        let (before,code)=match self.current_profile() {
            Ok(profile)=>profile,
            Err(stop)=>return self.result(0,0,stop,0,None,Bytes::default()),
        };
        let window=match self.window(before,code) {
            Ok(window)=>window,
            Err(stop)=>return self.result(0,0,stop,0,None,Bytes::default()),
        };
        let wide=if code==CodeProfile::Long64 {self.long.as_ref()} else {None};
        let mut scope=Scope::new(wide.map(|wide|wide.known));
        let (eip,end)=self.capture(before,window,budget,&mut scope);
        let known=scope.known;
        let (basis,cells)=scope.select();
        if cells.is_empty() {
            let Frontier::Boundary(stop) = end else { unreachable!("frontier has its own cell") };
            return self.result(0, 0, stop, 0, None, Bytes::default());
        }
        let Some(Attempt { word, instructions, calls }) = funded(basis,cells,before,wide,budget) else {
            return self.result(0, 0, Stop::CheckedCut, 0, None, Bytes::default());
        };
        let Some(mut state) = publish_quiet(before, eip, &word,code.layout()) else {
            return self.result(0, 0, Stop::CheckedCut, 0, None, Bytes::default());
        };
        let quiet=instructions-u32::from(matches!(end,Frontier::Effect { .. }));
        let max_retired=if matches!(end,Frontier::Effect {action:Effect::Fault(_),..}) {quiet} else {instructions};
        if self.retired.checked_add(u64::from(max_retired)).is_none() {
            return self.result(0, 0, Stop::CheckedCut, 0, None, Bytes::default());
        }
        let mut projection=known.map(|known|WideRegisters::projected(known,&word));
        if quiet != 0 {
            state.ss_shadow=false;
            clear_resume(&mut state);
        }
        let (retired, stop, bytes) = match end {
            Frontier::Boundary(stop) => (instructions, stop, Bytes::default()),
            Frontier::Effect { next, action } => match self.observe(&mut state, projection.as_mut(), &word, next, action,window) {
                Ok(Publication::Retired(stop,bytes)) => {
                    if !matches!(action,Effect::Return {frame:ReturnFrame::Interrupt}) {
                        clear_resume(&mut state);
                    }
                    (instructions,if instructions==budget {Stop::Budget} else {stop},bytes)
                },
                Ok(Publication::Delivered {cause,origin,bytes})=>(quiet,Stop::Exception {cause,origin},bytes),
                Err(stop)=>(quiet,stop,Bytes::default()),
            },
        };
        // No callback or other access can observe this before all state,
        // memory and retirement from the checked owner interval are ready.
        if let Some(wide)=projection {
            self.long=Some(wide);
        } else if code==CodeProfile::Compatibility32
            && state.segments.get(SegmentRegister::Cs).is_some_and(Segment::flat_long_code)
        {
            self.long=Some(WideRegisters::handoff(state.gpr));
        }
        self.state = state;
        self.retired += u64::from(retired);
        self.result(instructions,retired,stop,calls,Some(basis),bytes)
    }

    fn current_profile(&self) -> Result<(ProtectedEntry,CodeProfile),Stop> {
        // Cached CS/SS/DS from the handoff are flat and present. A20 is on.
        // No external IRQ/NMI/debug or virtual interrupt source exists here.
        let s = self.state;
        let cs=s.segments.get(SegmentRegister::Cs).ok_or(Stop::OutsideMode)?;
        if s.rflags & (EXCLUDED_FLAGS & !RF) != 0
            || s.rflags & RF != 0 && !control::unpaged(&s)
        {return Err(Stop::OutsideMode);}
        if control::ia32e4(&s) && cs.flat_long_code() {
            return self.long.as_ref().map(|_|(s,CodeProfile::Long64)).ok_or(Stop::OutsideMode);
        }
        if !cs.flat_code()
            || ![SegmentRegister::Ds,SegmentRegister::Es,SegmentRegister::Ss].into_iter()
                .all(|r| s.segments.get(r).is_some_and(Segment::flat_data))
        { return Err(Stop::OutsideMode); }
        let code=if control::unpaged(&s) { CodeProfile::Protected32 }
            else if control::ia32e4(&s) { CodeProfile::Compatibility32 }
            else { return Err(Stop::OutsideMode) };
        Ok((s,code))
    }

    fn window(&mut self,state:ProtectedEntry,code:CodeProfile)->Result<Window,Stop> {
        let end=state.eip.checked_add(PAGE-state.eip%PAGE).ok_or(Stop::OutsideMode)?;
        let physical=if code==CodeProfile::Protected32 { state.eip & !(PAGE-1) } else {
            let page=paging::access_page(state.cr3,u64::from(state.eip),paging::Access::Fetch,|interval|{
                let mut bytes=[0;8];
                self.read_claimed(interval,&mut bytes);
                bytes
            }).map_err(Stop::PageWalk)?;
            // This owner authorized every entry as ordinary RAM, and no
            // table page aliases this code window. Publish only A, not D.
            for (at,value) in page.marks() {
                self.write_claimed(at..at+1,&[value]);
            }
            page.physical()
        };
        Ok(Window {physical,end,code})
    }

    fn capture(&self, state: ProtectedEntry, window:Window, budget: u32, scope: &mut Scope) -> (u32, Frontier) {
        let mut cursor = state.eip;
        let end=window.end;
        let x87_unavailable=x87::unavailable(state.cr0);
        for _ in 0..budget {
            if cursor == end { return (cursor, Frontier::Boundary(Stop::PageBoundary)); }
            match self.fetch(state,cursor,window).and_then(|op|{
                if window.code==CodeProfile::Compatibility32 && matches!(op.after,After::Effect {action,..}
                    if !matches!(action,Effect::Return {frame:ReturnFrame::Far}))
                {
                    Err(Stop::OutsideCompatibilityEffect {byte:op.opcode})
                } else if matches!(op.after,After::Effect {action:Effect::CpuId,..}) && self.boot.cpu_profile().is_none() {
                    Err(Stop::CpuId(CpuIdError::NoManifest))
                } else {
                    // CR0 cannot change inside this quiet prefix. A proved
                    // device fault outranks the operand or a status read.
                    scope.push(op.x87_gate(x87_unavailable))
                }
            }) {
                Ok(After::Next(next)) => {
                    debug_assert!(cursor < next && next <= end);
                    cursor = next;
                }
                Ok(After::Effect { next, action }) => {
                    return (cursor,Frontier::Effect { next,action });
                }
                Err(stop) => return (cursor, Frontier::Boundary(stop)),
            }
        }
        (cursor, Frontier::Boundary(Stop::Budget))
    }

    fn fetch(&self, state: ProtectedEntry, cursor: u32, window: Window) -> Result<Operation, Stop> {
        let mut code = [0; 15];
        let max = code.len().min((window.end - cursor) as usize);
        let mut present = 0;
        loop {
            let cs = state.segments.get(SegmentRegister::Cs).expect("admitted code segment");
            match protected::decode(&code[..present],cursor,cs.selector,state.rflags,window.code.layout()) {
                Err(Outside::InstructionWindow { need }) if need > present && need <= max => {
                    let at=window.physical | (cursor & (PAGE-1));
                    self.read(at + present as u32, &mut code[present..need]).map_err(Stop::Fetch)?;
                    present = need;
                }
                result => return result.map_err(Into::into),
            }
        }
    }

    fn observe(&mut self, state:&mut ProtectedEntry, projection:Option<&mut WideRegisters>,
               word:&[u64], mut next:u32, action:Effect, window:Window)
        -> Result<Publication,Stop>
    {
        let layout=window.code.layout();
        let linear=word[layout.slot(MEMORY_ADDRESS)];
        let address=linear as u32;
        let shadow = matches!(action,Effect::LoadSegment { register: SegmentRegister::Ss });
        if shadow && state.ss_shadow { return Err(Stop::OutsideInterruptShadow); }
        let (stop, bytes) = match action {
            Effect::Read { target:ReadTarget::Gpr(write), advance:false,.. }
                if window.code==CodeProfile::Long64 =>
            {
                let wide=projection.ok_or(Stop::CheckedCut)?;
                let mut effect=paged_effect::Transaction::new(self,state.cr3,window.physical);
                let value=effect.data(linear,write.width).map_err(Stop::LongRead)?;
                effect.seal().publish();
                let value=wide.loaded(write,value);
                if let Some(low)=state.gpr.get_mut(write.register.index()) { *low=value as u32; }
                (Stop::Memory,Bytes {read:(write.width.bits()/8) as u8,written:0})
            }
            Effect::Read { target, stack, advance } => {
                let width=match target {
                    ReadTarget::Select(select)=>(select.width.bits()/8) as u32,
                    _=>4,
                };
                let mut bytes=[0;4];
                let fault=segment_extent(address,stack,width)?;
                // CMOV reads the complete source even when the test is false.
                self.read(address,&mut bytes[..width as usize]).map_err(fault)?;
                let value=u32::from_le_bytes(bytes);
                match target {
                    ReadTarget::Gpr(dst)=>state.gpr[dst.register.index()]=value,
                    ReadTarget::Select(select)=>commit_select32(state,select,value),
                    ReadTarget::FlagsImage=>{
                        // Both masks and ESP belong to the same prepared commit.
                        let candidate=admit_stack_flags(state.rflags,state.undefined_rflags,value)
                            .map_err(Stop::Flags)?;
                        (state.rflags,state.undefined_rflags)=candidate;
                    }
                }
                if advance { state.gpr[4]=word[MEMORY_VALUE] as u32; }
                let stop=if matches!(target,ReadTarget::Select(_)) {Stop::Selection} else {Stop::Memory};
                (stop,Bytes {read:width as u8,written:0})
            }
            Effect::CompareExchange8 { stack } => {
                let fault=segment_extent(address,stack,8)?;
                let expected=register_pair(state.gpr[0],state.gpr[2]);
                let replacement=register_pair(state.gpr[3],state.gpr[1]);
                let mismatch=self.modify_ram(address,|observed:[u8;8]|{
                    let found=u64::from_le_bytes(observed);
                    if found==expected { (replacement.to_le_bytes(),None) }
                    else { (observed,Some(found)) }
                }).map_err(fault)?;
                const ZF:u32=1<<6;
                state.rflags=(state.rflags & !ZF) | (u32::from(mismatch.is_none()) * ZF);
                state.undefined_rflags&=!ZF;
                if let Some(found)=mismatch {
                    state.gpr[0]=found as u32;
                    state.gpr[2]=(found>>32) as u32;
                }
                (Stop::Memory,Bytes {read:8,written:8})
            }
            Effect::Fault(cause) => {
                // This is the first not-retired instruction in the checked
                // prefix. Delivery does not execute it or fetch the handler.
                let origin=state.eip;
                let receipt=exception::prepare(self,state,cause,origin..next)
                    .map_err(|reason|Stop::ExceptionDenied {cause,reason})?;
                receipt.publish(state);
                return Ok(Publication::Delivered {cause,origin,bytes:Bytes {read:16,written:12}});
            }
            Effect::X87Reset => {
                self.x87=Some(x87::ControlView::initialized());
                (Stop::System,Bytes::default())
            }
            Effect::X87Read(target) => {
                let view=self.x87.ok_or(Stop::X87(x87::X87Error::UnknownAtHandoff))?;
                let register=match target {
                    X87Target::Ax=>x87::Register::Status,
                    X87Target::Memory {..}=>x87::Register::Control,
                };
                let (value,changed)=view.observe(register).map_err(Stop::X87)?;
                let receipt=match target {
                    X87Target::Ax=>{
                        state.gpr[0]=(state.gpr[0]&0xffff0000)|u32::from(value);
                        (Stop::System,Bytes::default())
                    }
                    X87Target::Memory {stack}=>{
                        let fault=segment_extent(address,stack,2)?;
                        self.write(address,&value.to_le_bytes()).map_err(fault)?;
                        (Stop::Memory,Bytes {read:0,written:2})
                    }
                };
                self.x87=Some(changed);
                receipt
            }
            Effect::CpuId => {
                let profile=self.boot.cpu_profile().ok_or(Stop::CpuId(CpuIdError::NoManifest))?;
                let reply=profile.query(state.gpr[0],state.gpr[1]).map_err(Stop::CpuId)?;
                state.gpr[..4].copy_from_slice(&reply.encoding_order());
                (Stop::System,Bytes::default())
            }
            Effect::Control(access) => {
                let change = control::prepare(state,access).map_err(Stop::ControlState)?;
                let activated=change.publish(state);
                (if activated {Stop::ModeTransition} else {Stop::System},Bytes::default())
            }
            Effect::Select(select) => {
                commit_select32(state,select,word[MEMORY_VALUE] as u32);
                (Stop::Selection,Bytes::default())
            }
            Effect::Write { source, stack, advance, control } => {
                let value=match source {
                    WriteSource::Projected=>word[MEMORY_VALUE] as u32,
                    WriteSource::FlagsImage=>stack_image(state.rflags),
                };
                let fault = segment_extent(address,stack,4)?;
                self.write(address,&value.to_le_bytes()).map_err(fault)?;
                if advance { state.gpr[4] = address; }
                (if control { Stop::Control } else { Stop::Memory }, Bytes { read: 0, written: 4 })
            }
            Effect::Branch {condition,taken} => {
                // A branch to the same successor does not observe a
                // condition in this owner (no branch/debug event source).
                if taken!=next && condition.decide32(state.rflags,state.undefined_rflags)
                    .map_err(|(false_flags,true_flags)|Stop::ConditionUndetermined {false_flags,true_flags})?
                {
                    next=taken;
                }
                (Stop::Control,Bytes::default())
            }
            Effect::Return { frame:ReturnFrame::Far } if window.code==CodeProfile::Compatibility32 => {
                let prepared=far::prepare(self,state,window.physical,address,word[MEMORY_VALUE] as u32)
                    .map_err(Stop::PagedReturn)?;
                let (target,written)=prepared.publish(state);
                next=target;
                (Stop::ModeTransition,Bytes {read:16,written})
            }
            Effect::Return { frame:ReturnFrame::Interrupt } => {
                debug_assert!(window.code==CodeProfile::Protected32);
                let receipt=exception::return_from(self,state,address,word[MEMORY_VALUE] as u32)
                    .map_err(Stop::InterruptReturnDenied)?;
                receipt.publish(state);
                next=state.eip;
                (Stop::Control,Bytes {read:20,written:0})
            }
            Effect::Return { frame } => {
                let width=4*frame.words();
                let fault=segment_extent(address,true,width)?;
                let mut stack=[0;8];
                self.read(address,&mut stack[..width as usize]).map_err(fault)?;
                let [i0,i1,i2,i3,s0,s1,_,_]=stack;
                let mut bytes=Bytes {read:width as u8,written:0};
                if frame==ReturnFrame::Far {
                    // Same privilege, no stack switch. High half of the
                    // second stack word is ignored; the code limit is full.
                    let selector=u16::from_le_bytes([s0,s1]);
                    let (code,written)=self.load_segment(state.gdtr,selector,SegmentUse::Code)?;
                    state.segments.loaded(SegmentRegister::Cs,code);
                    bytes.read+=8;
                    bytes.written=written;
                }
                next=u32::from_le_bytes([i0,i1,i2,i3]);
                state.gpr[4]=word[MEMORY_VALUE] as u32;
                (Stop::Control,bytes)
            }
            Effect::ReadTable { table, stack } => {
                let mut pointer = [0; 6];
                let fault = segment_extent(address,stack,6)?;
                self.read(address,&mut pointer).map_err(fault)?;
                let [l0,l1,b0,b1,b2,b3] = pointer;
                let register = (u32::from_le_bytes([b0,b1,b2,b3]),u16::from_le_bytes([l0,l1]));
                // Loading the table register neither fetches its new table
                // contents nor reloads any hidden segment descriptor.
                match table {
                    TableRegister::Gdt => state.gdtr = register,
                    TableRegister::Idt => state.idtr = register,
                }
                (Stop::System, Bytes { read: 6, written: 0 })
            }
            Effect::LoadSegment { register } if window.code==CodeProfile::Long64 => {
                let cpl=(state.segments.selector(SegmentRegister::Cs).expect("admitted CS")&3) as u8;
                let selector=word[layout.slot(MEMORY_VALUE)] as u16;
                let bytes=match LongSegment::checked(state.gdtr,cpl,register,selector).map_err(Stop::Descriptor)? {
                    LongSegment::Null(value)=>{
                        value.publish(&mut state.segments);
                        Bytes::default()
                    }
                    LongSegment::Descriptor(slot)=>{
                        let mut effect=paged_effect::Transaction::new(self,state.cr3,window.physical);
                        let segment=effect.descriptor(slot,SegmentUse::Data,state.cr0)
                            .map_err(Stop::LongDescriptor)?;
                        let written=effect.seal().publish();
                        state.segments.loaded(register,segment);
                        Bytes {read:8,written}
                    }
                };
                (Stop::System,bytes)
            }
            Effect::LoadSegment { register } => {
                let (segment,written) = self.load_segment(state.gdtr,word[MEMORY_VALUE] as u16,SegmentUse::Data)?;
                state.segments.loaded(register,segment);
                (Stop::System, Bytes { read: 8,written })
            }
        };
        state.ss_shadow = shadow;
        state.eip = next;
        Ok(Publication::Retired(stop,bytes))
    }

    fn load_segment(&mut self, table: (u32,u16), selector: u16, purpose: SegmentUse)
        -> Result<(Segment,u8),Stop>
    {
        let slot = GdtSlot::checked(table,selector).map_err(Stop::Descriptor)?;
        let mut bytes = [0;8];
        self.read(slot.address(),&mut bytes).map_err(Stop::DescriptorRam)?;
        let (segment,update) = slot.admit(bytes,purpose).map_err(Stop::Descriptor)?;
        if let Some((address,access)) = update {
            // This owner is the only observer of these writable RAM bytes.
            // Publish the cache only after the exact A-bit change succeeds.
            self.write(address,&[access]).map_err(Stop::DescriptorRam)?;
        }
        Ok((segment,u8::from(update.is_some())))
    }

    fn result(&self, used: u32, retired: u32, stop: Stop, kernel_calls: u128, basis: Option<Algebra>, bytes: Bytes) -> Cut {
        Cut {
            eip: self.state.eip,
            flags: self.state.rflags,
            undefined_rflags: self.state.undefined_rflags,
            ss_shadow: self.state.ss_shadow,
            used,
            retired,
            total_retired: self.retired,
            stop,
            kernel_calls,
            basis,
            read: bytes.read,
            written: bytes.written,
        }
    }
}

// With no debug source or task transition, ordinary completed instructions
// cannot observe the prior RF. A refusal is not an attempted CPU fault.
fn clear_resume(state:&mut ProtectedEntry) {
    state.rflags&=!RF;
    state.undefined_rflags&=!RF;
}

fn register_pair(low:u32,high:u32)->u64 { (u64::from(high)<<32)|u64::from(low) }

fn commit_select32(state:&mut ProtectedEntry,select:Select,source:u32) {
    if select.condition.holds(u64::from(state.rflags)) {
        let dst=&mut state.gpr[select.dst.index()];
        let write=RegisterWrite {register:select.dst,width:select.width,value:Value::Loaded};
        *dst=write.merge(u64::from(*dst),u64::from(source)) as u32;
    }
}

fn segment_extent(address: u32, stack: bool, width: u32) -> Result<fn(Fault) -> Stop,Stop> {
    if address.checked_add(width - 1).is_none() {
        return Err(if stack { Stop::OutsideStackSegment } else { Stop::OutsideDataSegment });
    }
    Ok(if stack { Stop::Stack } else { Stop::Data })
}

fn publish_quiet(mut state: ProtectedEntry,eip:u32,word:&[u64],layout:Layout)->Option<ProtectedEntry> {
    let (df,intr)=(word[layout.slot(DF_SLOT)],word[layout.slot(IF_SLOT)]);
    if df > 1 || intr > 1 { return None; }
    for (register, &wide) in state.gpr.iter_mut().zip(word) {
        *register = wide as u32;
    }
    let flags = (state.rflags & !(DF | IF)) | ((df as u32) * DF) | ((intr as u32) * IF);
    let status=&word[layout.slot(FLAG_SNAPSHOT)..];
    let (flags,undefined)=project_flags(u64::from(flags),status);
    if status[2]!=0 {
        // All admitted status producers replace the status mask together.
        state.undefined_rflags=u32::try_from(undefined).ok()?;
    }
    // Canonical representative, not a claim that the hardware bit is zero.
    // This makes grouped and split grants agree even across undefined AF.
    state.rflags=u32::try_from(flags).ok()? & !state.undefined_rflags;
    state.eip = eip;
    Some(state)
}

fn funded(algebra:Algebra,cells:Vec<Cell>,state:ProtectedEntry,wide:Option<&WideRegisters>,
          budget:u32)->Option<Attempt>
{
    let count=u32::try_from(cells.len()).ok()?;
    let layout=if wide.is_some() {Layout::Wide} else {Layout::Narrow};
    let source = Source {
        words: layout.words(),
        algebra,
        phases: vec![Phase { next: None, cells }],
    };
    let candidate = compiler::compile(&source).ok()?;
    let plan = verifieder::verify(&source, &candidate).ok()?;
    let mut input=[0;WIDE_WORDS];
    if let Some(wide)=wide { input[..16].copy_from_slice(&wide.words); }
    else {
        for (word,register) in input.iter_mut().zip(state.gpr) { *word=u64::from(register); }
    }
    input[layout.slot(DF_SLOT)]=u64::from(state.rflags & DF != 0);
    input[layout.slot(IF_SLOT)]=u64::from(state.rflags & IF != 0);
    let mut execute=Execution::new(plan,&input[..layout.words()],Cursor {phase:0,at:0}).ok()?;
    let cut = execute.grant(u64::from(budget));
    if cut.stop != CoreStop::Exit || cut.pc != (Cursor { phase: 0, at: count as usize })
        || cut.used != u64::from(count) || cut.retired != u64::from(count)
    {
        return None;
    }
    if cut.words.len()!=layout.words() {return None;}
    Some(Attempt {word:cut.words,instructions:count,calls:cut.work.wasm_calls})
}

#[cfg(test)]
#[path = "interval_tests.rs"]
mod tests;
