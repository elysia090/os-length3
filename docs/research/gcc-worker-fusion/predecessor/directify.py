#!/usr/bin/env python3
import hashlib, gzip, json, pathlib, re, sys
root=pathlib.Path(sys.argv[1] if len(sys.argv)>1 else 'assets-exact').resolve(); out=pathlib.Path(sys.argv[2] if len(sys.argv)>2 else 'assets-direct')
out.mkdir(exist_ok=True)
def leb(n):
    b=bytearray()
    while n>=128:
        b.append(n%128+128); n//=128
    b.append(n); return bytes(b)
def sleb(n):
    b=bytearray()
    while not n<64:
        b.append(n%128+128);n//=128
    b.append(n); return bytes(b)
def read(b,i=0):
    o=0; shift=0
    while True:
        v=b[i]; i+=1; o|=(v&127)<<shift
        if v<128:return o,i
        shift+=7
def name(n):return leb(len(n))+n
def sec(i,b):return bytes([i])+leb(len(b))+b
def sections(b):
    assert b[:8]==b'\0asm\1\0\0\0'
    i=8
    while i<len(b):
        s=b[i]; n,j=read(b,i+1); yield s,b[j:j+n]; i=j+n
    assert i==len(b)
def direct(b,base):
    out=[]; seen=set()
    for i,x in sections(b):
        if i==2:
            n,p=read(x)
            out.append(sec(i,leb(n+1)+x[p:]+name(b'main')+name(b'table')+b'\x01\x70\0\0'))
            seen.add(i)
        elif i==4:
            assert x[:3]==b'\1\x70\1'
            n,p=read(x,3); m,e=read(x,p); assert n==m and len(x)==e
            seen.add(i)
        elif i==7:
            assert x==b'\1\5table\1\0',x
            seen.add(i)
        elif i==9:
            assert x[:6]==b'\1\x02\0\x41\0\x0b',x[:8].hex()
            k,p=read(x,7); assert k==n,(base,k,n,x[:20].hex())
            out.append(sec(i,x[:4]+sleb(base)+x[5:]))
            seen.add(i)
        else:
            assert i!=8, 'unexpected Wasm start function'
            out.append(sec(i,x))
    assert seen=={2,4,7,9}
    return b[:8]+b''.join(out),n
for x in root.iterdir():
    if x.is_file() and not re.search(r'\.(?:fragments|fragments.gz|fragments.json)$',x.name):
        target=out/x.name
        if not target.exists():target.symlink_to(x)
audit={}
for path in sorted(root.glob('*.fragments.json')):
    name0=path.name.split('.')[0]; audit[name0]={'modules':0,'slots':0}
    m=json.loads(path.read_text())
    for v in m.values():
        if v['bytes']:
            b=(root/v['name']).read_bytes()
            assert hashlib.sha256(b).hexdigest()==v['sha256']
            data=bytearray()
            for p in v['parts']:
                x,n=direct(b[p['offset']:p['offset']+p['bytes']],p['base'])
                p['offset']=len(data); p['bytes']=len(x)
                data.extend(x)
                audit[name0]['modules']+=1; audit[name0]['slots']+=n
            v['sha256']=hashlib.sha256(data).hexdigest(); v['bytes']=len(data)
            (out/v['name']).write_bytes(data)
            (out/(v['name']+'.gz')).write_bytes(gzip.compress(data,compresslevel=5,mtime=0))
    (out/path.name).write_text(json.dumps(m,separators=(',',':'))+'\n')
pathlib.Path('direct-stats.json').write_text(json.dumps(audit,indent=2)+'\n')
