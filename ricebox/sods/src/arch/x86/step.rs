//! Bind the action, position and literal operands when a start is admitted.
//! Conditions, effective addresses and permissions stay dynamic.
use crate::{arch::x86::decode::Instruction, exec::rules::Rule, ir::Op};

#[derive(Clone, Copy)]
pub(crate) enum Step {
    /// A register operation, evaluated by `ir`.
    Register(Op),
    /// The same, after one load.
    Load(Op),
    Branch { cc: Option<u8>, target: u64 },
    Decoded(Family, Instruction),
}

#[derive(Clone, Copy)]
pub(crate) enum Family {
    Operands,
    Stack,
    Vector,
    Scalar,
    Boundary,
}

impl Step {
    pub(crate) fn new(pc: u64, rule: &Rule) -> Self {
        if !rule.can_chain() {
            return Self::Decoded(Family::Boundary, rule.instruction);
        }
        let next = pc.wrapping_add(u64::from(rule.length));
        match Op::lower(rule.instruction) {
            Some(Op::Branch { cc, displacement }) => Self::Branch { cc, target: next.wrapping_add_signed(displacement) },
            Some(Op::Jump(_)) | None => Self::Decoded(family(rule.instruction), rule.instruction),
            Some(op) if op.load().is_some() => Self::Load(op),
            Some(op) => Self::Register(op),
        }
    }

    /// The planner needs the original instruction. Only one representation
    /// of its operands is stored in the execution row.
    pub(crate) fn instruction(self, next: u64) -> Instruction {
        match self {
            Self::Register(op) | Self::Load(op) => op.instruction(),
            Self::Branch { cc, target } => {
                let d = target.wrapping_sub(next) as i64;
                cc.map_or(Instruction::Jump(d), |cc| Instruction::Branch(cc, d))
            }
            Self::Decoded(_, ins) => ins,
        }
    }
}

/// The interpreter routine for an instruction that stores or has an
/// effect outside `ir::Op`.
fn family(instruction: Instruction) -> Family {
    match instruction {
        Instruction::Mov(..) | Instruction::Alu(..) => Family::Operands,
        Instruction::Nop | Instruction::Carry(..) | Instruction::Lea(..) | Instruction::ByteSwap(..)
        | Instruction::Extend(..) | Instruction::Conditional(..) | Instruction::Multiply(..)
        | Instruction::BitScan(..) | Instruction::PopCount(..)
        | Instruction::Jump(..) | Instruction::Branch(..)
        | Instruction::System(..) | Instruction::Syscall | Instruction::String { .. } => unreachable!(),
        Instruction::Mmx(..) | Instruction::X87(..) | Instruction::Sse(..)
        | Instruction::VectorHalf(..)
        | Instruction::VectorSelect(..)
        | Instruction::VectorShift(..)
        | Instruction::VectorShuffle(..)
        | Instruction::SignedIntToDouble(..)
        | Instruction::StoreMxcsr(..)
        | Instruction::CompareDoubles(..)
        | Instruction::MaxDouble(..)
        | Instruction::MinDouble(..)
        | Instruction::ScalarFloat(..)
        | Instruction::ShuffleMemory(..)
        | Instruction::InsertWord(..)
        | Instruction::TruncateDouble(..)
        | Instruction::NormalScalarMath(..)
        | Instruction::VectorLoad(..)
        | Instruction::VectorStore(..)
        | Instruction::VectorLow(..)
        | Instruction::VectorScalar(..)
        | Instruction::VectorBinary(..)
        | Instruction::VectorMask(..) => Family::Vector,
        Instruction::Call(..)
        | Instruction::CountBranch(..)
        | Instruction::Indirect(..)
        | Instruction::Return(..)
        | Instruction::Push(..)
        | Instruction::Pop(..)
        | Instruction::PushFlags(..)
        | Instruction::Leave(..) => Family::Stack,
        Instruction::BitTest(..)
        | Instruction::Direction(..)
        | Instruction::ComplementCarry
        | Instruction::Exchange(..)
        | Instruction::CompareExchange(..)
        | Instruction::ExchangeAdd(..)
        | Instruction::Set(..)
        | Instruction::WideMultiply(..)
        | Instruction::Divide(..)
        | Instruction::ExtendHigh(..)
        | Instruction::DoubleShift(..)
        | Instruction::RotateCarry(..)
        | Instruction::Shift(..) => Family::Scalar,
    }
}
