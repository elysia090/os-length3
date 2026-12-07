open Hardcaml
open Signal
open Integer

type t = { done_ : Signal.t; trap : Signal.t; quot : Signal.t }

(* Restoring divider. One quotient bit per clock; does not hide an i64
   combinational divide in the normal integer execution path. *)
let create ~clock ~clear ~start ~word32 ~dividend ~divisor =
  let ctl=Reg_spec.create ~clock ~clear () in
  let state w = let d=wire w in reg ctl d, (fun v -> d <== v) in
  let count,set_count=state 7 and bits,set_bits=state 64
  and den,set_den=state 64 and rem,set_rem=state 64 in
  let done_,set_done=state 1 and trap,set_trap=state 1 in
  let active=count <>: zero 7 in
  let start=start &: ~:active &: ~:clear in
  let bottom=mux2 word32 (uresize (low 32 divisor) 64) divisor in
  let top=mux2 word32 (concat_msb [low 32 dividend; zero 32]) dividend in
  let bad=bottom ==: zero 64 in
  let iterate=active &: ~:clear in
  let expanded=concat_msb [rem;bit bits 63] in
  let denominator=uresize den 65 in
  let subtract=expanded >=: denominator in
  let shift=concat_msb [low 63 bits;subtract] in
  let updated=mux2 subtract (expanded -: denominator) expanded in
  set_count (choice [start &: ~:bad,mux2 word32 (v 7 32) (v 7 64);
                   iterate,count -: v 7 1] count);
  set_bits (choice [start,top;iterate,shift] bits);
  set_rem (choice [start,zero 64;iterate,low 64 updated] rem);
  set_den (mux2 start bottom den);
  set_done ((start &: bad) |: (iterate &: (count ==: v 7 1)));
  set_trap (start &: bad);
  { done_; trap; quot=bits }
