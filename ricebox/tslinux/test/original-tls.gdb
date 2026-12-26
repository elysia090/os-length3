set pagination off
set disable-randomization off
set confirm off
catch syscall arch_prctl
run
python
import gdb, struct, hashlib, os
image=open(gdb.current_progspace().filename,'rb').read()
name={'457848aca4c3278e5bbe83f979c8c735e7fac45b4291bc93c75c0579f24b46cf':'jq','5aff6d3c441e86045e379d493eb149da64c40add0cec3edc9b214629feba8dcd':'rg'}[hashlib.sha256(image).hexdigest()]
pos=struct.unpack_from('<Q',image,32)[0]; ents,n=struct.unpack_from('<HH',image,54)
rows=[struct.unpack_from('<IIQQQQQQ',image,pos+ents*i) for i in range(n)]
p,=[r for r in rows if r[0]==7]
_,_,offset,va,_,files,mem,al=p
size=mem+((-mem-va)&(al-1))
fs=int(gdb.parse_and_eval('$rsi'))
assert int(gdb.parse_and_eval('$rdi'))==0x1002
raw=bytes(gdb.selected_inferior().read_memory(fs-size,mem))
template=image[offset:offset+files]+bytes(mem-files)
print('TLS_INIT',name,'mem',mem,'file',files,'distance',size,'native',hashlib.sha256(raw).hexdigest(),'elf',hashlib.sha256(template).hexdigest(),'equal',raw==template)
assert raw==template
if name=='rg':
    class InitialModuleAccess(gdb.Breakpoint):
        def stop(self):
            print('TLS_MODULE_ACCESS',name,'offset',904,'inferior',gdb.selected_inferior().pid)
            self.enabled=False
            return False
    watch=InitialModuleAccess('*(unsigned char*)'+str(fs-size+904),type=gdb.BP_WATCHPOINT,wp_class=gdb.WP_ACCESS)
end
disable 1
continue
