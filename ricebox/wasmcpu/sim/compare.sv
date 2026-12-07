// Fixed-latency, single-clock, aligned 32-bit 1R1W memory and observable
// edge assertions. The program, arguments, initial RAM and expected RAM are
// emitted by the standard-engine oracle, not inferred from the DUT.
module compare;
  reg clock = 0, clear = 1, start = 0;
  always #5 clock = ~clock;
  reg [31:0] src, dst, count, imm0, imm1, rdata;
  reg [7:0] op0, op1;
  wire ready, done, rejected, read_en, write_en;
  wire [13:0] read_word, write_word;
  wire [31:0] wdata;
  wasmcpu_region dut (.*);

  reg [31:0] ram [0:16383];
  always @(posedge clock) begin
    if (read_en) rdata <= ram[read_word];
    if (write_en) ram[write_word] <= wdata;
  end

  string directory;
  reg [31:0] before_mem[0:16383], after_mem[0:16383], args[0:3];
  reg [39:0] cfg[0:1];
  integer cycle_count, reads, writes;
  task automatic run_case;
    integer i;
    reg er, ew;
    begin
      for(i=0;i<16384;i=i+1) ram[i] = before_mem[i];
      @(negedge clock);
      if (ready !== 1'b1) $fatal(1, "core not ready");
      src=args[0]; dst=args[1]; count=args[2];
      {op0,imm0}=cfg[0]; {op1,imm1}=cfg[1]; start=1;
      if (read_en !== 0 || write_en !== 0) $fatal(1,"unexpected idle request");
      @(posedge clock); #1;
      // No command input is required to be stable while the batch runs.
      start=0; src=32'hfeedface; dst=32'hdead0000; count=32'hffffffff;
      op0=8'hff; imm0=32'h87654321; op1=8'hff; imm1=32'h12345678;
      cycle_count=0; reads=0; writes=0;
      while (done !== 1'b1) begin
        @(negedge clock);
        cycle_count=cycle_count+1;
        if (cycle_count>16386 || !args[3]) $fatal(1,"did not complete or reject");
        er = cycle_count<=args[2];
        ew = cycle_count>=3 && cycle_count<=args[2]+2;
        if (read_en !== er || write_en !== ew)
          $fatal(1,"bus schedule at edge %0d R=%b/%b W=%b/%b",cycle_count,read_en,er,write_en,ew);
        if (read_en) begin
          if (read_word !== ((args[0]>>2)+reads)) $fatal(1,"wrong read address");
          reads=reads+1;
        end
        if (write_en) begin
          if (write_word !== ((args[1]>>2)+writes)) $fatal(1,"wrong write address");
          writes=writes+1;
        end
        if (read_en && write_en && read_word==write_word) $fatal(1,"read-during-write ambiguity");
        @(posedge clock); #1;
      end
      if (ready !== 1'b1 || read_en !== 0 || write_en !== 0) $fatal(1,"unclean retirement");
      if (rejected !== !args[3][0]) $fatal(1,"wrong batch admission");
      if (args[3] && args[2]!=0) begin
        if (reads!=args[2] || writes!=args[2] || cycle_count!=args[2]+2)
          $fatal(1,"missing operation or non-unit II");
      end else if (reads!=0 || writes!=0 || cycle_count!=0) $fatal(1,"empty/rejected work issued");
      for(i=0;i<16384;i=i+1)
        if (ram[i] !== after_mem[i]) $fatal(1,"word %0d got %08x expected %08x",i,ram[i],after_mem[i]);
    end
  endtask

  initial begin
    if (!$value$plusargs("case=%s",directory)) $fatal(1,"missing +case");
    $readmemh({directory,"/args.hex"},args);
    $readmemh({directory,"/config.hex"},cfg);
    $readmemh({directory,"/before.hex"},before_mem);
    $readmemh({directory,"/after.hex"},after_mem);
    @(posedge clock); #1; clear=0;
    run_case();
    // A second start must work from terminal state without core reset.
    run_case();
    $display("R=%0d W=%0d active_edges=%0d rejected=%b",reads,writes,cycle_count,rejected);
    $finish;
  end
endmodule
