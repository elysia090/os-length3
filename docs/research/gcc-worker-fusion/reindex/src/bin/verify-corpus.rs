// Independent opcode-by-opcode verifier; intentionally does not import or call wasm_encoder/reindex.
use std::{io::{self,Read},collections::BTreeSet};
use wasmparser::{FunctionBody,BinaryReader,Operator};
fn word(v:&mut &[u8])->u32{let(a,b)=v.split_at(4);*v=b;u32::from_le_bytes(a.try_into().unwrap())}
fn rec<'a>(v:&mut &'a[u8])->&'a[u8]{let n=word(v) as usize;let(a,b)=v.split_at(n);*v=b;a}
fn main(){
 let mut v=vec![]; io::stdin().read_to_end(&mut v).unwrap(); let mut t=v.as_slice();
 let(mut n,mut ops,mut renamed,mut unchanged,mut direct_local,mut indirect)=(0u32,0u64,0u64,0u64,0u64,0u64);
 let mut seen=BTreeSet::new();
 while !t.is_empty(){
  let bias=word(&mut t);let imports=word(&mut t);let count=word(&mut t);
  let old=rec(&mut t);let new=rec(&mut t);
  let bf=|x|FunctionBody::new(BinaryReader::new(x,0)).get_operators_reader().unwrap();
  let mut l=bf(old);let mut r=bf(new);
  assert_eq!(&old[..l.original_position() as usize],&new[..r.original_position() as usize],"changed locals");
  while !l.eof()&&!r.eof(){
   let(a,b)=(l.original_position() as usize,r.original_position() as usize);let x=l.read().unwrap();let y=r.read().unwrap();let(o,z)=(&old[a..l.original_position()as usize],&new[b..r.original_position()as usize]);
   // No references may be observed as values; only fixed direct/indirect control flow in this corpus.
   let opcode=o[0];seen.insert(opcode);
   match (x,y){
    (Operator::Call{function_index:i},Operator::Call{function_index:j})|(Operator::ReturnCall{function_index:i},Operator::ReturnCall{function_index:j})=>{
      assert!(i<imports+count); let desired=if i<imports{i}else{direct_local+=1;i+bias};assert_eq!(j,desired);
      if i==j{assert_eq!(o,z);unchanged+=1}else{renamed+=1;}
    }
    (Operator::CallIndirect{..},Operator::CallIndirect{..})|(Operator::ReturnCallIndirect{..},Operator::ReturnCallIndirect{..})=>{assert_eq!(o,z);indirect+=1;unchanged+=1}
    _=>{
     assert!(!matches!(opcode,0x14|0x15|0x25|0x26|0xd0..=0xd6|0xfb),"unexpected ref/table observability {opcode:x}");
     // Reject all data/element/table ops formerly bounded by an individual addon carrier.
     if opcode==0xfc{assert!(!matches!(o[1],8|9|12..=17));}
     assert_eq!(o,z,"unrelated instruction changed");unchanged+=1
    }
   }
   ops+=1;
  }
  assert!(l.eof()&&r.eof());n+=1;
 }
 println!("{{\"bodies\":{n},\"decodedOps\":{ops},\"identicalOpcodeAndImmediates\":{unchanged},\"reindexedCallOrReturnCall\":{renamed},\"localCalls\":{direct_local},\"indirectCalls\":{indirect},\"unrecognizedReferenceOrTableOperations\":0,\"distinctPrimaryOpcodes\":{}}}",seen.len());
}
