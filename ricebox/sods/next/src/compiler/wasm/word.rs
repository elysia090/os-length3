//! Emit one import-free function for each certified interval.
use crate::model::{WASM_PAGE, circuit::{Op, Span, Term}};
use super::uleb;

fn framed(bytes: &[u8], out: &mut Vec<u8>) -> Option<()> {
    u32::try_from(bytes.len()).ok()?;
    uleb(bytes.len(), out);
    out.extend_from_slice(bytes);
    Some(())
}

fn section(id: u8, bytes: &[u8], out: &mut Vec<u8>) -> Option<()> {
    out.push(id);
    framed(bytes, out)
}

fn sleb(mut n: i64, out: &mut Vec<u8>) {
    loop {
        let low = n as u8 & 0x7f;
        n >>= 7;
        if (n == 0 && low & 0x40 == 0) || (n == -1 && low & 0x40 != 0) {
            out.push(low);
            return;
        }
        out.push(low | 0x80);
    }
}

fn local(op: u8, index: u32, out: &mut Vec<u8>) {
    out.push(op);
    uleb(index as usize, out);
}

fn earlier(index: u32, bound: u32, out: &mut Vec<u8>) -> Option<()> {
    if index >= bound { return None; }
    local(0x20, index.checked_add(2)?, out);
    Some(())
}

fn opcode(op: Op) -> u8 {
    match op {
        Op::Add => 0x7c, Op::Sub => 0x7d, Op::Mul => 0x7e,
        Op::And => 0x83, Op::Or => 0x84, Op::Xor => 0x85,
        Op::Shl => 0x86, Op::ShrS => 0x87,
    }
}

fn body(span: &Span) -> Option<Vec<u8>> {
    let terms = u32::try_from(span.terms.len()).ok()?;
    // Wasm locals share the index space with the two parameters.
    terms.checked_add(2)?;
    let mut out = vec![u8::from(terms != 0)];
    if terms != 0 {
        uleb(terms as usize, &mut out);
        out.push(0x7e); // i64
    }
    for (i, term) in span.terms.iter().copied().enumerate() {
        let i = i as u32;
        match term {
            Term::Input(n) => {
                if n as usize >= WASM_PAGE / 8 { return None; }
                out.extend_from_slice(&[0x20, 1, 0x29, 3]);
                uleb(n as usize * 8, &mut out);
            }
            Term::Constant(n) => {
                out.push(0x42);
                sleb(n as i64, &mut out);
            }
            Term::Binary(op, a, b) => {
                earlier(a, i, &mut out)?;
                earlier(b, i, &mut out)?;
                out.push(opcode(op));
            }
        }
        local(0x21, i + 2, &mut out);
    }
    if span.outputs.len() > WASM_PAGE / 8 { return None; }
    for (i, &node) in span.outputs.iter().enumerate() {
        out.extend_from_slice(&[0x20, 0]);
        earlier(node, terms, &mut out)?;
        out.extend_from_slice(&[0x37, 3]);
        uleb(i * 8, &mut out);
    }
    out.push(0x0b);
    Some(out)
}

pub(crate) fn emit(spans: &[Span]) -> Option<Vec<u8>> {
    u32::try_from(spans.len()).ok()?;
    let mut functions = Vec::new();
    uleb(spans.len(), &mut functions);
    functions.resize(functions.len().checked_add(spans.len())?, 0);
    let mut bodies = Vec::new();
    uleb(spans.len(), &mut bodies);
    for span in spans {
        framed(&body(span)?, &mut bodies)?;
    }
    let mut module = b"\0asm\x01\0\0\0".to_vec();
    section(1, &[1, 0x60, 2, 0x7f, 0x7f, 0], &mut module)?;
    section(3, &functions, &mut module)?;
    section(5, &[1, 1, 1, 1], &mut module)?;
    section(7, b"\x01\x06memory\x02\0", &mut module)?;
    section(10, &bodies, &mut module)?;
    Some(module)
}
