open Hardcaml
open Signal

let v w n = of_int ~width:w n
let any = List.fold_left ( |: ) gnd
let choice arms default =
  List.fold_right (fun (enable, x) other -> mux2 enable x other) arms default
let low w x = select x (w-1) 0
let is opcode i = opcode ==: (v 8 i)

let rec first_bit direction x =
  let w = width x in
  if w = 1 then uresize (~:x) 1
  else
    let lo = low (w/2) x and hi = select x (w-1) (w/2) in
    let a,b = if direction then hi,lo else lo,hi in
    let lhs = first_bit direction a and rhs = first_bit direction b in
    let extended y = uresize y (width y+1) in
    mux2 (a ==: zero (w/2)) (extended rhs +: v (width rhs+1) (w/2))
      (extended lhs)

let rec popcnt x =
  let w = width x in
  if w = 1 then x else
    let a = popcnt (low (w/2) x) and b = popcnt (select x (w-1) (w/2)) in
    uresize a (width a+1) +: uresize b (width b+1)

let emit opcode a b =
  let width_arms w cmp alu =
    let a = low w a and b = low w b in
    let signed x = x ^: (sll (v w 1) (w-1)) in
    let sa = signed a and sb = signed b in
    let sh = low (if w=32 then 5 else 6) b in
    let add_ops start values =
      List.filter_map (fun (idx,x) ->
          Option.map (fun x-> is opcode (start+idx), uresize x 64) x)
        (List.mapi (fun i x -> i,x) values) in
    let reverse = zero (width sh) -: sh in
    let rol = log_shift sll a sh |: log_shift srl a reverse in
    let ror = log_shift srl a sh |: log_shift sll a reverse in
    add_ops (alu-3) [Some (first_bit true a);Some (first_bit false a);Some (popcnt a)]
    @ add_ops cmp (List.map Option.some
        [a ==: zero w; a ==: b; a <>: b; sa <: sb; a <: b; sa >: sb; a >: b;
         sa <=: sb; a <=: b; sa >=: sb; a >=: b])
    @ add_ops alu [Some (a+:b);Some(a-:b);Some(a*:b);None;None;None;None;
                    Some(a&:b);Some(a|:b);Some(a^:b);Some(log_shift sll a sh);
                    Some(log_shift sra a sh);Some(log_shift srl a sh);Some rol;Some ror]
  in
  let extend to_width n = uresize (sresize (low n a) to_width) 64 in
  let arms = width_arms 32 0x45 0x6a @ width_arms 64 0x50 0x7c
    @ List.map (fun (op,x) -> is opcode op,x)
        [0xa7, uresize (low 32 a) 64; 0xac, extend 64 32; 0xad, uresize (low 32 a) 64;
         0xc0,extend 32 8; 0xc1,extend 32 16; 0xc2,extend 64 8; 0xc3,extend 64 16;
         0xc4,extend 64 32]
  in
  any (List.map fst arms), choice arms (zero 64)
