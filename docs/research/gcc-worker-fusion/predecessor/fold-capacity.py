"""Set table minimum to the exact final legacy recurrence, for pinned peer closure."""
import gzip, hashlib, json, re, sys
from pathlib import Path

target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path('folded')
dense = '--dense' in sys.argv

def le(n):
    out=bytearray()
    while n>=128:
        out.append((n&127)|128);n>>=7
    out.append(n)
    return bytes(out)

def read(x,i):
    r=s=0
    while True:
        c=x[i];i+=1;r|=(c&127)<<s
        if c<128:return r,i
        s+=7

def sections(b):
    assert b[:8]==b'\x00asm\x01\0\0\0'
    i=8
    while i<len(b):
        tag=b[i];n,p=read(b,i+1);q=p+n
        assert q<=len(b)
        yield tag,b[p:q],b[i:q]
        i=q

def file(p,x):
    p.unlink(missing_ok=True)
    p.write_bytes(x)

def sha(b):return hashlib.sha256(b).hexdigest()
base=target/'assets'
planp=base/'peer.fragments.json'
plan=json.loads(planp.read_text());result={}
for program,d in plan.items():
    p=base/(program+'.wasm'); x=p.read_bytes()
    assert sha(x)==d['firstSha']
    ss=list(sections(x))
    tabs=[s for t,s,b in ss if t==4]
    assert len(tabs)==1 and tabs[0][:3]==b'\x01\x70\x00' # one funcref table, unbounded
    assert 8 not in [t for t,s,b in ss] # no start able to observe interim size
    before,off=read(tabs[0],3)
    assert off==len(tabs[0]) and before==d['firstSlots']
    end=before; capacity=before; history=[before]
    if d['parts']:
        raw=(base/d['name']).read_bytes()
        for part in d['parts']:
            view=raw[part['offset']:part['offset']+part['bytes']]
            elem=next(s for t,s,_ in sections(view) if t==9)
            assert elem[:4]==b'\x01\x02\x00\x41'
            slot,i=read(elem,4)
            count,_=read(elem,i+2)
            assert elem[i-1]&0x40==0 and slot==end==part['base'] and elem[i:i+2]==b'\x0b\x00'
            end=slot+count
            if capacity<end: capacity=max(end,2*capacity);history.append(capacity)
    original_final=capacity
    if dense: capacity=end
    encoded=tabs[0][:3]+le(capacity)
    y=x[:8]+b''.join(bytes([4])+le(len(encoded))+encoded if t==4 else raw for t,_,raw in ss)
    if x!=y:
        file(p,y)
        file(base/(program+'.wasm.gz'),gzip.compress(y,compresslevel=3,mtime=0))
    meta=base/(program+'.json')
    m=json.loads(meta.read_text());assert m['wasm']['sha256']==d['firstSha']
    m['wasm']['sha256']=d['firstSha']=sha(y);m['wasm']['bytes']=len(y)
    file(meta,(json.dumps(m,indent=2)+'\n').encode())
    result[program]={'minimumBefore':before,'minimumAfter':capacity,'end':end,'legacyFinal':original_final,'recurrence':history,
                     'oldPayload':tabs[0].hex(' '),'newPayload':encoded.hex(' '),
                     'allOtherSectionsByteIdentical':True}
file(planp,(json.dumps(plan,separators=(',',':'))+'\n').encode())
pins=target/'pins.js';text=pins.read_text()
for key in [k+'.json' for k in plan]+[planp.name]:
    text,n=re.subn(r'("'+re.escape(key)+r'": ")[0-9a-f]{64}',r'\g<1>'+sha((base/key).read_bytes()),text)
    assert n==1
pins.write_text(text)
print(json.dumps(result,indent=2))
