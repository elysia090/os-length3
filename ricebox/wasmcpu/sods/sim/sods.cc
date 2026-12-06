#include "Vwasmcpu_sods.h"
#include <array>
#include <cassert>
#include <cstdint>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>

// This harness contains addressable 1R1W memory models and read-only
// images. It never executes an instruction or produces a branch outcome.
template<unsigned N> using Word = std::array<uint32_t,N>;
template<unsigned N>
std::vector<Word<N>> read_words(const std::string &path) {
  std::ifstream f(path); if(!f) throw std::runtime_error(path);
  std::vector<Word<N>> words;
  for(std::string s;f>>s;) {
    Word<N> x{};
    for(unsigned j=0;j<N && s.size();j++){
      size_t start=s.size()>8 ? s.size()-8 : 0;
      x[j]=std::stoul(s.substr(start),nullptr,16); s.resize(start);
    }
    if(s.size()) throw std::runtime_error("oversized ROM field: "+path);
    words.push_back(x);
  }
  return words;
}
uint64_t u64(const Word<2> &x){return x[0]|(uint64_t(x[1])<<32);}
int main(int argc,char **argv) {
  try {
    if(argc!=3) throw std::runtime_error("usage: simulator IMAGE_DIR OUTPUT_DIR");
    const std::string img=argv[1], out=argv[2];
    auto code=read_words<4>(img+"/op.hex");
    auto meta=read_words<6>(img+"/meta.hex");
    auto tbl=read_words<2>(img+"/table.hex");
    auto entries=read_words<2>(img+"/entries.hex");
    auto elf=read_words<1>(img+"/elf.hex");
    auto loc=read_words<1>(img+"/offsets.hex");
    std::vector<uint64_t> data;
    for(const auto &x:read_words<2>(img+"/initial.hex"))data.push_back(u64(x));
    if(data.size()!=32*8192||tbl.size()!=583||entries.size()!=4||code.size()!=loc.size())
      throw std::runtime_error("inconsistent immutable image");
    Vwasmcpu_sods dut;
    std::array<uint64_t,4096> registers;
    // Private frame SRAM need not be initialized on power-on.
    uint64_t state = UINT64_C(0x73829d041f4a0462);
    for (auto &reg : registers) {
      state ^= state << 13; state ^= state >> 7; state ^= state << 17;
      reg = state;
    }
    std::ofstream trace(out+"/rtl-pc.hex");
    if (!trace) throw std::runtime_error("open PC trace");
    trace << std::hex << std::setfill('0');
    std::array<uint64_t,32> ctx{};
    uint64_t count=0, r=0,w=0,fr=0,fw=0,cr=0,cw=0,ops=0,ind=0,grow=0;
    uint32_t max_depth=0;
    auto cycle=[&](){
      dut.clock=0; dut.eval();
      if(dut.pc>=code.size()) throw std::runtime_error("PC outside instruction ROM");
      for(unsigned i=0;i<4;i++)dut.instruction[i]=code[dut.pc][i];
      dut.eval();
      Word<6> row=dut.meta_addr<meta.size()?meta[dut.meta_addr]:Word<6>{};
      for(unsigned i=0;i<6;i++)dut.metadata[i]=row[i];
      dut.funcref=dut.table_addr<tbl.size()?u64(tbl[dut.table_addr]):0;
      dut.eval();
      if(dut.retire_trace) {
        ops++;
        trace << std::setw(8) << loc[dut.pc][0] << '\n';
        uint32_t op=(code[dut.pc][3]>>10)&255;
        ind+=op==0x11;grow+=op==0x40;
      }
      if(dut.depth>max_depth) max_depth=dut.depth;
      uint64_t rd=dut.mem_rdata,rr=dut.reg_rdata,cc=dut.ctx_rdata;
      if(dut.mem_re){rd=data.at(dut.mem_ra);r++;}
      if(dut.reg_re){rr=registers.at(dut.reg_ra);fr++;}
      if(dut.ctx_re){cc=ctx.at(dut.ctx_ra);cr++;}
      if(dut.mem_re&&dut.mem_we&&dut.mem_ra==dut.mem_wa)throw std::runtime_error("data RAM collision");
      if(dut.mem_we){
        uint64_t mask=0;
        for(int i=0;i<8;i++) if((dut.mem_mask>>i)&1) mask|=UINT64_C(255)<<(8*i);
        if(!mask)throw std::runtime_error("write without lanes");
        uint64_t &old=data.at(dut.mem_wa);
        old=(old&~mask)|(dut.mem_wdata&mask);w++;
      }
      if(dut.reg_we){registers.at(dut.reg_wa)=dut.reg_wdata;fw++;}
      if(dut.ctx_we){ctx.at(dut.ctx_wa)=dut.ctx_wdata;cw++;}
      dut.clock=1;dut.eval();
      dut.mem_rdata=rd;dut.reg_rdata=rr;dut.ctx_rdata=cc;
      count++;
    };
    dut.clear=1;dut.start=0;
    cycle();
    dut.clear=0;
    auto invoke=[&](unsigned index,uint32_t a=0,uint32_t b=0){
      uint64_t first=count;
      dut.entry_record=u64(entries[index]);
      dut.argument0=a;dut.argument1=b;dut.start=1;
      cycle();dut.start=0;
      do {
        cycle();
        if(count-first>100000000)
          throw std::runtime_error("execution budget before completion");
      } while(!dut.done);
      if(dut.status) {
        std::cerr<<"status="<<unsigned(dut.status)<<" source Wasm byte 0x"<<std::hex<<loc.at(dut.pc)[0]<<" pc="<<dut.pc<<std::dec<<" cycles="<<count-first<<"\n";
        throw std::runtime_error("execution failed");
      }
      std::cout << "ABI #" << index << ": result=" << dut.result
        << " pages=" << unsigned(dut.pages) <<" cycles="<<(count-first-1)<<"\n"<<std::flush;
      return dut.result;
    };
    auto address=invoke(0,elf.size());
    if(address+elf.size()>uint64_t(dut.pages)*65536) throw std::runtime_error("invalid sods_alloc");
    for(size_t i=0;i<elf.size();i++) {
      uint64_t b=address+i, shift=8*(b%8);
      data.at(b/8)=(data.at(b/8)&~(UINT64_C(255)<<shift))|(uint64_t(elf[i][0])<<shift);
    }
    if(invoke(1,address,elf.size())!=0) throw std::runtime_error("translation returned an error");
    auto pos=invoke(2), length=invoke(3), size=uint64_t(dut.pages)*65536;
    if(pos+length>size || length<8) throw std::runtime_error("invalid translated output range");
    std::ofstream output(out+"/rtl-output.wasm",std::ios::binary), snapshot(out+"/rtl-memory.bin",std::ios::binary);
    for(uint64_t j=0;j<size;j++) {
      char byte=char(data[j/8]>>(8*(j%8)));
      snapshot.put(byte);if(pos<=j&&j<pos+length)output.put(byte);
    }
    trace.close();
    if(!output||!snapshot||!trace)throw std::runtime_error("output write");
    std::cout<<"cycles="<<count<<" ops="<<ops<<" typed indirect="<<ind<<" grow="<<grow
      <<" max frames="<<max_depth+1<<"\n"<<"data="<<r<<"/"<<w<<" locals="<<fr<<"/"<<fw
      <<" contexts="<<cr<<"/"<<cw<<"\n";
    dut.final();
  } catch(const std::exception& e){std::cerr<<e.what()<<'\n';return 1;}
}
