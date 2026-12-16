//! A paid register lap cannot round when its independent accumulators stay
//! within the exact binary64 integer interval, including every budget cut.
use super::*;

const EXACT_INTEGER: u64 = 1 << f64::MANTISSA_DIGITS;
const MAX_ADDEND: u64 = i32::MIN.unsigned_abs() as u64;

struct LiveInput {
    reg: u8,
    from: usize,
    through: usize,
}

pub(super) struct Proof {
    adds: [u8; 16],
    live: Vec<LiveInput>,
}

impl Proof {
    pub(super) fn recognize(steps: &[Step]) -> Option<Self> {
        let mut converted = 0u16;
        let mut packed = 0u16;
        for &op in steps {
            match op {
                Step::FromI32 {dst,..} => converted |= 1 << dst,
                Step::Packed {dst,..} | Step::Shuffle {dst,..} => packed |= 1 << dst,
                _ => {}
            }
        }
        if converted == 0 || (packed & converted) != 0 {
            return None;
        }
        let mut adds = [0u8; 16];
        let mut last = [None;16];
        let mut live_slot: [Option<usize>;16] = [None;16];
        let mut live: Vec<LiveInput> = Vec::new();
        for (i,&op) in steps.iter().enumerate() {
            match op {
                Step::FromI32 {dst,..} => {
                    last[dst as usize] = Some(i);
                    live_slot[dst as usize] = None;
                }
                Step::Float {op:0 | 2,dst,src} if (packed | converted) & (1 << dst) == 0 => {
                    let from = last[src as usize]? + 1;
                    if let Some(j) = live_slot[src as usize] {
                        live[j].through = i;
                    } else {
                        live_slot[src as usize] = Some(live.len());
                        live.push(LiveInput {reg:src,from,through:i});
                    }
                    adds[dst as usize] = adds[dst as usize].checked_add(1)?;
                }
                Step::Float {..} => return None,
                _ => {}
            }
        }
        adds.iter().any(|&n| n != 0).then_some(Self {adds,live})
    }

    pub(super) fn emit(&self,b: &mut Bytes,ordinal: u32,width: u32) {
        // Every operation ordinal can be reached at most ceil(grant/width)
        // times, even with an incoming suffix and an outgoing short lap.
        // The caller checked grant != 0 before evaluating this expression.
        b.local(BUDGET);
        b.i32(1);
        b.op(0x6b);
        b.i32(width as i32);
        b.op(0x6e);
        b.i32(1);
        b.op(0x6a);
        b.set(TRIPS);
        for (reg,&per_lap) in self.adds.iter().enumerate() {
            if per_lap == 0 { continue; }
            seed(b,reg as u8,EXACT_INTEGER,0);
            b.local(TRIPS);
            b.op(0xad);
            b.i64(EXACT_INTEGER);
            b.local(COUNT);
            b.op(0x7d); // seed proved <= 2^53 before this subtraction
            b.i64(u64::from(per_lap) * MAX_ADDEND);
            b.op(0x80); // i64.div_u; no potentially overflowing product/add
            b.op(0x56); // i64.gt_u
            b.op(0x0d);
            b.u(0);
        }
        // At an interior cut, only conversion values consumed before their
        // next conversion are live across the cut. Verify these exactly.
        for &LiveInput {reg,from,through} in &self.live {
            b.local(ordinal);
            b.i32(from as i32);
            b.op(0x6b);
            b.i32((through - from + 1) as i32);
            b.op(0x49);
            small_block(b,0x04);
            seed(b,reg,MAX_ADDEND,1);
            b.op(0x0b);
        }
    }
}

fn seed(b:&mut Bytes, reg: u8, limit: u64, refuse: u64) {
    load(b,CPU,0x2b,3,offset(reg));
    b.op(0x99); // f64.abs
    b.op(0x22);
    b.u(VALUE.into());
    b.op(0xfc);
    b.u(7); // i64.trunc_sat_f64_u
    b.op(0x22);
    b.u(COUNT.into());
    b.i64(limit);
    b.op(0x58); // i64.le_u
    b.local(COUNT);
    b.op(0xba); // f64.convert_i64_u
    b.local(VALUE);
    b.op(0x61); // integral, non-NaN and finite; both zeros are exact
    b.op(0x71);
    b.op(0x45);
    b.op(0x0d);
    b.u(refuse);
}
