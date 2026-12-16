use super::{Alu, Operand, RecordWitness, Register, RuleRecord, Width, learning};
use crate::{learning::RuleBytes, rule::Rule};

fn records(value: u8) -> Vec<u8> {
    let register = Register {index: 12, high: false};
    let op = crate::x86::Instruction::Alu(
        Alu::Add,
        Width::Dword,
        Operand::Register(register),
        Operand::Immediate(u64::from(value)),
    );
    learning::record_bytes(&RuleRecord {
        bytes: RuleBytes::from_slice(&[0x41, 0x83, 0xc4, value]),
        rule: Rule::new(op, 4),
    })
}

#[test]
fn prepared_entry_requires_the_exact_original_records() {
    let first = records(7);
    let second = records(8);
    assert_eq!(first.len(), second.len());
    let witness = RecordWitness(first.clone());
    assert!(witness.matches(&records(7)));
    assert!(!witness.matches(&second));
    assert!(!witness.matches(&first[..first.len() - 1]));
    assert!(witness.matches(&first));
}
