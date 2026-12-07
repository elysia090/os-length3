open Hardcaml
open Signal
open Integer

(* This instance owns fresh exclusive backing RAM. It is zero beyond the
   initially exposed pages and no load/store can address unexposed bytes. *)
let create ~initial ~capacity ~clock ~clear ~grow ~delta =
  if initial < 1 || initial > capacity || capacity > 128 then invalid_arg "memory capacity";
  let ctl=Reg_spec.create ~clock () in
  let d=wire 8 in
  let pages=reg ctl d in
  let remain=uresize (v 8 capacity -: pages) 32 in
  let success=delta <=: remain in
  let next=pages +: low 8 delta in
  d <== choice [clear,v 8 initial;grow &: success,next] pages;
  let result=mux2 success (uresize pages 64) (uresize (ones 32) 64) in
  pages,result
