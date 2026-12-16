//! One checked protected32 interval, ending at the first memory frontier.

use super::{Fault, ProtectedOwner};
use crate::{
    compiler::{self, x86::{ReturnFrame, SegmentRegister, TableRegister, protected::{
        self, After, Memory, Operation, Outside, ReadTarget, WriteSource, DF, DF_SLOT, FLAG_SNAPSHOT, IF, IF_SLOT,
        MEMORY_ADDRESS, MEMORY_VALUE, WORDS,
    }}},
    execution::{Execution, Stop as CoreStop, x86::project_flags},
    model::{Algebra, Cell, Cursor, Phase, Source},
    verifieder::{self, boot::{DescriptorError, EXCLUDED_FLAGS, FlagsError, GdtSlot, ProtectedEntry, Segment, SegmentUse,
            PAGE, admit_stack_flags, stack_image}},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Budget,
    PageBoundary,
    AlgebraBoundary,
    Control,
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
    CheckedCut,
}
impl From<Outside> for Stop {
    fn from(outside: Outside) -> Self {
        match outside {
            Outside::InstructionWindow { .. } => Self::OutsideInstructionWindow,
            Outside::Encoding => Self::OutsideEncoding,
            Outside::Opcode(byte) => Self::OutsideOpcode { byte },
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

enum Frontier {
    Boundary(Stop),
    Memory { next: u32, action: Memory },
}

struct Attempt {
    word: [u64; WORDS],
    instructions: u32,
    calls: u128,
}

const BASES: [Algebra;2] = [Algebra::Affine,Algebra::BitLinear];

/// Preserve exactly the intersection of the admitted source bases. The
/// unselected rows are never bound, evaluated or used as an alternative VM.
struct Scope([Option<Vec<Cell>>;2]);

impl Scope {
    fn new() -> Self { Self([Some(Vec::new()),Some(Vec::new())]) }

    fn push(&mut self,op:Operation) -> Result<After,Stop> {
        let rows=std::array::from_fn::<_,2,_>(|i| self.0[i].as_ref().and_then(|_|op.lower(BASES[i])));
        if rows.iter().all(Option::is_none) {
            let for_fresh=(0..BASES.len()).any(|i|self.0[i].is_none() && op.lower(BASES[i]).is_some());
            return Err(if for_fresh { Stop::AlgebraBoundary } else { Stop::OutsideAlgebra { byte:op.opcode } });
        }
        for (out,row) in self.0.iter_mut().zip(rows) {
            if let (Some(cells),Some(cell))=(&mut *out,row) { cells.push(cell); }
            else { *out=None; }
        }
        Ok(op.after)
    }

    fn select(self)->(Algebra,Vec<Cell>) {
        BASES.into_iter().zip(self.0).find_map(|(a,rows)|Some((a,rows?)))
            .expect("rejected source leaves the previous scope unchanged")
    }
}

impl ProtectedOwner<'_> {
    pub fn run(&mut self, budget: u32) -> Cut {
        if budget == 0 { return self.result(0, 0, Stop::Budget, 0, None, Bytes::default()); }
        let Some(before) = self.current_profile() else {
            return self.result(0, 0, Stop::OutsideMode, 0, None, Bytes::default());
        };
        let mut scope=Scope::new();
        let (eip,end)=self.capture(before,budget,&mut scope);
        let (basis,cells)=scope.select();
        if cells.is_empty() {
            let Frontier::Boundary(stop) = end else { unreachable!("frontier has its own cell") };
            return self.result(0, 0, stop, 0, None, Bytes::default());
        }
        let Some(Attempt { word, instructions, calls }) = funded(basis,cells,before,budget) else {
            return self.result(0, 0, Stop::CheckedCut, 0, None, Bytes::default());
        };
        let Some(mut state) = publish_quiet(before, eip, &word) else {
            return self.result(0, 0, Stop::CheckedCut, 0, None, Bytes::default());
        };
        if self.retired.checked_add(u64::from(instructions)).is_none() {
            return self.result(0, 0, Stop::CheckedCut, 0, None, Bytes::default());
        }
        let quiet = instructions - u32::from(matches!(end,Frontier::Memory { .. }));
        if quiet != 0 { state.ss_shadow = false; }
        let (retired, stop, bytes) = match end {
            Frontier::Boundary(stop) => (instructions, stop, Bytes::default()),
            Frontier::Memory { next, action } => match self.observe(&mut state, &word, next, action) {
                Ok((stop, bytes)) => (
                    instructions,
                    if instructions == budget { Stop::Budget } else { stop },
                    bytes,
                ),
                Err(stop) => (instructions - 1, stop, Bytes::default()),
            },
        };
        // No callback or other access can observe this before all state,
        // memory and retirement from the checked owner interval are ready.
        self.state = state;
        self.retired += u64::from(retired);
        self.result(instructions,retired,stop,calls,Some(basis),bytes)
    }

    fn current_profile(&self) -> Option<ProtectedEntry> {
        // Cached CS/SS/DS from the handoff are flat and present. A20 is on.
        // No external IRQ/NMI/debug or virtual interrupt source exists here.
        let s = self.state;
        (s.segments.get(SegmentRegister::Cs).is_some_and(Segment::flat_code)
            && [SegmentRegister::Ds,SegmentRegister::Es,SegmentRegister::Ss].into_iter()
                .all(|r| s.segments.get(r).is_some_and(Segment::flat_data))
            && s.cr0 == 0x11 && s.cr3 == 0 && s.cr4 == 0 && s.efer == 0
            && s.rflags & EXCLUDED_FLAGS == 0).then_some(s)
    }

    fn capture(&self, state: ProtectedEntry, budget: u32, scope: &mut Scope) -> (u32, Frontier) {
        let mut cursor = state.eip;
        let Some(end) = cursor.checked_add(PAGE - cursor % PAGE) else {
            return (cursor, Frontier::Boundary(Stop::OutsideMode));
        };
        for _ in 0..budget {
            if cursor == end { return (cursor, Frontier::Boundary(Stop::PageBoundary)); }
            match self.fetch(state,cursor,end).and_then(|op|scope.push(op)) {
                Ok(After::Next(next)) => {
                    debug_assert!(cursor < next && next <= end);
                    cursor = next;
                }
                Ok(After::Memory { next, action }) => {
                    return (cursor,Frontier::Memory { next,action });
                }
                Err(stop) => return (cursor, Frontier::Boundary(stop)),
            }
        }
        (cursor, Frontier::Boundary(Stop::Budget))
    }

    fn fetch(&self, state: ProtectedEntry, cursor: u32, page_end: u32) -> Result<Operation, Stop> {
        let mut code = [0; 15];
        let max = code.len().min((page_end - cursor) as usize);
        let mut present = 0;
        loop {
            let cs = state.segments.get(SegmentRegister::Cs).expect("admitted code segment");
            match protected::decode(&code[..present],cursor,cs.selector,state.rflags) {
                Err(Outside::InstructionWindow { need }) if need > present && need <= max => {
                    self.read(cursor + present as u32, &mut code[present..need]).map_err(Stop::Fetch)?;
                    present = need;
                }
                result => return result.map_err(Into::into),
            }
        }
    }

    fn observe(&mut self, state: &mut ProtectedEntry, word: &[u64; WORDS], mut next: u32, action: Memory)
        -> Result<(Stop, Bytes), Stop>
    {
        let address = word[MEMORY_ADDRESS] as u32;
        let shadow = matches!(action,Memory::LoadSegment { register: SegmentRegister::Ss });
        if shadow && state.ss_shadow { return Err(Stop::OutsideInterruptShadow); }
        let (stop, bytes) = match action {
            Memory::Read { target, stack, advance } => {
                let mut bytes=[0;4];
                let fault=segment_extent(address,stack,4)?;
                self.read(address,&mut bytes).map_err(fault)?;
                let value=u32::from_le_bytes(bytes);
                match target {
                    ReadTarget::Gpr(dst)=>state.gpr[dst]=value,
                    ReadTarget::FlagsImage=>{
                        // Both masks and ESP belong to the same prepared commit.
                        let candidate=admit_stack_flags(state.rflags,state.undefined_rflags,value)
                            .map_err(Stop::Flags)?;
                        (state.rflags,state.undefined_rflags)=candidate;
                    }
                }
                if advance { state.gpr[4]=word[MEMORY_VALUE] as u32; }
                (Stop::Memory, Bytes { read: 4, written: 0 })
            }
            Memory::Write { source, stack, advance, control } => {
                let value=match source {
                    WriteSource::Projected=>word[MEMORY_VALUE] as u32,
                    WriteSource::FlagsImage=>stack_image(state.rflags),
                };
                let fault = segment_extent(address,stack,4)?;
                self.write(address,&value.to_le_bytes()).map_err(fault)?;
                if advance { state.gpr[4] = address; }
                (if control { Stop::Control } else { Stop::Memory }, Bytes { read: 0, written: 4 })
            }
            Memory::Return { frame } => {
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
            Memory::ReadTable { table, stack } => {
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
            Memory::LoadSegment { register } => {
                let (segment,written) = self.load_segment(state.gdtr,word[MEMORY_VALUE] as u16,SegmentUse::Data)?;
                state.segments.loaded(register,segment);
                (Stop::System, Bytes { read: 8,written })
            }
        };
        state.ss_shadow = shadow;
        state.eip = next;
        Ok((stop, bytes))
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

fn segment_extent(address: u32, stack: bool, width: u32) -> Result<fn(Fault) -> Stop,Stop> {
    if address.checked_add(width - 1).is_none() {
        return Err(if stack { Stop::OutsideStackSegment } else { Stop::OutsideDataSegment });
    }
    Ok(if stack { Stop::Stack } else { Stop::Data })
}

fn publish_quiet(mut state: ProtectedEntry, eip: u32, word: &[u64; WORDS]) -> Option<ProtectedEntry> {
    let (df, intr) = (word[DF_SLOT], word[IF_SLOT]);
    if df > 1 || intr > 1 { return None; }
    for (register, &wide) in state.gpr.iter_mut().zip(word) {
        *register = wide as u32;
    }
    let flags = (state.rflags & !(DF | IF)) | ((df as u32) * DF) | ((intr as u32) * IF);
    let status=&word[FLAG_SNAPSHOT..];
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

fn funded(algebra:Algebra,cells:Vec<Cell>,state:ProtectedEntry,budget:u32)->Option<Attempt> {
    let count = u32::try_from(cells.len()).ok()?;
    let source = Source {
        words: WORDS,
        algebra,
        phases: vec![Phase { next: None, cells }],
    };
    let candidate = compiler::compile(&source).ok()?;
    let plan = verifieder::verify(&source, &candidate).ok()?;
    let mut input = [0; WORDS];
    for (word, register) in input.iter_mut().zip(state.gpr) {
        *word = u64::from(register);
    }
    input[DF_SLOT] = u64::from(state.rflags & DF != 0);
    input[IF_SLOT] = u64::from(state.rflags & IF != 0);
    let mut execute = Execution::new(plan, &input, Cursor { phase: 0, at: 0 }).ok()?;
    let cut = execute.grant(u64::from(budget));
    if cut.stop != CoreStop::Exit || cut.pc != (Cursor { phase: 0, at: count as usize })
        || cut.used != u64::from(count) || cut.retired != u64::from(count)
    {
        return None;
    }
    Some(Attempt { word: cut.words.try_into().ok()?, instructions: count, calls: cut.work.wasm_calls })
}

#[cfg(test)]
#[path = "interval_tests.rs"]
mod tests;
