use std::{env,fs,io::{self,Read,Write},fmt::Write as Fmt};
use wasmparser::{Payload,Parser,TypeRef};
use wasm_encoder::{Encode,reencode::{Reencode,Error}};
use std::convert::Infallible;
struct Rebase{ imports:u32, bias:u32, changed:bool, imported:u64, local:u64 }
impl Reencode for Rebase {
 type Error=Infallible;
 fn function_index(&mut self,f:u32)->Result<u32,Error<Infallible>> {
  if f<self.imports{self.imported+=1;Ok(f)}else{self.local+=1;self.changed|=self.bias!=0;Ok(f.checked_add(self.bias).unwrap())}
 }
 fn element_index(&mut self,_:u32)->Result<u32,Error<Infallible>>{panic!("element segment idx observable; outside proof")}
 fn data_index(&mut self,_:u32)->Result<u32,Error<Infallible>>{panic!("data segment idx observable; outside proof")}
}
fn hex(b:&[u8])->String{let mut s=String::new();for v in b{write!(&mut s,"{v:02x}").unwrap()}s}
fn main(){
 let a:Vec<_>=env::args().collect();let bias:u32=a[1].parse().unwrap();
 let mut b=vec![];io::stdin().read_to_end(&mut b).unwrap();
 let mut r=Rebase{imports:0,bias,changed:false,imported:0,local:0};
 let(mut outs,mut count,mut nops,mut rew,mut first,mut found_imp)=(vec![],0u32,0u64,0u64,String::new(),false);
 for it in Parser::new(0).parse_all(&b){match it.unwrap(){
  Payload::ImportSection(s)=>{for i in s.into_imports(){let i=i.unwrap();if matches!(i.ty,TypeRef::Func(_)|TypeRef::FuncExact(_)){r.imports+=1}} found_imp=true},
  Payload::CodeSectionEntry(body)=>{assert!(found_imp); let mut op=body.get_operators_reader().unwrap(); let start=body.range().start as usize;let p0=op.original_position() as usize;let mut out=b[start..p0].to_vec();
    while !op.eof(){let p=op.original_position() as usize;let inst=op.read().unwrap();let end=op.original_position() as usize;let orig=&b[p..end];
      r.changed=false; let ins=r.instruction(inst).unwrap(); nops+=1;
      if !r.changed{out.extend_from_slice(orig)}else{let prev=out.len();ins.encode(&mut out);rew+=1;if first.is_empty(){first=format!("{}:{}",hex(orig),hex(&out[prev..]));}}
    }
    (out.len() as u32).encode(&mut outs);outs.extend(out);count+=1
  },_=>()
 }}
 assert!(count>0);let mut res=vec![];count.encode(&mut res);res.extend(outs);io::stdout().lock().write_all(&res).unwrap();
 fs::write(&a[2],format!("{} {} {} {} {} {} {}\n",count,r.imports,nops,r.imported,r.local,rew,first)).unwrap();
}
