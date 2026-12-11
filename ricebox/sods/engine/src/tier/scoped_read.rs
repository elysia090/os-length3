//! Reuse a single word only until this generated invocation returns. Reuse
//! requires two independent facts: the owner certifies ordinary, unobserved
//! RAM at the first successful read; this cyclic region proves the EA and
//! bytes cannot change. Never dereference a skipped branch or a zero grant.
use super::*;

pub(super) const VALID: u32 = 32;

/// No data value needs another Wasm local: LOADED is written by exactly one
/// guest site. The scalar status is initially zero; even a prepared module
/// that is shared between processes cannot carry it over an invocation.
pub(super) fn one_site(plan: &Plan) -> Option<usize> {
    let mut site = None;
    let mut writes = 0u16;
    for (i, op) in plan.operations.iter().enumerate() {
        let insn = op.rule.instruction;
        // Deliberately a whitelist. Partial writes kill the parent register.
        // A terminal return may read the return PC; it never resumes this call.
        let dst = match insn {
            Instruction::Mov(_, Operand::Register(r), _) | Instruction::Lea(_, r, _) => Some(r),
            Instruction::Alu(Alu::Compare | Alu::Test, _, Operand::Register(_), _) => None,
            Instruction::Alu(_, _, Operand::Register(r), _) => Some(r),
            Instruction::Nop | Instruction::Carry(_) | Instruction::Jump(_)
            | Instruction::Branch(_, _) | Instruction::Return(_) => None,
            _ => return None,
        };
        if let Some(r) = dst {
            writes |= 1u16.checked_shl(r.index.into())?;
        }
        if let Some((address, _)) = memory_operand(insn) {
            if address.fs || site.replace((i, address)).is_some() {
                return None;
            }
        }
    }
    let (i, address) = site?;
    for r in [address.base, address.index].into_iter().flatten() {
        if writes & 1u16.checked_shl(r.into())? != 0 {
            return None;
        }
    }
    // The region already bounds its size to 128. Only pay a test at a site
    // that can actually be revisited; an unrelated cycle is not sufficient.
    let mut visited = 0u128;
    let target = 1u128.checked_shl(i as u32)?;
    let mut work = target;
    while work != 0 {
        let j = work.trailing_zeros() as usize;
        let bit = 1u128 << j;
        work &= !bit;
        visited |= bit;
        let op = plan.operations.get(j)?;
        if matches!(op.rule.instruction, Instruction::Return(_)) {
            continue;
        }
        let mut edges = [op.taken; 2];
        if matches!(op.rule.instruction, Instruction::Branch(_, _)) {
            edges[1] = op.fallthrough;
        }
        for edge in edges {
            if let Target::Inside(k) = edge {
                let to = 1u128.checked_shl(k)?;
                if to == target {
                    return Some(i);
                }
                work |= to & !visited;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::Operation;
    use crate::rule::Rule;

    fn reg(i: u8) -> Register { Register { index:i, high:false } }
    fn addr(base:u8) -> Address {
        Address { base:Some(base), index:None, scale:0, displacement:4,
            rip:false, fs:false, narrow:false }
    }
    use crate::x86::Address;
    fn load(a:Address) -> Instruction {
        Instruction::Mov(Width::Dword, Operand::Register(reg(0)), Operand::Memory(a))
    }
    fn plan(sequence:&[Instruction]) -> Plan {
        let n=sequence.len();
        Plan{entry:4096,dependencies:vec![],handoffs:0,operations:sequence.iter().enumerate().map(|(i,insn)| {
            let target=Target::Inside(((i+1)%n) as u32);
            Operation{pc:4096+i as u64,rule:Rule{instruction:*insn,length:1},taken:target,fallthrough:target}
        }).collect()}
    }
    #[test] fn needs_an_invariant_address_no_store_and_a_cycle_through_the_read() {
        let a=addr(6);
        let add=Instruction::Alu(Alu::Add,Width::Dword,Operand::Register(reg(1)),Operand::Immediate(1));
        assert_eq!(one_site(&plan(&[load(a),add])),Some(0));
        for width in [Width::Byte,Width::Word,Width::Dword,Width::Qword] {
            let mutate=Instruction::Mov(width,Operand::Register(reg(6)),Operand::Immediate(1));
            assert_eq!(one_site(&plan(&[load(a),mutate])),None);
            assert_eq!(one_site(&plan(&[load(Address{base:None,index:Some(6),..a}),mutate])),None);
        }
        assert_eq!(one_site(&plan(&[load(a),load(a)])),None);
        assert_eq!(one_site(&plan(&[load(Address{fs:true,..a}),add])),None);
        assert_eq!(one_site(&plan(&[load(a),Instruction::Push(Width::Qword,Operand::Memory(a))])),None);
        assert_eq!(one_site(&plan(&[load(a),Instruction::Return(0)])),None);
        let mut p=plan(&[load(a),add,Instruction::Nop]);
        p.operations[2].taken=Target::Inside(1);
        assert_eq!(one_site(&p),None);
    }
}
