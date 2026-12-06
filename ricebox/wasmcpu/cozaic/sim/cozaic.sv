// Every effect/control decision is made by the generated Hardcaml circuit.
// The bench models immutable instruction/metadata ROM and the declared
// synchronous 1R1W SRAM ports. It never evaluates an instruction.
module cozaic_sim;
  localparam WORDS=76*65536/8;
  localparam OPS=129198, META=5110;
  reg clock=0, clear=1, start=0;
  always #5 clock=~clock;
  reg [31:0] argument=0;
  reg [103:0] entry_record;
  wire ready,done,trace;
  wire [1:0] status;
  wire [63:0] result,global0;
  wire [11:0] frame_base;
  wire [4:0] depth;
  wire [19:0] pc,meta_addr;
  reg [111:0] code[0:OPS-1];
  reg [103:0] metadata_store[0:META-1], entries[0:2];
  reg [31:0] offsets[0:OPS-1];
  wire [111:0] instruction=code[pc];
  wire [103:0] metadata=metadata_store[meta_addr];

  reg [63:0] data[0:WORDS-1], regs[0:4095];
  reg [50:0] contexts[0:31];
  wire mem_re,mem_we,reg_re,reg_we,ctx_re,ctx_we;
  wire [19:0] mem_ra,mem_wa;
  wire [7:0] mem_mask;
  wire [11:0] reg_ra,reg_wa;
  wire [4:0] ctx_wa,ctx_ra;
  wire [63:0] mem_wdata,reg_wdata;
  wire [50:0] ctx_wdata;
  reg [63:0] mem_rdata,reg_rdata;
  reg [50:0] ctx_rdata;
  wasmcpu_cozaic core (.*);

  integer reads=0,writes=0,rr=0,rw=0,cr=0,cw=0,max_depth=0,trace_fd=0,steps=0,cycle=0;
  integer j;
  always @(posedge clock) begin
    if (trace && offsets[pc] != 0 && trace_fd!=0) begin
      $fdisplay(trace_fd,"%08x",offsets[pc]); steps<=steps+1;
    end
    if (depth>max_depth) max_depth<=depth;
    if (mem_re) begin
      if (mem_ra>=WORDS) $fatal(1,"out-of-range read request");
      mem_rdata<=data[mem_ra]; reads<=reads+1;
    end
    if (mem_we) begin
      if (mem_wa>=WORDS || mem_mask=='0) $fatal(1,"out-of-range or empty write request");
      for (j=0;j<8;j=j+1) if (mem_mask[j]) data[mem_wa][8*j+:8]<=mem_wdata[8*j+:8];
      writes<=writes+1;
    end
    if (mem_re && mem_we && mem_ra==mem_wa) $fatal(1,"RAM same-beat alias");
    if (reg_re) begin reg_rdata<=regs[reg_ra]; rr<=rr+1; end
    if (reg_we) begin regs[reg_wa]<=reg_wdata; rw<=rw+1; end
    if (reg_re && reg_we && reg_ra==reg_wa) $fatal(1,"reg same-beat alias");
    if (ctx_re) begin ctx_rdata<=contexts[ctx_ra]; cr<=cr+1; end
    if (ctx_we) begin contexts[ctx_wa]<=ctx_wdata; cw<=cw+1; end
  end

  string directory,receipts;
  reg [7:0] source[0:1023];
  reg [31:0] counts[0:2];
  integer src_addr,dst_addr,source_bytes,fd,i,lane,pos;
  task automatic invoke(input integer number, input [31:0] arg);
    begin
      @(negedge clock);
      if (ready!==1) $fatal(1,"not ready");
      entry_record=entries[number]; argument=arg; start=1;
      @(posedge clock); #1; start=0;
      cycle=0;
      while (done!==1) begin
        cycle=cycle+1;
        if (cycle>400000) $fatal(1,"timeout pc %x wasm-offset %x",pc,offsets[pc]);
        if ($isunknown(pc) || pc>=OPS) $fatal(1,"invalid PC %x",pc);
        @(posedge clock); #1;
      end
      if (status!==0) $fatal(1,"execution error %b pc %x wasm-offset %x",status,pc,offsets[pc]);
      $display("export #%0d result=%0d cycle=%0d",number,result,cycle);
    end
  endtask
  initial begin
    if (!$value$plusargs("image=%s",directory) || !$value$plusargs("out=%s",receipts))
      $fatal(1,"usage: +image=DIR +out=DIR");
    $readmemh({directory,"/counts.hex"},counts);
    if (counts[0]!=OPS || counts[1]!=META || counts[2]>1024) $fatal(1,"wrong image dimensions");
    source_bytes=counts[2];
    $readmemh({directory,"/ops.hex"},code);
    $readmemh({directory,"/offsets.hex"},offsets);
    $readmemh({directory,"/meta.hex"},metadata_store);
    $readmemh({directory,"/entries.hex"},entries);
    $readmemh({directory,"/memory.hex"},data);
    $readmemh({directory,"/source.hex"},source,0,source_bytes-1);
    repeat (2) @(negedge clock); clear=0;

    invoke(0,0); src_addr=result;
    invoke(1,0); dst_addr=result;
    if (src_addr+source_bytes>WORDS*8 || dst_addr<0 || src_addr<0)
      $fatal(1,"invalid ABI address");
    for (i=0;i<source_bytes;i=i+1) begin
      pos=src_addr+i; lane=8*(pos%8); data[pos/8][lane+:8]=source[i];
    end
    trace_fd=$fopen({receipts,"/rtl-pc.hex"},"w");
    invoke(2,source_bytes);
    $fclose(trace_fd); trace_fd=0;
    if (result!==64'd880 || global0!==64'd262144) $fatal(1,"unexpected ABI result or global");
    $display("compiler_run: %0d cycles, %0d instructions, max %0d frames",cycle,steps,max_depth+1);
    $display("ports: linear R=%0d W=%0d; register R=%0d W=%0d; context R=%0d W=%0d",reads,writes,rr,rw,cr,cw);
    fd=$fopen({receipts,"/rtl-full.bin"},"wb");
    for(i=0;i<WORDS;i=i+1)
      $fwrite(fd,"%c%c%c%c%c%c%c%c",data[i][7:0],data[i][15:8],data[i][23:16],data[i][31:24],
              data[i][39:32],data[i][47:40],data[i][55:48],data[i][63:56]);
    $fclose(fd);
    fd=$fopen({receipts,"/rtl-witness.o"},"wb");
    for(i=0;i<result;i=i+1) begin
      pos=dst_addr+i; lane=8*(pos%8); $fwrite(fd,"%c",data[pos/8][lane+:8]);
    end
    $fclose(fd);
    $finish;
  end
endmodule
