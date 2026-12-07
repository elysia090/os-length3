open Hardcaml
open Signal

type t =
  { busy : Signal.t
  ; done_ : Signal.t
  ; trap : Signal.t
  ; load : Signal.t
  ; read_en : Signal.t
  ; read_addr : Signal.t
  ; write_en : Signal.t
  ; write_addr : Signal.t
  ; mask : Signal.t
  ; data : Signal.t
  }

let limit = 76 * 65536
let const width n = of_int ~width n
let by_bytes shift data lanes = log_shift (fun x n -> shift x (8 * n)) data lanes

let lane_mask ~beat ~lane ~end_lane =
  List.init 8 (fun l ->
    let in_end = const 4 ((8 * beat) + l) <: end_lane in
    if beat = 0 then (lane <=: const 3 l) &: in_end else in_end)
  |> List.rev
  |> concat_msb

(* An idle start is accepted at edge E0, with the first request on E0.
   A second request, when needed, is on E1. RAM read_data is available
   after its request edge. The caller sees done_ and samples load at E1
   for a one-beat operation or E2 for a two-beat operation. Busy covers
   the completion cycle, so no second start can replace an in-flight op.
   With a fault there are zero requests and done_/trap are sampled at E1. *)
let create ~clock ~clear ~start ~write ~base ~offset ~log_width ~store ~read_data =
  let ctl = Reg_spec.create ~clock ~clear () in
  let data_regs = Reg_spec.create ~clock () in
  let phase_d = wire 3 in
  let phase = reg ctl phase_d in
  let at n = phase ==: const 3 n in
  let idle = at 0 in
  let read_next = at 1 and loaded_one = at 2 and loaded_two = at 3 in
  let write_next = at 4 and stored = at 5 and fault = at 6 in
  let enabled = ~:clear in
  let launch = enabled &: idle &: start in

  (* All widths fit in four bits; a 33-bit add of width to EA is
     deliberately avoided. A subtraction of widths from this fixed
     limit costs only a mux of constants. No half-store on OOB. *)
  let ea = uresize base 33 +: uresize offset 33 in
  let lane = select ea 2 0 in
  let nbytes = mux log_width (List.map (const 4) [1; 2; 4; 8]) in
  let max_start = mux log_width (List.map (fun n -> const 33 (limit - n)) [1; 2; 4; 8]) in
  let inside = ea <=: max_start in
  let end_lane = uresize lane 4 +: nbytes in
  let cross = end_lane >: const 4 8 in
  let accept = launch &: inside in
  let low_addr = select ea 22 3 in
  let high_addr = reg data_regs ~enable:(accept &: cross) (low_addr +: const 20 1) in

  phase_d <==
    mux2 idle
      (mux2 launch
         (mux2 inside
            (mux2 write (mux2 cross (const 3 4) (const 3 5))
                        (mux2 cross (const 3 1) (const 3 2)))
            (const 3 6))
         (const 3 0))
      (mux2 read_next (const 3 3) (mux2 write_next (const 3 5) (const 3 0)));

  let read_en = (accept &: ~:write) |: (enabled &: read_next) in
  let write_en = (accept &: write) |: (enabled &: write_next) in
  let shifted_store = by_bytes sll (uresize store 128) lane in
  let mask0 = lane_mask ~beat:0 ~lane ~end_lane in
  let keep_write = accept &: write &: cross in
  let mask1 = reg data_regs ~enable:keep_write (lane_mask ~beat:1 ~lane ~end_lane) in
  let spill = reg data_regs ~enable:keep_write (select shifted_store 127 64) in

  let keep_read = accept &: ~:write in
  let saved_lane = reg data_regs ~enable:keep_read lane in
  let saved_width = reg data_regs ~enable:keep_read log_width in
  (* On the second request edge, read_data still carries the first beat
     until that same edge updates the external RAM's synchronous output. *)
  let first = reg data_regs ~enable:(enabled &: read_next) read_data in
  let low = mux2 loaded_two first read_data in
  let high = mux2 loaded_two read_data (zero 64) in
  let raw = select (by_bytes srl (high @: low) saved_lane) 63 0 in
  let word =
    mux saved_width
      [ uresize (select raw 7 0) 64
      ; uresize (select raw 15 0) 64
      ; uresize (select raw 31 0) 64
      ; raw
      ]
  in
  let loaded = loaded_one |: loaded_two in
  { busy = enabled &: ~:idle
  ; done_ = enabled &: (loaded |: stored |: fault)
  ; trap = enabled &: fault
  ; load = mux2 (enabled &: loaded) word (zero 64)
  ; read_en
  ; read_addr = mux2 read_next high_addr low_addr
  ; write_en
  ; write_addr = mux2 write_next high_addr low_addr
  ; mask = mux2 write_en (mux2 write_next mask1 mask0) (zero 8)
  ; data = mux2 write_next spill (select shifted_store 63 0)
  }
