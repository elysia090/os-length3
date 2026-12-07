"""Create immutable instruction/table/data images from the unchanged Sods pin."""
import sys
from pathlib import Path
import struct
from frontend_sods import load, NUMERIC, MEM

# The same frame-layout pass serves both standalone image builders.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from frame_init import layout
from frame_copies import ELIDED_COPY, lower_functions

PIN = "fb0209df4ab379d143fe25c29ef1c46700d7aaa6e4603ad9345ea989cc7b01f4"
ELIDED = {"block", "loop", "end", "drop", ELIDED_COPY}
OP = {m[0]: op for op, m in NUMERIC.items() if isinstance(op,int) and op < 256} | {
    m[0]: op for op, m in MEM.items()
} | {"unreachable":0,"nop":1,"if":4,"else":5,"br":12,"br_if":13,"br_table":14,
     "return":15,"call":16,"call_indirect":17,"select":27,"local.get":32,
     "local.set":33,"local.tee":34,"global.get":35,"global.set":36,
     "memory.size":63,"memory.grow":64,"i32.const":65,"i64.const":66,
     "memory.copy":252,"memory.fill":252}

def pack(*fields):
    x=n=0
    for v,w in fields:
        assert 0<=v<1<<w, (v,w)
        x |= v<<n
        n += w
    return x

def instr(name, src=(), dst=(), ext=0,imm=0):
    # Actual Wasm operation + typed physical operand bindings. Unknown active
    # operations report unsupported; the host never decides whether reached.
    op=OP.get(name,0xfb) if isinstance(name,str) else name
    if isinstance(name,str) and name.startswith(("f32.","f64.")):
        op=0xfb
    assert len(src)<=3 and len(dst)<=1
    s=list(src)+[0]*(3-len(src))
    return pack((imm&0xffffffffffffffff,64),(ext,8),(s[2],8),(s[1],8),(s[0],8),
                (dst[0] if dst else 0,8),(len(src),2),(op,8))

def entry(pc, g, t, zero_end):
    return pack((pc,20),(len(t["params"]),4),(zero_end,8),(g["register_count"],8))

def image(m):
    assert m["sha256"]==PIN
    assert m["memories"]==[{"min":22,"max":None}]
    assert len(m["globals"])==1 and m["globals"][0]["value"]==1048576
    fs, elided_copies = lower_functions(m)
    types = m["types"]
    plans = [layout(f["code"], len(types[f["type"]]["params"]), len(f["locals"]))
             for f in fs]
    sig=[types.index(t) for t in types]
    reg=[]
    pc=0
    for f in fs:
        locations=[]
        for i in f["code"]:
            locations.append(pc);pc+=i["op"] not in ELIDED
        locations.append(pc)
        pc+=1
        reg.append(locations)
    code,meta,offsets=[],[],[]
    def func(i):
        f=fs[i];return entry(reg[i][0], f, types[f["type"]], plans[i].zero_end)
    for i,f in enumerate(fs):
        for r in f["code"]:
            name,src,dst=(r[k] for k in ("op","src","dst"))
            if name in ELIDED: continue
            src, dst = plans[i].remap(src), plans[i].remap(dst)
            ext=imm=0
            if "target" in r:
                js=r["target"];assert not any(c for _,c in js)
                if name=="br_table":
                    imm=pack((len(meta),20),(len(js)-1,10))
                    meta.extend(reg[i][j] for j,c in js)
                else: imm=reg[i][js[0][0]]
            elif name in ("call","call_indirect"):
                imm=len(meta)
                if name=="call":
                    target,tag,args=func(r["imm"]),0,src;src=[]
                else:
                    signature,table=r["imm"];assert table==0
                    target,tag,args=0,sig[signature],src[:-1];src=src[-1:]
                bindings=pack(*[(s,8) for s in args])
                meta.append(pack((target,40),(bindings,120),(tag,8)))
            elif OP.get(name) in MEM:
                _,kind,log,store=MEM[OP[name]]
                ext=log | (name.endswith("_s")<<2) | ((kind=="i64")<<3) | (store<<4)
                imm=r["imm"][1]
            elif name in ("i32.const","i64.const"): imm=r["imm"]
            elif name=="memory.fill": ext=1
            code.append(instr(name,src,dst,ext,imm));offsets.append(r["at"])
        result=bool(types[f["type"]]["results"])
        code.append(instr(255,[len(f["locals"])] if result else []));offsets.append(0)
    assert len(m["tables"])==1 and len(m["tables"][0]["entries"])==583
    ftable=[0 if j is None else pack((func(j),40),(1,1),(sig[fs[j]["type"]],8))
            for j in m["tables"][0]["entries"]]
    exports=[func(m["exports"][n]["index"]) for n in
             ("sods_alloc","sods_translate","sods_output_ptr","sods_output_len")]
    mem=bytearray(32*65536)
    for a in m["data"]:
        raw=bytes.fromhex(a["hex"]); off=a["offset"];mem[off:off+len(raw)]=raw
    return code,meta,offsets,ftable,exports,mem,elided_copies

def hexfile(path,value,digits):
    with path.open('w') as f:
        for v in value:f.write(f'{v:0{digits}x}\n')

def main(wasm,elf,out):
    code,meta,offsets,ftable,exports,mem,elided_copies=image(load(wasm))
    inp=Path(elf).read_bytes()
    out=Path(out);out.mkdir(parents=True,exist_ok=True)
    for name,data,n in [
        ("op",code,30),("meta",meta,44),("offsets",offsets,8),("table",ftable,13),
        ("elided-copies",sorted(elided_copies),8),("entries",exports,10),
        ("initial",(x[0] for x in struct.iter_unpack("<Q",mem)),16),("elf",inp,2),
        ("count",[len(code),len(meta),len(inp)],8)]:
        hexfile(out/(name+".hex"),data,n)
    print(len(code),len(meta),len(inp))

if __name__=="__main__": main(*sys.argv[1:])
