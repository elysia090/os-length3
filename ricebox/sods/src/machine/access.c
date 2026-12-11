#include "memory.h"
#include "cpu/writes.h"
#ifdef SODS_MACHINE_CPU
#include "cpu/page-mode.h"
#include "cpu/cell.h"
#define CELL_PARAM ,struct cpu_cell *cell
#define NO_CELL ,0
#else
#define CELL_PARAM
#define NO_CELL
#endif

// A non-bus fault is returned to the CPU owner; no exception frame is
// manufactured here. CR2 is updated on #PF only, never on #GP or a bus miss.
static uint64_t cr2,last_value;
static unsigned vector,error;
static int failure(int status,uint64_t va,unsigned access){
    if(status==MACHINE_NONCANONICAL)vector=13;
    else if(status==MACHINE_NOT_PRESENT || status==MACHINE_RESERVED || status==MACHINE_PROTECTION){
        vector=14;cr2=va;
        error=(status!=MACHINE_NOT_PRESENT) | ((access&ACCESS_WRITE)?2:0) |
              ((access&ACCESS_USER)?4:0) | (status==MACHINE_RESERVED?8:0) |
              ((access&ACCESS_EXEC)
#ifdef SODS_MACHINE_CPU
               &&machine_format.nx
#endif
               ?16:0);
    }
    return status;
}
#ifdef SODS_MACHINE_CPU
// The CPU already resolved an exact fetch or data span. Reuse its status without a second walk.
int machine_report_resolution(int status,uint64_t va,unsigned access){vector=error=0;return failure(status,va,access);}
#endif
MACHINE_PORT("faultVector") unsigned machine_fault_vector(void){return vector;}
MACHINE_PORT("faultError") unsigned machine_fault_error(void){return error;}
MACHINE_PORT("cr2") uint64_t machine_cr2(void){return cr2;}
MACHINE_PORT("lastValue") uint64_t machine_last_value(void){return last_value;}

MACHINE_PORT("translateRead")
int64_t machine_translate_read(uint64_t linear) {
    struct resolved s;vector=error=0;
    const int st=machine_resolve(linear,0,&s);
    return st?failure(st,linear,0):(int64_t)s.gpa;
}
MACHINE_PORT("readLinear8")
int machine_read_linear8(uint64_t linear) {
    const int64_t gpa=machine_translate_read(linear);
    return gpa<0?(int)gpa:machine_get_physical8((uint64_t)gpa);
}

// A scalar spans at most two leaves. No second lookup for another 4K inside
// the same huge leaf. Resolve the whole payload before retiring any bytes;
// A/D belongs to the individual translations, not the payload commit.
static uint64_t read_one(const uint8_t *p,unsigned n){
    if(n==1)return *p;
    if(n==2){uint16_t x;__builtin_memcpy(&x,p,2);return x;}
    if(n==4){uint32_t x;__builtin_memcpy(&x,p,4);return x;}
    uint64_t x;__builtin_memcpy(&x,p,8);return x;
}
static void write_one(uint8_t *p,unsigned n,uint64_t value){
    if(n==1)*p=(uint8_t)value;
    else if(n==2){const uint16_t x=(uint16_t)value;__builtin_memcpy(p,&x,2);}
    else if(n==4){const uint32_t x=(uint32_t)value;__builtin_memcpy(p,&x,4);}
    else __builtin_memcpy(p,&value,8);
}
static int operand(uint64_t va,unsigned width,unsigned cpl,unsigned wp,unsigned access,uint64_t value CELL_PARAM){
    vector=error=0;
    if((width!=1 && width!=2 && width!=4 && width!=8) || (cpl!=0 && cpl!=3) || wp>1)
        return MACHINE_BAD_ARGUMENT;
    access|=(cpl==3?ACCESS_USER:0)|(wp?ACCESS_WP:0);
    // A data operand's two endpoints must be canonical before it can access its
    // first byte. The instruction decoder, in contrast, requests fetch bytes
    // in program order: never fault on a later byte before authorizing the first.
    // Canonical boundaries are 4K aligned. The resolver checks the start once.
    if(!(access&ACCESS_EXEC) && (va&4095u)>4096u-width && !machine_canonical(va+width-1))
        return machine_has_root()?failure(MACHINE_NONCANONICAL,va,access):MACHINE_NO_ROOT;
    struct resolved s;
    int st=machine_resolve(va,access,&s);
    if(st)return failure(st,va,access);
    const unsigned n=width<s.remaining?width:s.remaining;
    const uint64_t first=s.gpa;
    if(n==width){
        uint8_t *p=machine_ram_span(first,n);if(!p)return MACHINE_NO_RAM;
#ifdef SODS_MACHINE_CPU
        if(cell){*cell=(struct cpu_cell){p,0,n};return 0;}
#endif
        if(access&ACCESS_WRITE){write_one(p,n,value);MACHINE_COMMITTED(p,n);}
        else last_value=read_one(p,n);
        return 0;
    }
    // A split MOV checks both virtual permissions before a physical bus
    // access. An instruction decoder, by contrast, must first obtain bytes
    // in address order to know whether there even is a following instruction.
    uint8_t *p=0;
    if(access&ACCESS_EXEC){
        p=machine_ram_span(first,n);if(!p)return MACHINE_NO_RAM;
    }
    va+=n;
    st=machine_resolve(va,access,&s);
    if(st)return failure(st,va,access);
    if(!(access&ACCESS_EXEC))p=machine_ram_span(first,n);
    if(!p)return MACHINE_NO_RAM;
    uint8_t *q=machine_ram_span(s.gpa,width-n);if(!q)return MACHINE_NO_RAM;
#ifdef SODS_MACHINE_CPU
    if(cell){*cell=(struct cpu_cell){p,q,n};return 0;}
#endif
    if(access&ACCESS_WRITE){
        __builtin_memcpy(p,&value,n);
        __builtin_memcpy(q,(uint8_t *)&value+n,width-n);
        MACHINE_COMMITTED(p,n);MACHINE_COMMITTED(q,width-n);
    }else{
        uint64_t x=0;__builtin_memcpy(&x,p,n);
        __builtin_memcpy((uint8_t *)&x+n,q,width-n);last_value=x;
    }
    return 0;
}
MACHINE_PORT("readOperand") int machine_read_operand(uint64_t va,unsigned width,unsigned cpl) {
    return operand(va,width,cpl,0,0,0 NO_CELL);
}
MACHINE_PORT("writeOperand") int machine_write_operand(uint64_t va,unsigned width,unsigned cpl,unsigned wp,uint64_t value) {
    return operand(va,width,cpl,wp,ACCESS_WRITE,value NO_CELL);
}
MACHINE_PORT("fetchBytes") int machine_fetch_bytes(uint64_t va,unsigned width,unsigned cpl) {
    return operand(va,width,cpl,0,ACCESS_EXEC,0 NO_CELL);
}

#ifdef SODS_MACHINE_CPU
int machine_prepare_write(uint64_t va,unsigned width,unsigned cpl,unsigned wp,struct cpu_cell *cell){
    return operand(va,width,cpl,wp,ACCESS_WRITE,0,cell);
}
#endif
