open Hardcaml
open Signal
open Integer

(* Validated fixed-register bindings, in-order effects. Locals, returns,
   and linear memory use separate explicit 1R1W ports; immutable code and
   br_table/call metadata use explicit read-only ports. *)
let emit () =
  let clock=input "clock" 1 and clear=input "clear" 1 in
  let regs=Reg_spec.create ~clock () in
  let state width =
    let d = wire width in
    reg regs d, (fun value -> d <== mux2 clear (zero width) value)
  in
  let phase, phase_set=state 5 in
  let st n=phase ==: v 5 n in
  let idle=st 0 and boot_arg=st 1 and boot_zero=st 2 and issue=st 3
  and ra=st 4 and rb=st 5 and rc=st 6 and exec=st 7 and mem_wait=st 8
  and arg_read=st 9 and arg_write=st 10 and call_zero=st 11 and enter=st 12
  and return_commit=st 13 and bulk_read=st 14 and bulk_read_wait=st 15
  and bulk_write=st 16 and bulk_write_wait=st 17 and div_wait=st 18 in
  let next n=v 5 n in
  let pc,pc_set=state 20 and frame_base,base_set=state 12
  and frame_size,size_set=state 8 and depth,depth_set=state 5 in
  let done_,done_set=state 1 and status,status_set=state 2 and result,result_set=state 64 in
  let global_d=wire 64 in let global=reg regs global_d in
  let cleared= ~:clear in
  let start=idle &: cleared &: input "start" 1 in
  let instr=input "instruction" 120 in
  let field s from w=select s (from+w-1) from in
  let imm=low 64 instr and ext=field instr 64 8 in
  let sc=field instr 72 8 and sb=field instr 80 8
  and sa=field instr 88 8 and dest=field instr 96 8
  and arity=field instr 104 2 and opcode=field instr 106 8 in
  let op k=is opcode k in
  let a, a_set=state 64 and b,b_set=state 64 and c,c_set=state 64 in
  let read_value=input "reg_rdata" 64 and context=input "ctx_rdata" 52 in
  a_set (mux2 ra read_value a); b_set (mux2 rb read_value b); c_set (mux2 rc read_value c);
  let have_a=arity <>: zero 2 and have_b=arity >=: v 2 2 and have_c=arity ==: v 2 3 in
  let condition = low 32 a <>: zero 32 in
  let branch_if=op 0x0d and else_=op 0x05 and if_=op 0x04
  and table=op 0x0e and jump=op 0x0c |: op 0x0f in
  let indirect=op 0x11 in
  let calls=op 0x10 |: indirect and returns=op 0xff in
  let take_jump=any [jump;else_;condition &: branch_if;(~:condition) &: if_;table] in
  let table_last=uresize (field imm 20 10) 32 in
  let ix=low 32 a in
  let table_idx=mux2 (ix <: table_last) ix table_last in
  let meta=input "metadata" 176 in
  let meta_addr=low 20 imm +: (mux2 table (low 20 table_idx) (zero 20)) in
  let table_slot=input "funcref" 49 in
  let table_addr=low 10 ix in
  let bad_indirect=indirect &: ((ix >=: v 32 583) |: (~:(bit table_slot 40)) |:
                                (field table_slot 41 8 <>: field meta 160 8)) in
  let callee_meta=mux2 indirect (low 40 table_slot) (low 40 meta) in
  let entry=low 20 callee_meta and params=field callee_meta 20 4
  and zero_end=field callee_meta 24 8 and frame=field callee_meta 32 8 in
  let boot=input "entry_record" 40 in
  let boot_arg0=reg regs ~enable:start (uresize (input "argument0" 32) 64)
  and boot_arg1=reg regs ~enable:start (uresize (input "argument1" 32) 64) in
  let boot_params=reg regs ~enable:start (field boot 20 4)
  and boot_zero_end=reg regs ~enable:start (field boot 24 8) in
  let idx,idx_set=state 8 in
  let idx_next=idx +: v 8 1 in
  let call_base_full=uresize frame_base 13 +: uresize frame_size 13 in
  let call_base=low 12 call_base_full in
  let overflow=(depth ==: v 5 31)
      |: ((call_base_full +: uresize frame 13) >: v 13 4096) in
  let arg_regs=List.init 16 (fun i -> if i<15 then field meta (40+8*i) 8 else zero 8) in
  let arg_src=mux (low 4 idx) arg_regs in
  let caller slot=frame_base +: uresize slot 12 in
  let callee slot=call_base +: uresize slot 12 in
  let read_reg=any [issue &: have_a; ra &: have_b; rb &: have_c; arg_read] &: cleared in
  let read_reg_addr=caller (choice [ra,sb;rb,sc;arg_read,arg_src] sa) in
  let return_root=exec &: returns &: (depth ==: zero 5) in
  let return_sub=exec &: returns &: (depth <>: zero 5) in
  let begin_call=exec &: calls &: ~:overflow &: ~:bad_indirect in
  let inc_pc=pc +: v 20 1 in
  let context_write=concat_msb [caller dest;frame_size;frame_base;inc_pc] in
  let context_rd_addr=depth -: v 5 1 in
  let memop=(opcode >=: v 8 0x28) &: (opcode <=: v 8 0x3e) in
  let bulk=op 0xfc and is_fill=bit ext 0 in
  let bulk_d,bulk_d_set=state 32 and bulk_s,bulk_s_set=state 32
  and left,left_set=state 32 and reverse,rev_set=state 1
  and bulk_byte,byte_set=state 64 in
  let de=uresize (low 32 a) 33 +: uresize (low 32 c) 33 in
  let se=uresize (low 32 b) 33 +: uresize (low 32 c) 33 in
  let pages,last_grow=Grow.create ~initial:22 ~capacity:32 ~clock ~clear
      ~grow:(exec &: op 0x40) ~delta:(low 32 a) in
  let limit=uresize (concat_msb [pages;zero 16]) 33 in
  let divides=op 0x6e |: op 0x80 in
  let divider=Divide.create ~clock ~clear ~start:(exec &: divides)
      ~word32:(op 0x6e) ~dividend:a ~divisor:b in
  let bad_bulk=(de >: limit) |: (~:is_fill &: (se >: limit)) in
  let goes_back=(low 32 a >: low 32 b) &: (uresize (low 32 a) 33 <: se) &: ~:is_fill in
  let nonempty=low 32 c <>: zero 32 in
  let start_bulk=exec &: bulk &: ~:bad_bulk &: nonempty in
  let step_bulk s=mux2 reverse (s -: v 32 1) (s +: v 32 1) in
  let mem=Memory.create ~clock ~clear ~pages
      ~start:(any [exec &: memop;bulk_read;bulk_write])
      ~write:(bulk_write |: (exec &: bit ext 4))
      ~base:(choice [bulk_read,bulk_s;bulk_write,bulk_d] (low 32 a))
      ~offset:(mux2 exec (low 32 imm) (zero 32))
      ~log_width:(mux2 exec (low 2 ext) (zero 2))
      ~store:(mux2 exec b bulk_byte) ~read_data:(input "mem_rdata" 64) in
  let finish_bulk=bulk_write_wait &: mem.done_ in
  let last_bulk=left ==: v 32 1 in
  let advance_bulk=finish_bulk &: ~:last_bulk in
  bulk_d_set (choice [start_bulk, mux2 goes_back (low 32 de -: v 32 1) (low 32 a);
                      advance_bulk,step_bulk bulk_d] bulk_d);
  bulk_s_set (choice [start_bulk, mux2 goes_back (low 32 se -: v 32 1) (low 32 b);
                      advance_bulk,step_bulk bulk_s] bulk_s);
  left_set (choice [start_bulk,low 32 c;advance_bulk,left -: v 32 1] left);
  rev_set (mux2 start_bulk goes_back reverse);
  byte_set (choice [start_bulk &: is_fill,uresize (low 8 b) 64;
                     bulk_read_wait &: mem.done_,mem.load] bulk_byte);
  let okay,arithmetic=Integer.emit opcode a b in
  let const=op 0x41 |: op 0x42 and move=op 0x20 |: op 0x21 |: op 0x22 in
  let global_get=op 0x23 and global_put=op 0x24 and select_=op 0x1b in
  let reg_write_op=any [okay;const;move;global_get;select_;op 0x3f;op 0x40] in
  let single=any [reg_write_op;global_put;take_jump;jump;branch_if;if_;op 1] in
  let unimplemented=exec &: ~:(any [single;calls;returns;memop;bulk;divides;op 0x00])
                    |: (exec &: calls &: overflow &: ~:bad_indirect) in
  let faults=any [exec &: op 0x00;exec &: bulk &: bad_bulk;exec &: bad_indirect;
                  div_wait &: divider.done_ &: divider.trap;
                  any [mem_wait;bulk_read_wait;bulk_write_wait] &: mem.done_ &: mem.trap] in
  let stop=return_root |: faults |: unimplemented in
  let initial_zero=uresize boot_params 8 <: boot_zero_end in
  let boot_next=(idx_next >=: uresize boot_params 8) in
  let boot_store=idx <: uresize boot_params 8 in
  let call_args=params <>: zero 4 and call_zeros=uresize params 8 <: zero_end in
  let final_arg=idx_next ==: uresize params 8 and final_local=idx_next ==: zero_end
  and final_boot=idx_next ==: boot_zero_end in
  let s_after_call=mux2 call_args (next 9) (mux2 call_zeros (next 11) (next 12)) in
  phase_set (choice
    [stop,next 0;start,next 1;
     boot_arg &: boot_next,mux2 initial_zero (next 2) (next 3);
     boot_zero &: final_boot,next 3;
     issue,mux2 have_a (next 4) (next 7);
     ra,mux2 have_b (next 5) (next 7);
     rb,mux2 have_c (next 6) (next 7);
     rc,next 7;
     exec &: memop,next 8;
     exec &: divides,next 18;div_wait &: divider.done_,next 3;
     begin_call,s_after_call;
     arg_read,next 10;
     arg_write,mux2 final_arg (mux2 call_zeros (next 11) (next 12)) (next 9);
     call_zero &: final_local,next 12;
     enter,next 3;
     return_sub,next 13;return_commit,next 3;
     start_bulk,mux2 is_fill (next 16) (next 14);
     bulk_read,next 15; bulk_read_wait &: mem.done_,next 16;
     bulk_write,next 17; finish_bulk,mux2 last_bulk (next 3) (mux2 is_fill (next 16) (next 14));
     exec |: (mem_wait &: mem.done_),next 3]
    phase);
  let follow=exec &: (single |: (bulk &: ~:nonempty)) in
  pc_set (choice [start,low 20 boot;enter,entry;
                  return_commit,low 20 context;
                  exec &: take_jump,mux2 table (low 20 meta) (low 20 imm);
                  follow |: (div_wait &: divider.done_) |: (mem_wait &: mem.done_) |: (finish_bulk &: last_bulk),inc_pc] pc);
  base_set (choice [start,zero 12;enter,call_base;return_commit,field context 20 12] frame_base);
  size_set (choice [start,field boot 32 8;enter,frame;
                    return_commit,field context 32 8] frame_size);
  depth_set (choice [start,zero 5;begin_call,depth +: v 5 1;return_commit,context_rd_addr] depth);
  idx_set (choice [start |: begin_call,zero 8; boot_arg &: boot_next,uresize boot_params 8;
                    boot_arg |: boot_zero |: arg_write |: call_zero,idx_next] idx);
  global_d <== (choice [clear,v 64 1048576;exec &: global_put,a] global);
  done_set (choice [start,gnd;stop,vdd] done_);
  status_set (choice [start,zero 2;faults,v 2 1;unimplemented,v 2 2] status);
  result_set (mux2 return_root (mux2 have_a a (zero 64)) result);
  let normal_value=choice [op 0x41,uresize (low 32 imm) 64;const,imm;move,a;global_get,global;op 0x3f,uresize pages 64;op 0x40,last_grow;
                            select_,mux2 (low 32 c <>: zero 32) a b] arithmetic in
  let sign_return=bit ext 2 and is_i64=bit ext 3 in
  let raw_return=mem.load in
  let sext_load n=mux2 is_i64 (sresize (low n raw_return) 64)
                               (uresize (sresize (low n raw_return) 32) 64) in
  let signed_return=choice [(low 2 ext ==: v 2 0),sext_load 8;
                            (low 2 ext ==: v 2 1),sext_load 16] (sext_load 32) in
  let loaded=mux2 sign_return signed_return raw_return in
  let write_local=any [exec &: reg_write_op;mem_wait &: mem.done_ &: ~:(mem.trap) &: ~:(bit ext 4);
                       boot_arg &: boot_store;boot_zero;
                       div_wait &: divider.done_ &: ~:(divider.trap);
                       arg_write;call_zero;return_commit &: have_a] &: cleared in
  let wr_addr=choice [boot_arg |: boot_zero,uresize idx 12;
                       arg_write |: call_zero,callee idx;return_commit,field context 40 12] (caller dest) in
  let wr_val=choice [boot_arg,mux2 (idx ==: zero 8) boot_arg0 boot_arg1;
                      div_wait,divider.quot;boot_zero |: call_zero,zero 64;
                      arg_write,read_value;return_commit,a;mem_wait,loaded] normal_value in
  let port = List.map (fun (n,x)->output n x) in
  Circuit.create_exn ~name:"wasmcpu_sods" (port
    ["ready",idle &: cleared;"done",done_;"status",status;"result",result;"pc",pc;
     "retire_trace",exec &: cleared;"global0",global;"frame_base",frame_base;"depth",depth;
     "meta_addr",meta_addr;"table_addr",table_addr;"pages",pages;"reg_re",read_reg;"reg_ra",read_reg_addr;
     "reg_we",write_local;"reg_wa",wr_addr;"reg_wdata",wr_val;
     "ctx_we",begin_call &: cleared;"ctx_wa",depth;"ctx_wdata",context_write;
     "ctx_re",return_sub &: cleared;"ctx_ra",context_rd_addr;
     "mem_re",mem.read_en;"mem_ra",mem.read_addr;"mem_we",mem.write_en;
     "mem_wa",mem.write_addr;"mem_mask",mem.mask;"mem_wdata",mem.data])
