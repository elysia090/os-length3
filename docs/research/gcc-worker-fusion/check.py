"""Independent check of both serialized artifacts. Does not import fuse or the production reencoder."""
import hashlib,json,subprocess,struct,sys
if not __debug__: raise RuntimeError("verification cannot run with optimized Python")
from pathlib import Path
d=Path(__file__).resolve().parent
old=Path(sys.argv[1]).resolve()/'assets'
new=d/'candidate'/'assets'
def leb(v,p):
 x=s=0
 while True:
  y=v[p];p+=1;x|=(y&127)<<s
  if not y&128:return x,p
  s+=7
def buf(v,p):
 n,i=leb(v,p);assert i+n<=len(v);return v[i:i+n],i+n
def sc(v):
 assert v[:8]==b'\0asm\1\0\0\0';p=8;d={}
 while p<len(v):
  key=v[p];w,p=buf(v,p+1)
  if not key:key,i=buf(w,0);w=w[i:]
  assert key not in d;d[key]=w
 return d
def vec(v,parse):
 n,p=leb(v,0);out=[]
 for _ in range(n):
  t,p=parse(v,p);out.append(t)
 assert p==len(v);return out
def name_map(v):
 assert v[0]==1;v,p=buf(v,1)
 n,i=leb(v,0);maps={}
 for _ in range(n):
  j,i=leb(v,i);nm,i=buf(v,i);assert j not in maps;maps[j]=nm
 assert i==len(v);return maps
def el(v):
 assert v[:4]==b'\1\2\0\x41';base,p=leb(v,4);assert v[p-1]&64==0 and v[p:p+2]==b'\x0b\0';return base,vec(v[p+2:],leb)
def get(o,v):
 b=(o/v['name']).read_bytes();assert len(b)==v['bytes'] and hashlib.sha256(b).hexdigest()==v['sha256']; parts=[]
 for p in v['parts']:
  raw=b[p['offset']:p['offset']+p['bytes']];parts.append((p['base'],sc(raw)))
 return parts
def wl(v):return struct.pack('<I',v)
def emit(v):return wl(len(v))+v
def main():
 a,b=[json.loads((p/'peer.fragments.json').read_text()) for p in (old,new)];rs={};verified=0
 for k in a:
  x,y=a[k],b[k];assert x['firstSha']==y['firstSha'] and x['firstSlots']==y['firstSlots']
  if not x['bytes']:assert x==y;continue
  pieces=get(old,x); [(base,one)]=get(new,y);assert base==x['firstSlots']
  oldbase=base;all_elems=[];all_type=[];starts=bytearray();entries=bytearray();fnames={};corpus=bytearray();total=0;ncode=vec(one[10],buf);ni=13
  for f,part in pieces:
   assert part.keys()==one.keys() and set(one)=={1,2,3,9,10,b'sods.starts',b'sods.entries',b'name'} and (one[1],one[2])==(part[1],part[2]);bl,vals=el(part[9]);assert bl==oldbase and bl==f
   oldcode=vec(part[10],buf); nf=len(oldcode);assert nf==len(vals) and vals==list(range(ni,ni+nf));all_elems.extend(i+total for i in vals)
   for j,bb in enumerate(oldcode):corpus.extend(wl(total)+wl(ni)+wl(nf)+emit(bb)+emit(ncode[total+j]))
   for idx,v in name_map(part[b'name']).items():
    z=idx if idx<ni else idx+total
    if z in fnames:assert idx<ni and fnames[z]==v
    fnames[z]=v
   all_type.extend(vec(part[3],leb));starts.extend(part[b'sods.starts']);entries.extend(part[b'sods.entries']);oldbase+=nf;total+=nf
  assert el(one[9])==(base,all_elems) and all_type==vec(one[3],leb)
  assert name_map(one[b'name'])==fnames and starts==one[b'sods.starts'] and entries==one[b'sods.entries']
  assert len(ncode)==total==len(starts)//8
  sp=subprocess.run([d/'reindex/target/release/verify-corpus'],input=corpus,capture_output=True,check=True)
  rs[k]=json.loads(sp.stdout);verified+=total
 print(json.dumps(dict(verifiedFunctionBodies=verified,programs=rs),indent=2))
if __name__=='__main__':main()
