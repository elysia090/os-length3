open Hardcaml
open Signal

let word width x = of_int ~width x
let choice arms default =
  List.fold_right (fun (test, value) other -> mux2 test value other) arms default

(* Each configured stage implements an actual Wasm i32 binary operator and a
   constant operand. 0x01 is nop padding, not a guest-specific instruction. *)
let ops = [0x01; 0x6a; 0x6b; 0x71; 0x72; 0x73]
let allowed op =
  List.fold_left (fun any k -> any |: (op ==: word 8 k)) gnd ops

let apply op imm x =
  choice
    [op ==: word 8 0x6a, x +: imm; op ==: word 8 0x6b, x -: imm;
     op ==: word 8 0x71, x &: imm; op ==: word 8 0x72, x |: imm;
     op ==: word 8 0x73, x ^: imm]
    x

let circuit () =
  let clock = input "clock" 1 and clear = input "clear" 1 in
  let control = Reg_spec.create ~clock ~clear () and data = Reg_spec.create ~clock () in
  let state spec width =
    let next = wire width in let value = reg spec next in
    value, (fun d -> next <== d)
  in
  let active, set_active = state control 1 in
  let done_, set_done = state control 1 and rejected, set_rejected = state control 1 in
  let ready = ~:active &: ~:clear in
  let launch = ready &: input "start" 1 in
  let src = input "src" 32 and dst = input "dst" 32 and count = input "count" 32 in
  let in_op0 = input "op0" 8 and in_imm0 = input "imm0" 32 in
  let in_op1 = input "op1" 8 and in_imm1 = input "imm1" 32 in
  let empty = count ==: zero 32 in
  (* Byte ranges must fit in one 64-KiB page. The count cap is tested before
     use of its low 15 bits; ends use 33 bits and do not wrap at 2^32. *)
  let n = select count 14 0 in
  let bytes = uresize (concat_msb [n; zero 2]) 33 in
  let s = uresize src 33 and d = uresize dst 33 in
  let s_end = s +: bytes and d_end = d +: bytes in
  let fit = (count <=: word 32 16384) &: (s_end <=: word 33 65536)
            &: (d_end <=: word 33 65536) in
  let aligned = (select src 1 0 |: select dst 1 0) ==: zero 2 in
  (* If R(i) aliases an earlier W(j), i-j=(dst-src)/4. W(j) must
     be strictly before R(i); same-edge read/write is unspecified. With
     read-to-write delay 2, only offsets +1 and +2 words can violate this. *)
  let pending k =
    (d ==: (s +: word 33 (4*k))) &: (word 32 k <: count)
  in
  let ordered = ~:(pending 1 |: pending 2) in
  let admit = allowed in_op0 &: allowed in_op1 &: (empty |: (aligned &: fit &: ordered)) in
  let begin_batch = launch &: admit &: ~:empty in
  let load_config x = reg data ~enable:begin_batch x in
  let op0 = load_config in_op0 and imm0 = load_config in_imm0 in
  let op1 = load_config in_op1 and imm1 = load_config in_imm1 in
  let remaining, set_remaining = state control 15 in
  let raddr, set_raddr = state data 14 and dest, set_dest = state data 14 in
  let issue = active &: ~:clear &: (remaining <>: zero 15) in
  let advance old = old +: word 14 1 in
  set_remaining (choice [begin_batch, n; issue, remaining -: word 15 1] remaining);
  set_raddr (choice [begin_batch, select src 15 2; issue, advance raddr] raddr);
  set_dest (choice [begin_batch, select dst 15 2; issue, advance dest] dest);
  (* R(k) samples an aligned word address. The RAM's registered response
     feeds stage 0 in k..k+1. Stage 1 drives W(k+2).
     Only destination and validity tags advance with the load. *)
  let first = reg control issue in
  let second = reg control first in
  let last_in = issue &: (remaining ==: word 15 1) in
  let last_out = reg control (reg control last_in) in
  let d0 = reg data ~enable:issue dest in
  let d1 = reg data ~enable:first d0 in
  let transformed = reg data ~enable:first (apply op0 imm0 (input "rdata" 32)) in
  let write = second &: ~:clear in
  set_active (begin_batch |: (active &: ~:last_out));
  set_done (mux2 launch (~:begin_batch) (done_ |: last_out));
  set_rejected (mux2 launch (~:admit) rejected);
  Circuit.create_exn ~name:"wasmcpu_region"
    (List.map (fun (name, value) -> output name value)
       ["ready", ready; "done", done_; "rejected", rejected;
        "read_en", issue; "read_word", raddr;
        "write_en", write; "write_word", d1; "wdata", apply op1 imm1 transformed])
