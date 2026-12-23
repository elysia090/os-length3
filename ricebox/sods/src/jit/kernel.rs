//! Span kernels: loops that one engine helper runs a page span at a time.
//! The plan's shape picks the helper. The emitted module only forwards its
//! budget to the existing `stack` import, so it needs no layout of its own.
use super::{byte_copy::ByteCopy, fp_tape, region::{Operation, Plan}, word_loop::WordLoop, Bytes};

/// Exactly one span operation is authorized by a bound plan. Its shape
/// selects the meaning of the existing stack import, never a guest operand.
#[derive(Clone, Copy)]
pub(crate) enum SpanKernel {
    ByteCopy(ByteCopy),
    Words(WordLoop),
    FloatTape(fp_tape::Shape),
}

impl SpanKernel {
    /// The module for this kernel. A byte copy has no resumable cut.
    pub(crate) fn module(self, operations: &[Operation]) -> Vec<u8> {
        match self {
            SpanKernel::ByteCopy(_) => span_module(false),
            SpanKernel::Words(_) => span_module(true),
            SpanKernel::FloatTape(shape) => shape.vector_module(operations).unwrap_or_else(|| span_module(true)),
        }
    }
}

impl Plan {
    pub(crate) fn span_kernel(&self, direct_loops: bool) -> Option<SpanKernel> {
        // A fold runs as a kernel only for an owner that opted into direct loops.
        if let Some(shape) = WordLoop::recognize(&self.operations)
            && (direct_loops || shape.destination().is_some())
        {
            return Some(SpanKernel::Words(shape));
        }
        if let Some(copy) = ByteCopy::from_operations(&self.operations) {
            return Some(SpanKernel::ByteCopy(copy));
        }
        // Neither ordinary memory nor general register plans pay for the
        // owner-private tape. Packed countdowns already support SIMD even
        // without the opt-in FP admission used by a direct SDK owner.
        if self.starts_vector_tape() {
            return fp_tape::Shape::recognize(&self.operations)
                .filter(|shape| if shape.floating {
                    direct_loops
                } else {
                    self.entry == self.operations[0].pc
                })
                .map(SpanKernel::FloatTape);
        }
        None
    }
}

/// run(frame, budget) and, with `resume`, the same body as resume(frame,
/// budget). Both pass the budget to stack(frame, budget, 0).
fn span_module(resume: bool) -> Vec<u8> {
    let mut m = Bytes::from(b"\0asm\x01\0\0\0".to_vec());
    let mut types = Bytes::default();
    types.u(2);
    // run(frame, budget) and the existing stack(frame, u64, u64) type.
    for args in [&[0x7f, 0x7f][..], &[0x7f, 0x7e, 0x7e][..]] {
        types.byte(0x60);
        types.u(args.len() as u64);
        types.0.extend_from_slice(args);
        types.u(1);
        types.byte(0x7f);
    }
    m.section(1, types);
    let mut imports = Bytes::default();
    imports.u(1);
    imports.name("engine");
    imports.name("stack");
    imports.byte(0);
    imports.u(1);
    m.section(2, imports);
    let mut funcs = Bytes::default();
    funcs.u(1);
    funcs.u(0);
    m.section(3, funcs);
    let mut exports = Bytes::default();
    exports.u(if resume { 2 } else { 1 });
    exports.name("run");
    exports.byte(0);
    exports.u(1);
    if resume {
        exports.name("resume");
        exports.byte(0);
        exports.u(1);
    }
    m.section(7, exports);
    let mut body = Bytes::default();
    body.u(0);
    // At zero budget, even the frame need not denote readable memory.
    body.local(1);
    body.op(0x45); // i32.eqz
    body.op(0x04); // if
    body.op(0x40); // no block result
    body.i32(0);
    body.op(0x0f); // return
    body.op(0x0b); // end if
    body.local(0);
    body.local(1);
    body.op(0xad); // i64.extend_i32_u
    body.i64(0);
    body.op(0x10);
    body.u(0);
    body.op(0x0b);
    let mut code = Bytes::default();
    code.u(1);
    code.u(body.0.len() as u64);
    code.0.extend(body.0);
    m.section(10, code);
    m.0
}
