"""Certified closed-shape fusion of prepared Sods addon carriers; no source compiler or runtime on this path."""
import gzip,hashlib,json,re,sys,subprocess
if not __debug__: raise RuntimeError("verification cannot run with optimized Python")
from pathlib import Path
here=Path(__file__).resolve().parent; baseline=Path(sys.argv[1]).resolve(); out=here/'candidate'; dest=out/'assets'; dest.mkdir(exist_ok=True,parents=True)
def sha(x):return hashlib.sha256(x).hexdigest()
def u(n):
 assert 0<=n<1<<32; v=[]
 while n>=128:v.append(n%128+128);n//=128
 return bytes(v+[n])
def s(n):
 assert 0<=n<1<<31; v=[]
 while n>=64:v.append(n%128+128);n//=128
 return bytes(v+[n])
def bleb(b,i=0):
 o=0
 for n in range(5):
  v=b[i];i+=1;o|=(v&127)<<(7*n)
  if not v&128:return o,i
 raise ValueError('oversized u32')
def block(i,v):return bytes([i])+u(len(v))+v
def name(v):return u(len(v))+v
def string(v,a=0):
 n,b=bleb(v,a);c=b+n;assert c<=len(v);return v[b:c],c
def sections(b):
 assert b[:8]==b'\x00asm\x01\x00\x00\x00';i=8;result={};keys=[]
 while i<len(b):
  t=b[i];v,i=string(b,i+1);k=t
  if t==0:k,p=string(v);v=v[p:]
  assert k not in result;result[k]=v
  if t:keys.append(t)
 assert keys==[1,2,3,9,10] and set(result)=={1,2,3,9,10,b'name',b'sods.starts',b'sods.entries'},(keys,result.keys())
 return result
def nmap(v):
 assert v[0]==1; entries,i=string(v,1);assert len(v)==i
 limit,i=bleb(entries);nm={}
 for _ in range(limit):
  idx,i=bleb(entries,i);v,i=string(entries,i);assert idx not in nm;nm[idx]=v
 assert len(entries)==i;return nm
def link(name):
 for suffix in ('','.gz'):
  src=baseline/'assets'/(name+suffix);dst=dest/(name+suffix)
  if not dst.exists() and src.is_file():dst.symlink_to(src.resolve())
def save(n,x):
 (dest/n).write_bytes(x);(dest/(n+'.gz')).write_bytes(gzip.compress(x,compresslevel=5,mtime=0))
def fuse(data,ps,base,tool,tmp):
 ref={};fs=bytearray();bi=bytearray();elv=[];names={};cus={k:bytearray() for k in (b'sods.entries',b'sods.starts')};n=parts=ops=imps=locs=replaced=0;old_end=0;ex=[];ni=None;priorbytes=0
 for q in ps:
  assert q['base']==base+n and q['offset']==old_end and q['bytes']>0
  old_end=q['offset']+q['bytes'];mod=data[q['offset']:old_end]; ss=sections(mod);priorbytes+=len(mod)
  if not ref:ref={k:ss[k] for k in (1,2)}
  assert ref=={k:ss[k] for k in (1,2)},'nonidentical shared ABI'
  res=subprocess.run([tool,str(n),tmp],input=mod,stdout=subprocess.PIPE,check=True)
  st=tmp.read_text().split();fc,imports,op,imp,loc,rep=map(int,st[:6])
  if ni is None:ni=imports
  assert imports==ni
  ops+=op;imps+=imp;locs+=loc;replaced+=rep
  if len(st)>6 and len(ex)<4:ex.append(dict(bias=n,base=q['base'],oldToNew=st[6]))
  code=res.stdout; ncode,p=bleb(code); assert fc==ncode; bi.extend(code[p:])
  f,p=bleb(ss[3]);assert f==fc;fs.extend(ss[3][p:])
  v=ss[9];head=b'\x01\x02\x00\x41'+s(q['base'])+b'\x0b\x00';assert v.startswith(head); ec,i=bleb(v,len(head));assert ec==f
  for j in range(ec):
   idx,i=bleb(v,i);assert idx==imports+j;elv.append(idx+n)
  assert len(v)==i and len(ss[b'sods.starts'])==8*f and len(ss[b'sods.entries'])%16==0
  for k in cus:cus[k].extend(ss[k])
  nm=nmap(ss[b'name']);assert set(nm)==set(range(imports+fc))
  for idx,v in nm.items():
   new=idx if idx<imports else idx+n
   if new in names:assert idx<imports and names[new]==v
   names[new]=v
  n+=fc;parts+=1
 assert old_end==len(data) and base+n==base+len(elv)
 nn=b''.join(u(k)+name(v) for k,v in sorted(names.items()))
 elem=b'\x01\x02\x00\x41'+s(base)+b'\x0b\x00'+u(len(elv))+b''.join(map(u,elv))
 new=b'\0asm\1\0\0\0'+block(1,ref[1])+block(2,ref[2])+block(3,u(n)+fs)+block(9,elem)+block(10,u(n)+bi)+block(0,name(b'name')+block(1,u(len(names))+nn))+b''.join(block(0,name(k)+v) for k,v in cus.items())
 # new layout independently checkable; all custom section payloads, incl names, have identical interpretation after rebasing.
 return new,dict(inputModules=parts,outputModules=1,functions=n,importFunctions=ni,instructionsParsed=ops,instructionsWithLocalRefsRewritten=replaced,refsToImportedFunctions=imps,refsToLocalFunctions=locs,oldBytes=priorbytes,newBytes=len(new),elementPrefixHex=elem[:20].hex(' '),relocationExamples=ex)
def main():
 plans=json.loads((baseline/'assets/peer.fragments.json').read_bytes());report={};tmp=here/'.counters';tool=here/'reindex/target/release/wasm-body-substitution'
 for k,v in plans.items():
  for p in [k+'.json',k+'.wasm',*[s['name'] for s in json.loads((baseline/'assets'/(k+'.json')).read_bytes())['segments']]]:link(p)
  if not v['bytes']:continue
  b=(baseline/'assets'/v['name']).read_bytes();assert sha(b)==v['sha256'] and len(b)==v['bytes']
  new,r=fuse(b,v['parts'],v['firstSlots'],tool,tmp);report[k]=r;save(v['name'],new)
  v.update(sha256=sha(new),bytes=len(new),parts=[dict(base=v['firstSlots'],bytes=len(new),offset=0)])
 for p in ('as.elf','x87.wasm','peer.c'):link(p)
 plan=json.dumps(plans,separators=(',',':')).encode()+b'\n';(dest/'peer.fragments.json').write_bytes(plan)
 p=(baseline/'pins.js').read_text();(out/'pins.js').write_text(re.sub(r'("peer.fragments.json": ")[a-f0-9]{64}',lambda m:m[1]+sha(plan),p))
 (here/'substitution.new.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
