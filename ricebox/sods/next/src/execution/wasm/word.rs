//! Independently check and lower the emitted, straight-line Wasm schema.
//! Execution consumes only the terms reconstructed from the checked bytes.
use crate::model::{WASM_PAGE, circuit::{Op, Span, Term}};
use super::{WireError, byte, expect};

#[derive(Debug)]
pub(crate) struct WordModule {
    inputs: usize,
    spans: Vec<Span>,
}

fn index(bytes: &mut &[u8]) -> Result<usize, WireError> {
    let original = bytes.len();
    let value = super::u32_leb(bytes)?;
    if original - bytes.len() > 1 && value >> (7 * (original - bytes.len() - 1)) == 0 {
        return Err(WireError);
    }
    Ok(value)
}

fn address(bytes: &mut &[u8], words: usize) -> Result<usize, WireError> {
    let offset = index(bytes)?;
    if offset % 8 != 0 || offset / 8 >= words { return Err(WireError); }
    Ok(offset / 8)
}

fn frame<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], WireError> {
    let length = index(bytes)?;
    let (payload, rest) = bytes.split_at_checked(length).ok_or(WireError)?;
    *bytes = rest;
    Ok(payload)
}

fn section<'a>(id: u8, bytes: &mut &'a [u8]) -> Result<&'a [u8], WireError> {
    if byte(bytes)? != id { return Err(WireError); }
    frame(bytes)
}

fn constant(bytes: &mut &[u8]) -> Result<u64, WireError> {
    let mut value = 0u64;
    let mut prev = 0;
    for i in 0..10 {
        let b = byte(bytes)?;
        if i == 9 && !matches!(b, 0 | 0x7f) { return Err(WireError); }
        value |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            if i != 0 && ((b == 0 && prev & 0x40 == 0) || (b == 0x7f && prev & 0x40 != 0)) {
                return Err(WireError);
            }
            if i < 9 && b & 0x40 != 0 { value |= u64::MAX << (7 * (i + 1)); }
            return Ok(value);
        }
        prev = b;
    }
    Err(WireError)
}

fn earlier(body: &mut &[u8], bound: usize) -> Result<u32, WireError> {
    let pos = index(body)?.checked_sub(2).ok_or(WireError)?;
    if pos >= bound { return Err(WireError); }
    u32::try_from(pos).map_err(|_| WireError)
}

fn op(instruction: u8) -> Result<Op, WireError> {
    Ok(match instruction {
        0x7c => Op::Add, 0x7d => Op::Sub, 0x7e => Op::Mul,
        0x83 => Op::And, 0x84 => Op::Or, 0x85 => Op::Xor,
        0x86 => Op::Shl, 0x87 => Op::ShrS,
        _ => return Err(WireError),
    })
}

fn term(body: &mut &[u8], prior: usize, inputs: usize) -> Result<Term, WireError> {
    Ok(match byte(body)? {
        0x42 => Term::Constant(constant(body)?),
        0x20 if body.starts_with(&[1]) => {
            expect(body, &[1, 0x29, 3])?;
            Term::Input(address(body, inputs)? as u32)
        }
        0x20 => {
            let a = earlier(body, prior)?;
            expect(body, &[0x20])?;
            let b = earlier(body, prior)?;
            Term::Binary(op(byte(body)?)?, a, b)
        }
        _ => return Err(WireError),
    })
}

fn span(mut body: &[u8], inputs: usize, outputs: usize, left: &mut usize) -> Result<Span, WireError> {
    let count = match byte(&mut body)? {
        0 => 0,
        1 => {
            let count = index(&mut body)?;
            if count == 0 || byte(&mut body)? != 0x7e { return Err(WireError); }
            count
        }
        _ => return Err(WireError),
    };
    // Even a constant term needs four bytes. Never allocate from an
    // untrusted count that the available body and work cap cannot fund.
    if count > body.len() / 4 || count > u32::MAX as usize - 2 { return Err(WireError); }
    *left = left.checked_sub(count).ok_or(WireError)?;
    let mut terms = Vec::with_capacity(count);
    for i in 0..count {
        terms.push(term(&mut body, i, inputs)?);
        expect(&mut body, &[0x21])?;
        if index(&mut body)? != i + 2 { return Err(WireError); }
    }
    let mut result = Vec::with_capacity(outputs);
    for i in 0..outputs {
        expect(&mut body, &[0x20, 0, 0x20])?;
        result.push(earlier(&mut body, count)?);
        expect(&mut body, &[0x37, 3])?;
        if address(&mut body, outputs)? != i { return Err(WireError); }
    }
    expect(&mut body, &[0x0b])?;
    if !body.is_empty() { return Err(WireError); }
    Ok(Span { terms, outputs: result })
}

impl WordModule {
    pub(crate) fn load(
        mut bytes: &[u8], spans: usize, inputs: usize, outputs: usize, max_terms: usize,
    ) -> Result<Self, WireError> {
        if inputs > WASM_PAGE / 8 || outputs > WASM_PAGE / 8 || inputs + outputs > WASM_PAGE / 8 {
            return Err(WireError);
        }
        expect(&mut bytes, b"\0asm\x01\0\0\0")?;
        if section(1, &mut bytes)? != [1, 0x60, 2, 0x7f, 0x7f, 0] { return Err(WireError); }
        let mut functions = section(3, &mut bytes)?;
        if index(&mut functions)? != spans || functions.len() != spans || functions.iter().any(|&ty| ty != 0) {
            return Err(WireError);
        }
        if section(5, &mut bytes)? != [1, 1, 1, 1] { return Err(WireError); }
        if section(7, &mut bytes)? != b"\x01\x06memory\x02\0" { return Err(WireError); }
        let mut code = section(10, &mut bytes)?;
        if !bytes.is_empty() || index(&mut code)? != spans || spans > code.len() / 3 {
            return Err(WireError);
        }
        let mut decoded = Vec::with_capacity(spans);
        let mut left = max_terms;
        for _ in 0..spans {
            decoded.push(span(frame(&mut code)?, inputs, outputs, &mut left)?);
        }
        if !code.is_empty() { return Err(WireError); }
        Ok(Self { inputs, spans: decoded })
    }

    pub(crate) fn spans(&self) -> &[Span] { &self.spans }

    pub(crate) fn apply(&self, index: usize, input: &[u64]) -> Vec<u64> {
        assert_eq!(input.len(), self.inputs, "verified word input arity");
        let span = &self.spans[index];
        let mut locals = Vec::with_capacity(span.terms.len());
        for term in span.terms.iter().copied() {
            let result = match term {
                Term::Input(i) => input[i as usize],
                Term::Constant(w) => w,
                Term::Binary(op, a, b) => op.apply(locals[a as usize], locals[b as usize]),
            };
            locals.push(result);
        }
        span.outputs.iter().map(|&i| locals[i as usize]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::wasm::word::emit;

    #[test]
    fn all_wire_operators_and_signed_immediates_round_trip() {
        use Op::*;
        use Term::*;
        let mut terms = vec![Input(0), Input(1)];
        let ops = [Add, Sub, Mul, And, Or, Xor, Shl, ShrS];
        terms.extend(ops.into_iter().map(|op| Binary(op, 0, 1)));
        let constants = [0, 63, 64, u64::MAX, (-64i64) as u64, (-65i64) as u64,
            i64::MAX as u64, i64::MIN as u64, 0xe0fedcbaf7edcbaf];
        terms.extend(constants.into_iter().map(Constant));
        let count = terms.len();
        let first = Span { terms, outputs: (2..count as u32).collect() };
        let second = Span { terms: vec![Constant(0); count - 2], outputs: (0..count as u32 - 2).collect() };
        let spans = [first, second];
        let bytes = emit(&spans).unwrap();
        let kernel = WordModule::load(&bytes, 2, 2, count - 2, 2 * count - 2).unwrap();
        assert_eq!(kernel.spans(), &spans);
        assert!(WordModule::load(&bytes, 2, 2, count - 2, 2 * count - 3).is_err());
        let a = 0x9182e3c401ab52c1u64;
        let b = 0xffffedecc2691f44u64;
        let expected = [a.wrapping_add(b), a.wrapping_sub(b), a.wrapping_mul(b),
            a & b, a | b, a ^ b, a.wrapping_shl(b as u32), (a as i64).wrapping_shr(b as u32) as u64];
        assert_eq!(kernel.apply(0, &[a,b]), [expected.as_slice(), constants.as_slice()].concat());
        assert_eq!(kernel.apply(1, &[a,b]), vec![0;count-2]);
    }

    #[test]
    fn rejects_truncated_extra_wrong_arity_and_untrusted_operand_bytes() {
        let simple = Span {
            terms: vec![Term::Input(0), Term::Constant(64), Term::Binary(Op::Mul, 0, 1)],
            outputs: vec![2],
        };
        let good = emit(&[simple]).unwrap();
        let checked = |bytes: &[u8]| WordModule::load(bytes, 1, 1, 1, 3);
        assert!(checked(&good).is_ok());
        for i in 0..good.len() { assert!(checked(&good[..i]).is_err()); }
        assert!(WordModule::load(&good, 2, 1, 1, 3).is_err());
        assert!(WordModule::load(&good, 1, 0, 1, 3).is_err());
        assert!(WordModule::load(&good, 1, 1, 2, 3).is_err());
        let mut extra = good.clone();
        extra.extend_from_slice(&[0,1,0]); // valid inert named custom section
        assert!(checked(&extra).is_err());
        let mut wrong = good.clone();
        let operands = [0x20, 2, 0x20, 3, 0x7e];
        let pos = wrong.windows(operands.len()).position(|x| x == operands).unwrap();
        let mut future = wrong.clone();
        future[pos + 3] = 4; // references this term's own local before its definition
        assert!(checked(&future).is_err());
        wrong[pos + 4] = 0x7c; // shape-valid i64.add, different checked graph
        let changed = checked(&wrong).unwrap();
        assert_ne!(changed.spans(), checked(&good).unwrap().spans());
        assert_eq!(changed.apply(0,&[2]),[66]);
    }
}
