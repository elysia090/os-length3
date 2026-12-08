#include <vm/io.h>
#include <stdio.h>
#include <string.h>
static _Alignas(8) pl_u8 arena[65536];
static vm_memory memory;
static vm_memory_page pages[6];
static vm_memory_branch branches[5];
static machine_state state;
static machine_segments segments;
static vm_clock clock_owner;
static vm_pit pit;
static vm_pic pic;
static vm_rtc rtc;
static vm_uart uart, control_uart;
static int control_wired;
static vm_console console_owner;
static vm_post post;
static vm_acpi_fixed acpi_fixed;
static unsigned failures, permissions, absent_transfers;
#define EXPECT(x) do { if (!(x)) { fprintf(stderr,"io: line %u\n",(unsigned)__LINE__); ++failures; } } while (0)
static void put(pl_u32 at, pl_u64 value, pl_u32 size)
{ for (pl_u32 i = 0u; i < size; ++i) arena[at+i] = (pl_u8)(value >> (i*8u)); }
static pl_u64 get(pl_u32 at)
{ pl_u64 value=0u; for (pl_u32 i=0u;i<8u;++i) value |= (pl_u64)arena[at+i] << (i*8u); return value; }
static void reset(pl_u32 cpl, pl_u32 iopl)
{
    memset(arena,0,sizeof arena); put(0u,9u,8u);
    for (pl_u32 i = 0u; i < 4u; ++i) {
        pages[i]=(vm_memory_page){(i+1ull)*4096u,(i+2u)*4096u,3u,VM_MEMORY_RAM,0u,0u};
        put(pages[i].offset+(i==2u ? 16u : 0u), (i==3u ? 0x8000u : (i+2ull)*4096u)|3u,8u);
    }
    pages[4]=(vm_memory_page){0x8000u,28672u,3u,VM_MEMORY_RAM,0u,0u};
    pages[5]=(vm_memory_page){0x9000u,32768u,3u,VM_MEMORY_RAM,0u,0u};
    put(20480u+8u,0x9003u,8u);
    EXPECT(!vm_memory_open(&memory,arena,sizeof arena,4096u,pages,6u,6u,branches,9u));
    state=(machine_state){0}; state.cr0=0x80010011u; state.cr3=0x1000u; state.cr4=32u;
    state.efer=0x500u; state.rip=0x400001u; state.rflags=0x10202u|((pl_u64)iopl<<12u);
    state.system[MACHINE_SYSTEM_CS]=16u|cpl; state.retired=42u;
    segments=(machine_segments){0}; segments.version=MACHINE_SEGMENTS_ABI_VERSION;
    segments.cache[MACHINE_SEGMENT_CS].attributes=0xa09bu;
    segments.cache[MACHINE_SEGMENT_TR]=(machine_segment_cache){0x400000u,8191u,0x008bu};
    put(28672u+102u,104u,2u);
    vm_clock_close(&clock_owner); vm_pit_reset(&pit); vm_pic_reset(&pic);
    vm_rtc_reset(&rtc);
    vm_uart_reset(&uart);
    vm_uart_reset(&control_uart);control_wired=0;
    vm_console_close(&console_owner);
    post=(vm_post){0};
    acpi_fixed=(vm_acpi_fixed){0};
}
static machine_result io(pl_u32 coordinate, pl_u32 transfer, pl_u64 value)
{ return vm_io_transfer(&memory,0u,&state,&segments,&clock_owner,&pit,&pic,&rtc,&uart,control_wired?&control_uart:NULL,&console_owner,&post,&acpi_fixed,coordinate,transfer,value); }
static machine_result time_read(void)
{ return vm_time_read(&memory,0u,&state,&segments,&clock_owner,&console_owner); }
static pl_u64 ticket(void) { return get(32u); }
static void reply(pl_u64 ns)
{ EXPECT(!vm_clock_reply(&clock_owner,9u,0u,&state,ticket(),ns)); }
static void transfer(pl_u64 ns, pl_u32 coordinate, pl_u32 write, pl_u32 value)
{
    machine_state before=state; machine_segments hidden=segments; vm_pit old=pit;
    EXPECT(io(coordinate,1u|(write ? MACHINE_IO_WRITE : 0u),value)==18u);
    EXPECT(!memcmp(&state,&before,sizeof state) && !memcmp(&segments,&hidden,sizeof hidden)
           && !memcmp(&pit,&old,sizeof pit));
    EXPECT(!get(40u) || (get(40u) == ((pl_u64)MACHINE_CLOCK_REQUEST << 32u)));
    reply(ns); EXPECT(!io(coordinate,1u|(write ? MACHINE_IO_WRITE : 0u),value));
    EXPECT(!memcmp(&state,&before,sizeof state));
}
/* Exhaust rotation and in-service blocking independently of the
 * implementation. Cascade/ELCR are tested separately. */
static void pic_priority_order(void)
{
    for (pl_u32 priority=0u;priority<8u;++priority)
        for (pl_u32 requests=0u;requests<256u;++requests)
            for (pl_u32 service=0u;service<256u;++service) {
                vm_pic test={0};
                vm_pic_chip *chip=&test.chip[0];
                chip->base=32u;chip->single=1u;chip->priority=(pl_u8)priority;
                chip->request=(pl_u8)requests;chip->service=(pl_u8)service;
                int selected=-1;
                for (pl_u32 rank=0u;rank<8u;++rank) {
                    pl_u32 irq=(rank+priority)%8u, bit=1u<<irq;
                    if (service&bit) break;
                    if (requests&bit) { selected=(int)irq;break; }
                }
                EXPECT(vm_pic_pending(&test)==(selected>=0));
                EXPECT(vm_pic_acknowledge(&test)==(selected<0?39:32+selected));
            }
}

int main(void)
{
    pic_priority_order();
    for (pl_u32 cpl=0u;cpl<4u;++cpl) for (pl_u32 iopl=0u;iopl<4u;++iopl)
    for (pl_u32 width=1u;width<=4u;width*=2u) for (pl_u32 bit=0u;bit<16u;++bit) {
        reset(cpl,iopl); pl_u32 coordinate=0x61u;
        put(28672u+104u+(coordinate>>3u),1u<<bit,2u);
        machine_state before=state; machine_segments hidden=segments; vm_pit old=pit;
        int denied=cpl>iopl && ((1u<<bit) & (((1u<<width)-1u) << (coordinate&7u)));
        EXPECT(io(coordinate,width,0u)==(denied ? 107u : width==1u ? 18u : 6u));
        EXPECT(!memcmp(&state,&before,sizeof state) && !memcmp(&hidden,&segments,sizeof hidden)
            && !memcmp(&old,&pit,sizeof pit));
        EXPECT(clock_owner.stage==(pl_u32)(!denied && width==1u));
        if (denied) EXPECT(get(16u)==state.rip && get(24u)==13u);
        ++permissions;
    }
    reset(3u,0u); segments.cache[MACHINE_SEGMENT_TR].limit=103u;
    EXPECT(io(0x61u,1u,0u)==107u && !clock_owner.stage);
    reset(3u,0u); segments.cache[MACHINE_SEGMENT_TR].limit=116u;
    EXPECT(io(0x61u,1u,0u)==107u); /* second bitmap byte lies outside TSS */
    reset(3u,0u); put(28672u+102u,4083u,2u); pages[5].kind=VM_MEMORY_DEFERRED;
    EXPECT(io(0x61u,1u,0u)==2u && !clock_owner.stage); /* bitmap word crosses page */
    reset(3u,0u); put(28672u+102u,4083u,2u); put(20480u+8u,0u,8u);
    EXPECT(io(0x61u,1u,0u)==115u && !clock_owner.stage);
    EXPECT(get(16u)==0x401000u && get(24u)==14u); /* supervisor #PF */
    reset(3u,0u); put(28672u+102u,0u,2u); segments.cache[MACHINE_SEGMENT_TR].attributes=0u;
    EXPECT(io(0x61u,1u,0u)==6u && !clock_owner.stage);
    /* The fixed machine wires one UART, no legacy DMA or probe-only chips.
     * Exact absent ranges float high; they must not create another device. */
    const pl_u32 absent_ports[]={0x81u,0x82u,0x83u,0x87u,0x89u,0x8au,0x8bu,0x8fu,
        0x2e8u,0x2e9u,0x2eau,0x2ebu,0x2ecu,0x2edu,0x2eeu,0x2efu,
        0x2f8u,0x2f9u,0x2fau,0x2fbu,0x2fcu,0x2fdu,0x2feu,0x2ffu,
        0x3e8u,0x3e9u,0x3eau,0x3ebu,0x3ecu,0x3edu,0x3eeu,0x3efu,
        0x2eu,0x2fu,0x4eu,0x4fu,0x60u,0x64u,
        0xcf8u,0xcfau,0xcfbu,0xcfcu,0xcfdu,0xcfeu,0xcffu};
    const pl_u32 absent_count=(pl_u32)(sizeof absent_ports/sizeof *absent_ports);
    for(pl_u32 rank=0u;rank<absent_count;++rank)for(pl_u32 cpl=0u;cpl<4u;++cpl)
    for(pl_u32 iopl=0u;iopl<4u;++iopl)for(pl_u32 width=1u;width<=4u;width*=2u)
    for(pl_u32 bit=0u;bit<16u;++bit)for(pl_u32 write=0u;write<2u;++write){
        reset(cpl,iopl);pl_u32 coordinate=absent_ports[rank];
        put(28672u+104u+(coordinate>>3u),1u<<bit,2u);
        const pl_u64 sentinel=0xfeedabcd01234567ull;put(8u,sentinel,8u);
        machine_state before=state;machine_segments hidden=segments;vm_post old=post;
        vm_uart old_uart=uart;vm_pic old_pic=pic;vm_pit old_pit=pit;vm_rtc old_rtc=rtc;
        int denied=cpl>iopl && ((1u<<bit)&(((1u<<width)-1u)<<(coordinate&7u)));
        pl_u32 base=coordinate&~7u;int wide_absent=(base==0x2e8u||base==0x2f8u||base==0x3e8u)&&coordinate+width-1u<=base+7u;
        int wide_pci=(width==4u&&coordinate==0xcf8u)||
            (width>1u&&coordinate==0xcfcu)||(width==2u&&coordinate==0xcfeu);
        machine_result expected=denied ? 107u : width==1u||wide_absent||wide_pci ? 0u : 6u;
        EXPECT(io(coordinate,width|(write ? MACHINE_IO_WRITE : 0u),0xabcdef98u)==expected);
        EXPECT(get(8u)==(!expected && !write ? (1ull<<(width*8u))-1u : sentinel));
        EXPECT(!memcmp(&state,&before,sizeof state) && !memcmp(&segments,&hidden,sizeof hidden)
            && !memcmp(&post,&old,sizeof post) && !clock_owner.stage && !clock_owner.now
            && !memcmp(&uart,&old_uart,sizeof uart) && !memcmp(&pic,&old_pic,sizeof pic)
            && !memcmp(&pit,&old_pit,sizeof pit) && !memcmp(&rtc,&old_rtc,sizeof rtc));
        if(denied)EXPECT(get(16u)==state.rip && get(24u)==13u);
        ++absent_transfers;
    }
    /* The independent fixed ACPI function is granted only with the disk. */
    reset(0u,0u);
    EXPECT(io(VM_ACPI_PM_EVT,2u,0u)==6u);
    acpi_fixed.wired=1u;
    EXPECT(!io(VM_ACPI_PM_EVT,0x104u,0x1234ffffu));
    EXPECT(!io(VM_ACPI_PM_EVT,4u,0u)&&get(8u)==0x12340000u);
    EXPECT(!io(VM_ACPI_PM_EVT,2u,0u)&&get(8u)==0u);
    EXPECT(!io(VM_ACPI_PM_EVT+2u,2u,0u)&&get(8u)==0x1234u);
    EXPECT(!io(VM_ACPI_PM_CNT,0x102u,0xffffu));
    EXPECT(!io(VM_ACPI_PM_CNT,2u,0u)&&get(8u)==1u);
    EXPECT(io(VM_ACPI_PM_CNT,4u,0u)==6u&&io(VM_ACPI_PM_EVT+1u,1u,0u)==6u);
    reset(3u,0u);
    acpi_fixed.wired=1u;
    put(32768u+104u+(VM_ACPI_PM_EVT>>3u)-4096u,1u,2u);
    EXPECT(io(VM_ACPI_PM_EVT,2u,0u)==107u&&get(24u)==13u);

    /* Device absence cannot consume clock/console replies or bypass the TSS,
     * mode, generation or transfer-width frontier. Unknown ports stay red. */
    reset(0u,0u);EXPECT(time_read()==18u);pl_u64 pending=ticket();
    EXPECT(io(0x87u,1u,0u)==6u && ticket()==pending && clock_owner.stage==1u);
    reset(0u,0u);EXPECT(io(0x3f8u,0x101u,65u)==26u);pending=ticket();
    EXPECT(io(0x87u,1u,0u)==6u && ticket()==pending && vm_console_pending(&console_owner));
    reset(3u,0u);put(28672u+102u,4080u,2u);pages[5].kind=VM_MEMORY_DEFERRED;
    EXPECT(io(0x87u,1u,0u)==2u && !clock_owner.stage);
    reset(3u,0u);put(28672u+102u,4080u,2u);put(20480u+8u,0u,8u);
    EXPECT(io(0x87u,1u,0u)==115u && get(16u)==0x401000u && get(24u)==14u);
    reset(0u,0u);put(0u,8u,8u);EXPECT(io(0x87u,1u,0u)==5u);
    reset(0u,0u);state.rflags|=0x100u;EXPECT(io(0x87u,1u,0u)==6u);
    reset(0u,0u);EXPECT(time_read()==18u);pending=ticket();
    EXPECT(io(0x2f9u,1u,0u)==6u && ticket()==pending && clock_owner.stage==1u);
    reset(0u,0u);EXPECT(io(0x3f8u,0x101u,65u)==26u);pending=ticket();
    EXPECT(io(0x2f9u,1u,0u)==6u && ticket()==pending && vm_console_pending(&console_owner));
    reset(3u,0u);put(28672u+102u,4000u,2u);pages[5].kind=VM_MEMORY_DEFERRED;
    EXPECT(io(0x2f9u,1u,0u)==2u && !clock_owner.stage);
    reset(3u,0u);put(28672u+102u,4000u,2u);put(20480u+8u,0u,8u);
    EXPECT(io(0x2f9u,1u,0u)==115u && get(16u)==0x401000u && get(24u)==14u);
    reset(0u,0u);put(0u,8u,8u);EXPECT(io(0x2f9u,1u,0u)==5u);
    reset(0u,0u);state.rflags|=0x100u;EXPECT(io(0x2f9u,1u,0u)==6u);
    reset(0u,0u);
    const pl_u32 unknown_ports[]={0x84u,0x85u,0x86u,0x88u,0x8cu,0x8du,0x8eu,0x97u,
        0x2e7u,0x2f0u,0x2f7u,0x300u,0x3e7u,0x3f0u,
        0x2du,0x30u,0x4du,0x50u,0x5fu,0x62u,0x63u,0x65u,0xcf7u,0xcf9u,0xd00u};
    for(pl_u32 rank=0u;rank<sizeof unknown_ports/sizeof *unknown_ports;++rank)
    for(pl_u32 width=1u;width<=4u;width*=2u)for(pl_u32 write=0u;write<2u;++write)
        EXPECT(io(unknown_ports[rank],width|(write ? MACHINE_IO_WRITE : 0u),0u)==6u);
    reset(0u,0u);EXPECT(!io(0x80u,0x101u,0x52u));
    /* Existing COM1 state and POST output cannot be modified through an
     * absent range. Writes are followed by reads without reopening. */
    EXPECT(!io(0x3ffu,0x101u,0x34u));
    vm_uart retained_uart=uart;vm_pic retained_pic=pic;
    for(pl_u32 rank=0u;rank<absent_count;++rank)for(pl_u32 value=0u;value<256u;++value){
        EXPECT(!io(absent_ports[rank],0x101u,value));
        EXPECT(!io(absent_ports[rank],1u,0u) && get(8u)==255u);
        EXPECT(post.valid && post.byte==0x52u && !clock_owner.stage && !clock_owner.now);
        EXPECT(!memcmp(&uart,&retained_uart,sizeof uart) && !memcmp(&pic,&retained_pic,sizeof pic));
    }
    EXPECT(!io(0x3ffu,1u,0u) && get(8u)==0x34u);
    /* Fintek enter/read/exit and i8042 bounded drain see no chip. No port
     * aliases the wired UART or the 0x61 NMI/PIT register. */
    const pl_u32 sio_bases[]={0x2eu,0x4eu};
    for(pl_u32 i=0u;i<2u;++i){
        pl_u32 base=sio_bases[i];
        EXPECT(!io(base,0x101u,0xaau)&&!io(base,0x101u,0x77u)&&!io(base,0x101u,0x77u));
        EXPECT(!io(base,0x101u,0x23u)&&!io(base+1u,1u,0u)&&get(8u)==255u);
        EXPECT(!io(base,0x101u,0xaau));
    }
    for(pl_u32 n=0u;n<17u;++n){
        EXPECT(!io(0x64u,1u,0u)&&get(8u)==255u);
        EXPECT(!io(0x60u,1u,0u)&&get(8u)==255u);
    }
    EXPECT(!memcmp(&uart,&retained_uart,sizeof uart)&&!memcmp(&pic,&retained_pic,sizeof pic));
    /* The normal Linux IER existence probe must reject all three absent
     * UARTs without causing output, register state or an interrupt. */
    const pl_u32 absent_bases[]={0x2e8u,0x2f8u,0x3e8u};
    for(pl_u32 rank=0u;rank<3u;++rank){
        pl_u32 ier=absent_bases[rank]+1u;
        EXPECT(!io(ier,1u,0u) && get(8u)==255u);
        EXPECT(!io(ier,0x101u,0u) && !io(ier,1u,0u) && (get(8u)&15u)==15u);
        EXPECT(!io(ier,0x101u,15u) && !io(ier,1u,0u) && (get(8u)&15u)==15u);
        EXPECT(!io(ier,0x101u,255u) && !memcmp(&uart,&retained_uart,sizeof uart)
            && !memcmp(&pic,&retained_pic,sizeof pic) && !vm_console_pending(&console_owner));
    }
    reset(0u,0u);
    for (pl_u32 coordinate=0u;coordinate<65536u;coordinate+=127u){
        int absent=0;
        for(pl_u32 rank=0u;rank<absent_count;++rank)absent|=coordinate==absent_ports[rank];
        if(!absent && (coordinate&~7u)!=VM_UART_TTY_BASE)EXPECT(io(coordinate,1u,0u)==6u && !clock_owner.stage);
    }
    for(pl_u32 cpl=0u;cpl<4u;++cpl)for(pl_u32 iopl=0u;iopl<4u;++iopl)
    for(pl_u32 width=1u;width<=4u;width*=2u)for(pl_u32 bit=0u;bit<16u;++bit){
        reset(cpl,iopl);const pl_u32 coordinate=0x3f9u;
        put(28672u+104u+(coordinate>>3u),1u<<bit,2u);
        machine_state before=state;machine_segments hidden=segments;vm_uart old=uart;
        int denied=cpl>iopl && ((1u<<bit)&(((1u<<width)-1u)<<(coordinate&7u)));
        EXPECT(io(coordinate,width,0u)==(denied ? 107u : width==1u ? 0u : 6u));
        EXPECT(!memcmp(&state,&before,sizeof state) && !memcmp(&segments,&hidden,sizeof hidden)
            && !memcmp(&uart,&old,sizeof old) && !clock_owner.stage);
        ++permissions;
    }
    reset(0u,0u);vm_uart old_uart=uart;
    for(pl_u32 byte=0u;byte<256u;++byte){
        machine_state before=state;machine_segments hidden=segments;
        EXPECT(!io(0x80u,0x101u,0xabcdef00u|byte) && post.valid && post.byte==byte);
        EXPECT(!memcmp(&state,&before,sizeof state) && !memcmp(&segments,&hidden,sizeof hidden));
        EXPECT(!clock_owner.now && !clock_owner.stage);
    }
    vm_post old_post=post;
    EXPECT(io(0x80u,1u,0u)==6u && io(0x80u,0x102u,0u)==6u && !memcmp(&post,&old_post,sizeof post));
    reset(3u,0u);put(28672u+104u+(0x80u>>3u),1u,2u);
    EXPECT(io(0x80u,0x101u,1u)==107u && !post.valid && !clock_owner.stage);
    reset(0u,0u);EXPECT(time_read()==18u);EXPECT(io(0x80u,0x101u,1u)==6u && !post.valid);
    reset(0u,0u);old_uart=uart;
    EXPECT(io(0x3f8u,0x101u,65u)==26u && !memcmp(&uart,&old_uart,sizeof uart));
    EXPECT(time_read()==6u && !clock_owner.stage);
    EXPECT(io(0x3f9u,1u,0u)==6u && !memcmp(&uart,&old_uart,sizeof uart));
    EXPECT(get(8u)==65u && get(40u)==(1ull|((pl_u64)MACHINE_CONSOLE_WRITE_REQUEST<<32u)));
    EXPECT(vm_console_reply(&console_owner,9u,0u,&state,ticket(),65u,VM_UART_TTY)==1);
    EXPECT(vm_console_reply(&console_owner,9u,0u,&state,ticket(),65u,VM_UART_TTY)==0);
    EXPECT(!io(0x3f8u,0x101u,65u) && uart.thre_pending && !vm_console_pending(&console_owner));
    reset(0u,0u);control_wired=1;old_uart=uart;
    EXPECT(io(0x2f8u,2u,0u)==6u && io(0x2f8u,0x104u,65u)==6u);
    EXPECT(!io(0x2f9u,0x101u,1u)); // Receive IRQ, on the control line only.
    EXPECT(vm_uart_receive(&control_uart,0u,0xa5u)==1);
    EXPECT(!io(0x2fdu,1u,0u) && (get(8u)&1u) && vm_uart_irq(&control_uart));
    EXPECT(!io(0x2f8u,1u,0u) && get(8u)==0xa5u && !vm_uart_irq(&control_uart));
    EXPECT(!memcmp(&uart,&old_uart,sizeof uart));
    EXPECT(io(0x2f8u,0x101u,65u)==26u);
    const pl_u64 control_ticket=ticket();
    EXPECT(get(40u)==(1ull|((pl_u64)MACHINE_CONSOLE_CONTROL_REQUEST<<32u)));
    EXPECT(io(0x3f8u,0x101u,65u)==6u && ticket()==control_ticket);
    EXPECT(vm_console_reply(&console_owner,9u,0u,&state,control_ticket,65u,VM_UART_TTY)==-1);
    EXPECT(vm_console_reply(&console_owner,9u,0u,&state,control_ticket,65u,VM_UART_CONTROL)==1);
    EXPECT(vm_console_reply(&console_owner,9u,0u,&state,control_ticket,65u,VM_UART_CONTROL)==0);
    EXPECT(!io(0x2f8u,0x101u,65u) && control_uart.thre_pending && !vm_console_pending(&console_owner));
    EXPECT(!memcmp(&uart,&old_uart,sizeof uart));
    EXPECT(io(0x43u,0x101u,0xb6u)==6u && !clock_owner.stage);
    EXPECT(io(0x43u,0x101u,0xb1u)==6u && !clock_owner.stage);
    reset(0u,0u); EXPECT(time_read()==18u); pl_u64 first=ticket();
    EXPECT(get(40u)==((pl_u64)MACHINE_CLOCK_REQUEST<<32u));
    EXPECT(time_read()==18u && ticket()==first && !clock_owner.now);
    EXPECT(vm_clock_reply(&clock_owner,8u,0u,&state,first,100u)==-1);
    EXPECT(vm_clock_reply(&clock_owner,9u,8u,&state,first,100u)==-1);
    ++state.rip; EXPECT(vm_clock_reply(&clock_owner,9u,0u,&state,first,100u)==-1); --state.rip;
    EXPECT(vm_clock_reply(&clock_owner,9u,0u,&state,first+1u,100u)==-1);
    EXPECT(io(0x61u,1u,0u)==6u); reply(100u);
    EXPECT(!vm_clock_reply(&clock_owner,9u,0u,&state,first,100u));
    EXPECT(vm_clock_reply(&clock_owner,9u,0u,&state,first,101u)==-1);
    EXPECT(!time_read() && get(8u)==100u && !clock_owner.stage);
    EXPECT(!vm_clock_reply(&clock_owner,9u,0u,&state,first,100u));
    EXPECT(time_read()==18u && ticket()>first);
    EXPECT(vm_clock_reply(&clock_owner,9u,0u,&state,ticket(),99u)==-1);
    vm_clock_abort(&clock_owner); EXPECT(vm_clock_reply(&clock_owner,9u,0u,&state,ticket(),101u)==-1);
    vm_clock_close(&clock_owner); EXPECT(time_read()==18u && ticket()>first);
    reply(~0ull); EXPECT(!time_read() && get(8u)==~0ull);
    reset(0u,0u); clock_owner.issued=~0ull; EXPECT(time_read()==6u && !clock_owner.stage);
    clock_owner.issued=0u;
    for (pl_u32 cpl=0u;cpl<4u;++cpl) for (pl_u32 tsd=0u;tsd<2u;++tsd) {
        reset(cpl,0u); state.cr4 |= tsd*4u;
        EXPECT(time_read()==(cpl && tsd ? 107u : 18u));
    }
    reset(0u,0u); put(0u,8u,8u); EXPECT(io(0x61u,1u,0u)==5u && time_read()==5u);
    /* Mode0 load pulse, terminal output, gate pause, reload=65536 and latches.
     * Values are derived at PIT clock edges, never per guest instruction. */
    reset(0u,0u); transfer(0u,0x61u,1u,1u); transfer(0u,0x43u,1u,0xb0u);
    transfer(0u,0x42u,1u,4u); transfer(0u,0x42u,1u,0u);
    transfer(839u,0x61u,0u,0u); EXPECT(get(8u)==1u && pit.channel[2].count==4u);
    transfer(4190u,0x61u,0u,0u); EXPECT(get(8u)==1u);
    transfer(4191u,0x61u,0u,0u); EXPECT(get(8u)==33u);
    transfer(4191u,0x42u,1u,0u); transfer(4191u,0x42u,1u,0u);
    transfer(5030u,0x61u,0u,0u); EXPECT(get(8u)==1u && pit.channel[2].count==65536u);
    transfer(5030u,0x61u,1u,0u); transfer(100000000u,0x42u,0u,0u); EXPECT(!get(8u));
    transfer(100000000u,0x42u,0u,0u); EXPECT(!get(8u));
    transfer(100000000u,0x61u,1u,1u);
    transfer(100000000u,0x43u,1u,0xc8u); /* latch both status and count2 */
    transfer(101000000u,0x42u,0u,0u); EXPECT(get(8u)==0x30u);
    transfer(102000000u,0x42u,0u,0u); EXPECT(!get(8u));
    transfer(103000000u,0x42u,0u,0u); EXPECT(!get(8u));
    /* Intel 8254 mode 4: one load CLK, N clocks to low, one clock
     * to rise. Both exact and coarse sampling must expose that edge. */
    for(pl_u32 divisor=1u;divisor<=32u;++divisor)for(pl_u32 coarse=0;coarse<2u;++coarse){
        reset(0u,0u);transfer(0u,0x43u,1u,0x38u);
        EXPECT(pit.irq_level==1u);
        pic.chip[0].request=0u; // Ignore the control-word edge; test the count.
        transfer(0u,0x40u,1u,divisor);transfer(0u,0x40u,1u,0u);
        const pl_u64 low=((1u+divisor)*1000000000ull+VM_PIT_FREQUENCY-1u)/VM_PIT_FREQUENCY;
        const pl_u64 high=((2u+divisor)*1000000000ull+VM_PIT_FREQUENCY-1u)/VM_PIT_FREQUENCY;
        pl_u64 deadline=0u;
        EXPECT(vm_pit_next_irq(&pit,&deadline)&&deadline==high);
        EXPECT(!vm_pit_advance(&pit,low-1u,&pic)&&pit.irq_level==1u&&!(pic.chip[0].request&1u));
        if(!coarse)EXPECT(!vm_pit_advance(&pit,low,&pic)&&!pit.irq_level&&!(pic.chip[0].request&1u));
        EXPECT(!vm_pit_advance(&pit,high,&pic)&&pit.irq_level==1u&&(pic.chip[0].request&1u));
        pic.chip[0].request=0u;
        EXPECT(!vm_pit_advance(&pit,high+1000000000u,&pic)&&!(pic.chip[0].request&1u));
        EXPECT(!vm_pit_next_irq(&pit,&deadline));
    }
    reset(0u,0u);transfer(0u,0x43u,1u,0x38u);
    transfer(0u,0x40u,1u,4u);transfer(0u,0x40u,1u,0u);
    transfer(1677u,0x40u,1u,8u); // A partial update does not stop an old strobe.
    pic.chip[0].request=0u;
    EXPECT(!vm_pit_advance(&pit,5030u,&pic)&&(pic.chip[0].request&1u));
    EXPECT(!vm_pit_accepts(0x43u,1u,0x39u)&&!vm_pit_accepts(0x43u,1u,0xb8u));

    reset(0u,0u);
    EXPECT(!io(0xa1u,0x101u,0xffffffffu) && !clock_owner.stage);
    EXPECT(!io(0xa1u,1u,0u) && get(8u)==255u && !clock_owner.stage);
    for (pl_u32 cpl=0u;cpl<4u;++cpl) for (pl_u32 iopl=0u;iopl<4u;++iopl)
    for (pl_u32 width=1u;width<=4u;width*=2u) for (pl_u32 bit=0u;bit<16u;++bit)
    for (pl_u32 index=0u;index<6u;++index) {
        const pl_u32 coordinates[]={0x20u,0x21u,0xa0u,0xa1u,0x4d0u,0x4d1u};
        reset(cpl,iopl); pl_u32 coordinate=coordinates[index];
        put(28672u+104u+(coordinate>>3u),1u<<bit,2u);
        machine_state before=state; vm_pic hidden=pic;
        int denied=cpl>iopl && ((1u<<bit) & (((1u<<width)-1u) << (coordinate&7u)));
        EXPECT(io(coordinate,width|MACHINE_IO_WRITE,255u)==(denied ? 107u : width==1u ? 0u : 6u));
        EXPECT(!memcmp(&state,&before,sizeof state) && !clock_owner.stage);
        if (denied || width!=1u) EXPECT(!memcmp(&pic,&hidden,sizeof pic));
        ++permissions;
    }
    reset(0u,0u); EXPECT(time_read()==18u); vm_pic hidden=pic;
    EXPECT(io(0xa1u,0x101u,255u)==6u && !memcmp(&hidden,&pic,sizeof pic));
    EXPECT(clock_owner.stage==1u); /* unrelated PIC access cannot steal a ticket */
    reset(0u,0u); put(0u,8u,8u); hidden=pic;
    EXPECT(io(0xa1u,0x101u,255u)==5u && !memcmp(&hidden,&pic,sizeof pic));
    reset(0u,0u); state.rflags|=0x100u; hidden=pic;
    EXPECT(io(0xa1u,0x101u,255u)==6u && !memcmp(&hidden,&pic,sizeof pic));
    reset(0u,0u); EXPECT(!io(0x70u,0x101u,0u) && !clock_owner.stage);
    EXPECT(io(0x71u,1u,0u)==6u && !clock_owner.stage); /* no implicit host UTC */
    reset(0u,0u); EXPECT(!vm_rtc_seed(&rtc,0u));
    EXPECT(!io(0x70u,0x101u,0u)); transfer(1000000000u,0x71u,0u,0u);
    EXPECT(get(8u)==1u && !clock_owner.stage);
    EXPECT(!io(0x70u,0x101u,12u)); transfer(1000000000u,0x71u,0u,0u);
    EXPECT(get(8u)==0x50u); transfer(1000000000u,0x71u,0u,0u); EXPECT(!get(8u));
    for (pl_u32 cpl=0u;cpl<4u;++cpl) for (pl_u32 iopl=0u;iopl<4u;++iopl)
    for (pl_u32 width=1u;width<=4u;width*=2u) for (pl_u32 bit=0u;bit<16u;++bit)
    for (pl_u32 coordinate=0x70u;coordinate<=0x71u;++coordinate) {
        reset(cpl,iopl); EXPECT(!vm_rtc_seed(&rtc,0u));
        put(28672u+104u+(coordinate>>3u),1u<<bit,2u);
        machine_state before=state; vm_rtc hidden_rtc=rtc;
        int denied=cpl>iopl && ((1u<<bit) & (((1u<<width)-1u) << (coordinate&7u)));
        EXPECT(io(coordinate,width,0u)==(denied ? 107u : width!=1u ? 6u : coordinate==0x70u ? 0u : 18u));
        EXPECT(!memcmp(&state,&before,sizeof state));
        if (denied || width!=1u || coordinate==0x71u) EXPECT(!memcmp(&rtc,&hidden_rtc,sizeof rtc));
        ++permissions;
    }
    reset(3u,0u);vm_io_admission admission={0};pl_u32 map_at=28672u+104u+(0x2e8u>>3u);
    put(map_at,0u,2u);EXPECT(!vm_io_check(&admission,&memory,0u,&state,&segments,0x2e8u,4u)&&admission.valid);
    put(map_at,0xffffu,2u); // A later memory effect cannot redo the earlier permission decision.
    EXPECT(!vm_io_checked_transfer(&admission,&memory,0u,&state,&segments,&clock_owner,&pit,&pic,&rtc,&uart,control_wired?&control_uart:NULL,&console_owner,&post,&acpi_fixed,0x2e8u,4u,0u));
    EXPECT(get(8u)==0xffffffffu&&admission.valid);
    EXPECT(io(0x2e8u,4u,0u)==107u); // Independent scalar transfer still checks current rights.
    EXPECT(vm_io_checked_transfer(&admission,&memory,0u,&state,&segments,&clock_owner,&pit,&pic,&rtc,&uart,control_wired?&control_uart:NULL,&console_owner,&post,&acpi_fixed,0x2e9u,4u,0u)==6u);
    state.rip++;EXPECT(vm_io_checked_transfer(&admission,&memory,0u,&state,&segments,&clock_owner,&pit,&pic,&rtc,&uart,control_wired?&control_uart:NULL,&console_owner,&post,&acpi_fixed,0x2e8u,4u,0u)==6u);
    if (!failures) printf("C IO/clock/PIT/PIC: %u permission cases, %u absent-device transfers, scoped admission and event/fault/edge checks green (not Linux boot)\n",permissions,absent_transfers);
    return failures ? 1 : 0;
}
