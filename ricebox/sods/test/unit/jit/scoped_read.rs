use super::*;
use crate::jit::region::Operation;
use crate::exec::rules::Rule;

fn reg(i: u8) -> Register { Register { index:i, high:false } }
fn addr(base:u8) -> Address {
    Address { base:Some(base), index:None, scale:0, displacement:4,
        rip:false, segment:crate::arch::x86::decode::Segment::Flat, narrow:false }
}
use crate::arch::x86::decode::Address;
fn load(a:Address) -> Instruction {
    Instruction::Mov(Width::Dword, Operand::Register(reg(0)), Operand::Memory(a))
}
fn plan(sequence:&[Instruction]) -> Plan {
    let n=sequence.len();
    Plan{entry:4096,dependencies:vec![],handoffs:0, fanout: Vec::new(), tree: false,operations:sequence.iter().enumerate().map(|(i,insn)| {
        let target=Target::Inside(((i+1)%n) as u32);
        Operation{pc:4096+i as u64,rule:Rule::new(*insn,1),taken:target,fallthrough:target}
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
    assert_eq!(one_site(&plan(&[load(Address{segment:crate::arch::x86::decode::Segment::Fs,..a}),add])),None);
    assert_eq!(one_site(&plan(&[load(a),Instruction::Push(Width::Qword,Operand::Memory(a))])),None);
    assert_eq!(one_site(&plan(&[load(a),Instruction::Return(0)])),None);
    let mut p=plan(&[load(a),add,Instruction::Nop]);
    p.operations[2].taken=Target::Inside(1);
    assert_eq!(one_site(&p),None);
}
