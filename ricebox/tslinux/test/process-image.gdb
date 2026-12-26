set pagination off
set confirm off
set disable-randomization off
set startup-with-shell off
unset environment
set environment IMAGE_ONE first:entry
set environment IMAGE_TWO second_value
starti
python
# Read only this debugger's own starting inferior. Normalize PIE addresses
# against the actual PC; no initial bytes or relocation are installed here.
import gdb, struct, hashlib, json
inf = gdb.selected_inferior()
elf = open(gdb.current_progspace().filename, 'rb').read()
u16 = lambda n: struct.unpack_from('<H', elf, n)[0]
u64 = lambda n: struct.unpack_from('<Q', elf, n)[0]
reg = lambda n: int(gdb.parse_and_eval('$' + n))
read = lambda at, length: inf.read_memory(at,length).tobytes()
q = lambda at: struct.unpack('<Q', read(at,8))[0]
def string(at):
    b=bytearray()
    for off in range(131072):
        c=read(at+off,1)
        if c==b'\0': return b.decode()
        b.extend(c)
    raise ValueError('unterminated stack string')
sha=lambda b: hashlib.sha256(b).hexdigest()
bias=reg('rip')-u64(24); stack=reg('rsp')
if u16(16)==2: assert bias==0
rows=[struct.unpack_from('<IIQQQQQQ',elf,u64(32)+i*56) for i in range(u16(56))]
maps=[]
for line in open('/proc/%d/maps'%inf.pid):
    region,access,*_=line.split()
    lo,hi=[int(s,16) for s in region.split('-')]
    maps.append((lo,hi,access[:3]))
def rights(at):
    return next(flags for lo,hi,flags in maps if lo<=at<hi)
loads=[]; table=None
for tag,flags,offset,va,_,files,mem,align in rows:
    if tag==2: table=(offset,files)
    if tag!=1 or not mem: continue
    raw=read(bias+va,files) if files else b''
    zeros=read(bias+va+files,mem-files) if mem>files else b''
    assert raw==elf[offset:offset+files]
    # Read the actual native VMA at each page. p_flags do not describe
    # anonymous BSS permissions and the read-only tail need not be zero.
    runs=[];delta=0
    while delta<mem:
        start=bias+va+delta;length=min(mem-delta,4096-start%4096)
        flags=rights(start);assert rights(start+length-1)==flags
        if runs and runs[-1][2]==flags: runs[-1][1]+=length
        else: runs.append([delta,length,flags])
        delta+=length
    loads.append(dict(va=va,file=files,memory=mem,permissions=runs,sourceHash=sha(raw),
                      tailBytes=len(zeros),tailHash=sha(zeros),tailNonzero=sum(c!=0 for c in zeros)))
ptr=stack;argc=q(ptr);ptr+=8
def words():
    global ptr
    values=[]
    while True:
        word=q(ptr);ptr+=8
        if not word: return values
        values.append(string(word))
argv=words();env=words();assert len(argv)==argc
aux={}
while True:
    tag=q(ptr);value=q(ptr+8);ptr+=16
    if not tag: break
    aux[tag]=value
assert aux[9]==reg('rip') and len(read(aux[25],16))==16 and not stack%16
values={str(tag):aux[tag] for tag in [3,4,5,6,7,9,11,12,13,14,23]}
values['3']-=bias;values['9']-=bias
report=dict(entry=reg('rip')-bias,stackAlignment=stack%16,argv=argv,env=env,aux=values,execfn=string(aux[31]),randomBytes=16,loads=loads)
rels=[]
if table:
    off,size=table;tags={}
    for p in range(off,off+size,16):
        t,x=struct.unpack_from('<QQ',elf,p)
        if t==0: break
        tags[t]=x
    if tags.get(8,0):
        off=next(o+tags[7]-va for t,_,o,va,_,f,_,_ in rows if t==1 and va<=tags[7] and tags[7]+tags[8]<=va+f)
        assert tags[9]==24
        for p in range(off,off+tags[8],24):
            spot,info,add=struct.unpack_from('<QQq',elf,p)
            if info==8: rels.append((spot,add))
if rels:
    gdb.execute('catch syscall arch_prctl',to_string=True)
    gdb.execute('continue',to_string=True)
    assert reg('orig_rax')==158 and reg('rdi')==0x1002 # ARCH_SET_FS, not an arbitrary arch_prctl
pairs=bytearray()
for spot,add in rels:
    val=(q(bias+spot)-bias)%(1<<64)
    assert val==add%(1<<64), 'guest did not self-relocate %x'%spot
    pairs.extend(struct.pack('<QQ',spot,val))
report['relative']={'count':len(rels),'normalizedHash':sha(pairs)}
print('IMAGE_EXEC '+json.dumps(report,separators=(',',':')))
end
quit
