#!/usr/bin/env python3
"""An independent live/physical Plan-capacity, rollback and relocation gate."""
import argparse
import json
import os
import random
import shlex
import subprocess as sp
from pathlib import Path
from hashlib import sha256
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--compiler', type=Path, required=True)
parser.add_argument('--baseline', type=Path, help='also require byte equality against this compiler')
parser.add_argument('--results', type=Path, required=True)
parser.add_argument('--cc', default=os.environ.get('CC', 'cc'))
args = parser.parse_args()
compilers = [p.resolve() for p in (args.baseline, args.compiler) if p is not None]
oracle_cc = shlex.split(args.cc)
P = args.results.resolve()
Q = P/'oracle'
Q.mkdir(parents=True, exist_ok=True)
F = P/'cases'
F.mkdir(exist_ok=True)
ENV={**os.environ,'LC_ALL':'C'}
DIGEST={}
def tokens(n,value):
    # Adjacent literal tokens avoid conflating the Plan limit with the
    # expression-depth limit in the emitted-object oracle.
    piece='"'+chr(97+value)+'"' if isinstance(value,int) else value
    return ' '.join([piece]*n)
def macro(name,count,value):return f'#define {name} {tokens(count,value)}\n'
def front(n,tail, val=7):
    return ''.join(macro(f'K{i:03d}',160,i%10) for i in range(n))+macro('TAIL',tail,val)
full=front(102,64)
six_small=''.join(macro(f'K{i:03d}',160,i%10) for i in range(100))+''.join(macro(f'S{i}',64,i) for i in range(6))
assert (102*160+64)==16384
cap='object macro template capacity exceeded'
fncap='function macro template capacity exceeded'
hdr='#undef K013\n'
pass_cases={
 'empty-and-same-at-cap':(full+macro('K003',160,3)+'#define EMPTY\nint result(void){return EMPTY sizeof(K003)+sizeof(TAIL)+K003[0]+TAIL[0];}\n',430),
 'reclaim-full':(full+hdr+macro('BACK',160,2)+'int result(void){return sizeof(K101)+sizeof(BACK)+sizeof(TAIL)+K101[0]+BACK[0]+TAIL[0];}\n',688),
 'partial-plan':(front(102,60)+hdr+f'#define COPY(x) {tokens(160,"x")}\nint result(void){{return sizeof(COPY("x"))+COPY("x")[0]+sizeof(TAIL)+TAIL[0];}}\n',446),
    # A pasted and a stringified parameter both cross physical pressure.
    # The committed body must keep its use rows and paste flags.
 'paste-across-pressure':(front(102,60)+ '#define EXTRA 1\n'+hdr+'#define JOIN(a,b) ((a##b)+a)\nint result(void){return JOIN(1,2)+sizeof(TAIL)+TAIL[0];}\n',178),
 'stringify-across-pressure':(front(102,60)+hdr+
      '#define MIX(x) ((int)(sizeof(#x))+((x)*2))\n'
      'int result(void){return MIX(21)+sizeof(TAIL)+TAIL[0];}\n',210),
 # Each retired slice has 64 slots, individually too short. Total is enough.
    'multiple-small-holes':(six_small+
      '#undef S0\n#undef S2\n#undef S4\n'+macro('BACK',160,2)+
      'int result(void){return sizeof(BACK)+sizeof(S5)+sizeof(K099)+BACK[0]+S5[0]+K099[0];}\n',694),
    # The useful hole is not the most recently retired one.
    'older-exact-fit':(six_small+'#undef K097\n#undef S4\n'+macro('BODY',160,8)+
      'int result(void){return sizeof(BODY)+BODY[0]+sizeof(S5)+S5[0];}\n',433),
    # Both sides coalesce into one 192-entry extent. Reuse an initial
    # 160-entry slice and then the remaining 32 beyond a size-class boundary.
    'coalesce-and-split':(six_small+'#undef S2\n#undef S0\n#undef S1\n'+
      macro('BODY',160,8)+macro('REST',32,1)+
      'int result(void){return sizeof(BODY)+BODY[0]+sizeof(REST)+REST[0];}\n',397),
    'retract-merged-tail':(full+'#undef K101\n#undef TAIL\n'+
      macro('BODY',160,2)+macro('LAST',64,8)+
      'int result(void){return sizeof(BODY)+BODY[0]+sizeof(LAST)+LAST[0];}\n',430),
    'alternating-exact-fits':(front(102,62)+'#define A 1\n#define B 2\n'+
      ('#undef A\n#define A 12\n#undef B\n#define B 18\n'*128)+
      'int result(void){return A+B+sizeof(TAIL)+TAIL[0];}\n',197),
    # The fixed hosted seed owns 33 plans. Two disjoint holes in its
    # private working copy force packing at the very beginning.
    'hosted-mutates-seed':(front(102,31)+
      '#undef __SIZEOF_INT__\n#undef __SIZEOF_LONG_LONG__\n#define FUSED + 19\n'
      '#if defined(__SIZEOF_INT__) || defined(__SIZEOF_LONG_LONG__)\n#error private seed removal failed\n#endif\n'
      'int result(void){return FUSED+sizeof(TAIL);}\n#undef FUSED\n#define __SIZEOF_INT__ 77\n',51),
    'hosted-fresh-seed':('#if __SIZEOF_INT__ != 4 || __SIZEOF_LONG_LONG__ != 8\n'
      '#error restored seed was mutated\n#endif\nint result(void){return __SIZEOF_INT__;}\n',4),
 # Directives and expansions repeat a macro name after a dense slot swap.
 'cycle-after-rebase':(front(102,62)+hdr+
      '#define CYCLE_A CYCLE_B\n#define CYCLE_B CYCLE_A\n'
      '#define COPY(x) ((x)+9)\n'
      '#ifdef CYCLE_A\n#undef CYCLE_B\n#define CYCLE_B COPY(6)\n#endif\n'
      'int result(void){return CYCLE_A+sizeof(TAIL)+TAIL[0];}\n',182),
}
fail_cases={
 'one-over-live-cap':(full+'#define BAD 1\n',cap),
 'va-live-cap-precedence':(full+'#define BAD __VA_ARGS__\n',cap),
 'quote-at-cap-precedence':(full+'#define BAD(x) #\n',"macro '#' must precede a parameter"),
 'paste-at-cap-precedence':(full+'#define BAD ## a\n',"macro '##' requires an operand on each side"),
 'function-at-cap':(full+'#define BAD(x) x\n',fncap),
 'va-physical-cap-not-live':(full+hdr+'#define BAD __VA_ARGS__\n','__VA_ARGS__'),
 'capacity-after-reallocation':(full+hdr+macro('BACK',160,5)+'#define BAD 3\n',cap),
 'body-cap-with-free-room':(front(10,4)+'#define BAD '+tokens(160,1)+' +\n',cap),
 'failure-after-pending-rebase':(front(102,60)+hdr+
      '#define BAD(x) ((x)+2+__VA_ARGS__)\n', '__VA_ARGS__'),
}
def run(cc,more, status=0, hosted=False):
    profile=['--target=x86_64-linux-musl'] if hosted else []
    r=sp.run([cc,*profile,*more,'unit.c'],cwd=Q,env=ENV,capture_output=True)
    assert r.returncode==status,(cc,more,status,r.returncode,r.stdout[-400:],r.stderr[-1200:])
    return r.stdout,r.stderr
def paired(text,expected,diagnostic=None,hosted=False):
    (Q/'unit.c').write_text(text)
    outs=[]
    for cc in compilers:
        (Q/'unit.o').write_bytes(b'keep prior .o')
        (Q/'unit.d').write_bytes(b'keep prior .d')
        pp=run(cc,['-E','-P'],expected,hosted)
        obj=run(cc,['-c','-MMD','-MF','unit.d','-o','unit.o'],expected,hosted)
        art=((Q/'unit.o').read_bytes(),(Q/'unit.d').read_bytes())
        if expected:
            assert diagnostic.encode() in pp[1] and not pp[0] and not obj[0],(diagnostic,pp)
            assert pp[1]==obj[1]
            assert art==(b'keep prior .o',b'keep prior .d')
        else:
            assert not (pp[1] or obj[0] or obj[1])
            assert art[0][:6]==b'\x7fELF\x02\x01'
            assert art[1]==b'unit.o: unit.c\n'
        outs.append((pp,obj,art))
    assert outs[0]==outs[-1],(outs[0][0][1],outs[-1][0][1])
    r=outs[-1]
    return r[0][0],r[0][1],r[2][0]
for name,(text,value) in pass_cases.items():
    (F/(name+'.c')).write_text(text)
    pp,_,elf=paired(text,0,hosted=name.startswith('hosted-'))
    (F/(name+'.o')).write_bytes(elf)
    (Q/'driver.c').write_text(f'int result(void); int main(void){{return result()!={value};}}\n')
    sp.run([*oracle_cc,'-O0','-no-pie','driver.c','unit.o','-o','verify'],cwd=Q,check=True)
    q=sp.run([Q/'verify'],cwd=Q)
    if q.returncode:
        raise AssertionError((name,value,pp[-400:]))
    DIGEST[name]=sha256(elf).hexdigest()
    print('PASS',name,'independent link/run',value)
for name,(text,message) in fail_cases.items():
    (F/(name+'.c')).write_text(text)
    _,err,_=paired(text,1,message)
    (F/(name+'.stderr')).write_bytes(err)
    DIGEST[name]=err.decode().strip()
    print('PASS',name,err.decode().strip())
# Alternating tombstones and full-range rebase throughout a TU; each live
# selected body has a different token count/value and recorded oracle value.
fuzz_trials=12
for case in range(fuzz_trials):
    rng=random.Random(1207393+case)
    bodies={f'K{i:03d}':(160,i%7) for i in range(92)}
    script=[macro(name,*desc) for name,desc in bodies.items()]
    slots=sum(n for n,_ in bodies.values())
    for i in range(145):
        name=rng.choice(list(bodies))
        n,v=bodies.pop(name)
        slots-=n
        script.append(f'#undef {name}\n')
        n=2*rng.randrange(8,81);v=rng.randrange(1,8)
        if slots+n>16384: continue
        name=f'T{i:03d}'
        bodies[name]=(n,v)
        slots+=n
        script.append(macro(name,n,v))
        if i%20==0:
            name=rng.choice(tuple(bodies))
            n,v=bodies[name]
            script.append(f'int check{i}(void){{return sizeof({name})+{name}[0];}}\n')
    name=next(iter(bodies));n,v=bodies[name]
    script.append(f'int result(void){{return sizeof({name})+{name}[0];}}\n')
    text=''.join(script)
    (F/(f'lifetime-{case:02d}.c')).write_text(text)
    _,_,elf=paired(text,0)
    (F/(f'lifetime-{case:02d}.o')).write_bytes(elf)
print('PASS',fuzz_trials,'deterministic lifetime traces')
# Keep the live arena completely full after every round, but change
# the number, sizes and positions of the replacement ranges each time.
for case in range(8):
    rng=random.Random(405529+case)
    bodies={**{f'K{i:03d}':(160,i%7) for i in range(102)},'TAIL':(64,7)}
    script=[macro(name,*desc) for name,desc in bodies.items()]
    for roundno in range(18):
        reclaimed=0
        for name in rng.sample(list(bodies),rng.randrange(1,5)):
            reclaimed+=bodies.pop(name)[0]
            script.append(f'#undef {name}\n')
        part=0
        while reclaimed:
            n=rng.randrange(40,min(reclaimed,160)+1) if reclaimed>160 else reclaimed
            name=f'T{roundno}_{part}'
            bodies[name]=(n,rng.randrange(1,8))
            script.append(macro(name,*bodies[name]))
            reclaimed-=n
            part+=1
        assert sum(n for n,_ in bodies.values())==16384
        name=rng.choice(list(bodies))
        script.append(f'int check{roundno}(void){{return sizeof({name})+{name}[0];}}\n')
    text=''.join(script)
    name=f'full-shapes-{case:02d}'
    (F/(name+'.c')).write_text(text)
    _,_,elf=paired(text,0)
    (F/(name+'.o')).write_bytes(elf)
print('PASS 8 saturated, reshaped lifetime traces')
(P/'plan-arenas.json').write_text(json.dumps(DIGEST,indent=2)+'\n')
