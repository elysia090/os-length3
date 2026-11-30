#!/usr/bin/env python3
"""Independent ELF64 x86-64 ET_REL audit; no compiler/assembler calls."""
from collections import Counter
from hashlib import sha256
from pathlib import Path
import struct

s_hdr = struct.Struct('<IIQQQQIIQQ')
s_sym = struct.Struct('<IBBHQQ')
s_rela = struct.Struct('<QQq')
s_elf = struct.Struct('<16sHHIQQQIHHHHHH')
expected = {
    'core':{'defined':{'coz_mix','coz_align_live','coz_logic','coz_array','coz_unsigned','coz_control','coz_void'},
            'calls':{'gcc_six':3,'abi_entry_mod16':3,'coz_peer':1}},
    'peer':{'defined':{'coz_peer'},'calls':{'gcc_twist':1}}
}

def Cstr(blob,i):
    return blob[i:blob.index(b'\0',i)].decode('ascii')

def section_bytes(raw, section):
    return raw[section['start']:section['start']+section['size']]

def read_et_rel(artifact):
    raw=Path(artifact).read_bytes()
    ident,et,machine,version,entry,phoff,shoff,flags,size,phsz,phnum,shsz,shnum,nindex=s_elf.unpack_from(raw)
    assert ident[:7]==b'\x7fELF\x02\x01\x01' and (et,machine,version)==(1,62,1)
    assert (entry,phoff,phnum)==(0,0,0) and size==s_elf.size and shsz==s_hdr.size and nindex<shnum
    assert shoff+shnum*s_hdr.size<=len(raw)
    sections=[]
    for k in range(shnum):
        name,typ,flags,addr,off,n,link,info,align,entsize=s_hdr.unpack_from(raw,shoff+k*shsz)
        if typ!=8:assert off+n<=len(raw)
        sections.append(dict(nameoff=name,type=typ,flags=flags,start=off,size=n,link=link,info=info,align=align,entsize=entsize,index=k))
    content=lambda s:section_bytes(raw,s)
    strings=content(sections[nindex])
    for s in sections:s['name']=Cstr(strings,s['nameoff'])
    byname={s['name']:s for s in sections}
    text,symtab,rela=map(byname.__getitem__,('.text','.symtab','.rela.text'))
    assert text['type']==1 and text['flags']&7==6
    assert symtab['type']==2 and symtab['entsize']==s_sym.size and symtab['size']%s_sym.size==0
    assert rela['type']==4 and rela['entsize']==s_rela.size and rela['size']%s_rela.size==0
    assert rela['info']==text['index'] and rela['link']==symtab['index']
    st=sections[symtab['link']]
    assert st['type']==3
    strings=content(st)
    symbols=[]
    for i,(name,info,vis,k,value,n) in enumerate(s_sym.iter_unpack(content(symtab))):
        sym=Cstr(strings,name)
        assert ((info>>4)==0)==(i<symtab['info'])
        if info>>4==1 and info&15==2 and k==text['index']:
            assert n>0 and value+n<=text['size']
        symbols.append(dict(name=sym,bind=info>>4,type=info&15,section=k,value=value,size=n))
    return raw, sections, symbols, list(s_rela.iter_unpack(content(rela)))

def inspect(artifact,profile):
    raw,sections,symbols,relocations=read_et_rel(artifact)
    byname={s['name']:s for s in sections}
    text=byname['.text']
    defined={s['name'] for s in symbols if s['bind']==1 and s['type']==2 and s['section']==text['index']}
    assert defined==expected[profile]['defined'],(defined,expected[profile])
    pc_rel=[];counts=Counter();txt=section_bytes(raw,text)
    for offset,info,addend in relocations:
        ty=info&0xffffffff;s=symbols[info>>32]
        assert 1<=offset<=len(txt)-4
        if s['name'] not in expected[profile]['calls']:continue
        assert s['bind']==1 and s['section']==0,(s,offset)
        assert ty==4 and addend==-4 and txt[offset-1]==0xe8,(offset,ty,addend,s)
        pc_rel.append(dict(offset=offset,symbol=s['name'],type='R_X86_64_PLT32',addend=addend))
        counts[s['name']]+=1
    assert counts==expected[profile]['calls'],counts
    gnustack=byname.get('.note.GNU-stack')
    if gnustack:assert gnustack['flags']&4==0
    return dict(sha256=sha256(raw).hexdigest(),bytes=len(raw),symbols=symbols,sections=sections,relevantCallRelocations=pc_rel,
                hasNonExecutableGnuStackNote=gnustack is not None)
