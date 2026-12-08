/* Split-ring output, retained leases and guest-visible effects.
 * Test the public operations, not the implementation's private scratch. */
#include <vm/block.h>
#include <vm/network.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { DESC=0x1000, AVAIL=0x2000, USED=0x3000, DATA=0x4000, STATUS=0x4380 };
#define CHECK(expr) do { if(!(expr)){fprintf(stderr,"virtqueue:%d: %s\n",__LINE__,#expr);exit(1);} } while(0)
static _Alignas(8) pl_u8 arena[5u*4096u];
static vm_memory_page pages[4];
static vm_memory_branch branches[3];
static vm_memory memory;

static void put(pl_u32 addr,pl_u64 value,pl_u32 bytes)
{ for(pl_u32 i=0;i<bytes;++i)arena[addr+i]=(pl_u8)(value>>(8u*i)); }
static pl_u32 get(pl_u32 addr,pl_u32 bytes)
{
    pl_u32 value=0;
    for(pl_u32 i=0;i<bytes;++i)value|=(pl_u32)arena[addr+i]<<(8u*i);
    return value;
}
static void reset_memory(void)
{
    memset(arena,0,sizeof arena);
    put(0u,9u,8u);
    for(pl_u32 i=0;i<4u;++i){
        pl_u32 at=4096u*(i+1u);
        pages[i]=(vm_memory_page){.address=at,.offset=at,.rights=3u,.kind=VM_MEMORY_RAM};
    }
    CHECK(!vm_memory_open(&memory,arena,sizeof arena,4096u,pages,4u,4u,branches,9u));
}
static void reg(vm_virtio *dev,pl_u32 at,pl_u64 value)
{ CHECK(!vm_virtio_register(dev,at,4u,2u,2u,&value)); }
static void enable(vm_virtio *dev,pl_u32 rank)
{
    reg(dev,0x24u,1u);reg(dev,0x20u,1u);reg(dev,0x70u,15u);
    reg(dev,0x30u,rank);reg(dev,0x38u,VM_VIRTIO_QUEUE_SIZE);
    reg(dev,0x80u,DESC);reg(dev,0x90u,AVAIL);reg(dev,0xa0u,USED);reg(dev,0x44u,1u);
}
static void descriptor(pl_u32 rank,pl_u32 address,pl_u32 size,pl_u32 flags,pl_u32 next)
{
    pl_u32 at=DESC+16u*rank;
    put(at,address,8u);put(at+8u,size,4u);put(at+12u,flags,2u);put(at+14u,next,2u);
}
static void submit(vm_virtio *dev,pl_u32 rank,pl_u32 head)
{
    pl_u32 n=get(AVAIL+2u,2u);
    put(AVAIL+4u+2u*(n%VM_VIRTIO_QUEUE_SIZE),head,2u);put(AVAIL+2u,n+1u,2u);
    reg(dev,0x50u,rank);
}
static vm_resource_grant grant(pl_u32 kind,pl_u32 extent)
{
    return (vm_resource_grant){.address={.authority={1u,0u},.workspace={2u,0u},.resource=3u,
        .generation=9u,.revision=1u},.extent=extent,.maximum_bytes=extent,.rights=3u,.kind=kind};
}
static void public_result(void)
{
    _Static_assert(sizeof(vm_virtqueue_buffer)==16u&&offsetof(vm_virtqueue_chain,count)==4096u
                   &&sizeof(vm_virtqueue_chain)==4144u,"split-ring observation layout");
    reset_memory();
    vm_virtio dev;
    CHECK(!vm_virtio_open(&dev,0x8000u,1u,1u,1ull<<32u,NULL,0u));
    enable(&dev,0u);
    const pl_u32 lengths[]={1u,3u,VM_VIRTIO_QUEUE_SIZE};
    for(pl_u32 n=0;n<sizeof lengths/sizeof *lengths;++n){
        pl_u32 count=lengths[n];
        vm_virtqueue_chain expected={.count=count,.total=count,.head=0u,.interrupt=1u,
            .epoch=dev.epoch,.queue_epoch=dev.queues[0].epoch,.used_entry=USED+4u+8u*n,.used_index=USED+2u};
        for(pl_u32 i=0;i<count;++i){
            descriptor(i,DATA+i,1u,2u+(i+1u<count),i+1u);
            expected.buffers[i]=(vm_virtqueue_buffer){DATA+i,1u,1u};
        }
        submit(&dev,0u,0u);
        vm_virtqueue_chain result;memset(&result,0xa5,sizeof result);
        CHECK(!vm_virtqueue_peek(&dev,0u,&memory,0u,1u,VM_DMA_MAX_BYTES,&result));
        CHECK(!memcmp(&expected,&result,sizeof result));
        CHECK(get(USED+2u,2u)==n);
        CHECK(!vm_virtqueue_finish(&dev,0u,&memory,0u,&result,count));
        CHECK(get(USED+2u,2u)==n+1u&&get(USED+8u+8u*n,4u)==count);
    }
    /* Fail on the last descriptor or the final destination preflight. Neither
     * can expose a partial chain or advance the guest's queue. */
    descriptor(0u,DATA,1u,3u,1u);descriptor(1u,DATA+1u,1u,2u,0u);
    submit(&dev,0u,0u);
    vm_virtqueue_chain before,out;memset(&before,0x6d,sizeof before);out=before;
    CHECK(vm_virtqueue_peek(&dev,0u,&memory,0u,1u,1u,&out)==MACHINE_RESULT_ENTRY_MAP);
    CHECK(!memcmp(&out,&before,sizeof out));
    pl_u64 old_used=dev.queues[0].used;dev.queues[0].used=0x7000u;
    CHECK(vm_virtqueue_peek(&dev,0u,&memory,0u,1u,2u,&out)==MACHINE_RESULT_BARRIER);
    CHECK(!memcmp(&out,&before,sizeof out)&&get(USED+2u,2u)==3u);
    dev.queues[0].used=old_used;
}
static void network_lease(void)
{
    reset_memory();
    vm_network net;
    const pl_u8 mac[6]={2u,0u,0u,0u,0u,1u};
    CHECK(!vm_network_open(&net,0x8000u,mac));
    vm_resource_grant g=grant(VM_RESOURCE_NETWORK,VM_NETWORK_FRAME_BYTES);
    CHECK(!vm_network_bind(&net,&g));enable(&net.device,1u);
    const pl_u32 counts[]={VM_VIRTIO_QUEUE_SIZE,1u,3u};
    const machine_result wait=machine_result_make(MACHINE_RESULT_BARRIER,MACHINE_BARRIER_NETWORK);
    for(pl_u32 n=0;n<sizeof counts/sizeof *counts;++n){
        /* A zero-length fragment is real: retain its address, not its old tail. */
        pl_u32 count=counts[n];
        for(pl_u32 i=0;i<count;++i)descriptor(i,DATA+i,i?0u:26u,(i+1u<count),i+1u);
        submit(&net.device,1u,0u);
        vm_virtqueue_chain expected;
        CHECK(!vm_virtqueue_peek(&net.device,1u,&memory,0u,0u,VM_DMA_MAX_BYTES,&expected));
        CHECK(vm_network_poll(&net,&memory,0u)==wait);
        CHECK(!memcmp(&net.tx_chain,&expected,sizeof expected)&&net.transmit_bytes==14u);
        memset(arena+DESC,0,4096u); /* Producer may change its table after acceptance. */
        CHECK(vm_network_poll(&net,&memory,0u)==wait&&get(USED+2u,2u)==n);
        vm_resource_ticket ticket=net.tx_ticket,other=ticket;++other.address.revision;
        CHECK(vm_network_transmitted(&net,&other)==VM_RESOURCE_ERROR_STALE);
        CHECK(!vm_network_transmitted(&net,&ticket));
        CHECK(!vm_network_poll(&net,&memory,0u));
        CHECK(get(USED+2u,2u)==n+1u&&get(USED+8u+8u*n,4u)==0u);
        CHECK(vm_network_transmitted(&net,&ticket)==VM_RESOURCE_DUPLICATE);
    }
}
static void network_receive(void)
{
    reset_memory();
    vm_network net;
    const pl_u8 mac[6]={2u,0u,0u,0u,0u,1u};
    CHECK(!vm_network_open(&net,0x8000u,mac));
    vm_resource_grant g=grant(VM_RESOURCE_NETWORK,VM_NETWORK_FRAME_BYTES);
    CHECK(!vm_network_bind(&net,&g));enable(&net.device,0u);
    const pl_u8 frame[14]={0x20u,0x21u,0x22u,0x23u,0x24u,0x25u,0x26u,
                           0x27u,0x28u,0x29u,0x2au,0x2bu,0x2cu,0x2du};
    descriptor(0u,DATA,12u,3u,1u);descriptor(1u,DATA+64u,14u,2u,0u);
    memset(arena+DATA,0xee,128u);
    submit(&net.device,0u,0u);
    CHECK(!vm_network_receive(&net,&g.address,1u,frame,sizeof frame));
    CHECK(!vm_network_poll(&net,&memory,0u));
    const pl_u8 header[12]={0u,0u,0u,0u,0u,0u,0u,0u,0u,0u,1u,0u};
    CHECK(!memcmp(arena+DATA,header,sizeof header)&&!memcmp(arena+DATA+64u,frame,sizeof frame));
    CHECK(arena[DATA+12u]==0xeeu&&arena[DATA+78u]==0xeeu);
    CHECK(get(USED+2u,2u)==1u&&get(USED+8u,4u)==26u&&!net.receive_pending);
    CHECK(vm_network_receive(&net,&g.address,1u,frame,sizeof frame)==VM_RESOURCE_DUPLICATE);
}
static void block_lease(void)
{
    reset_memory();
    vm_block disk;
    CHECK(!vm_block_open(&disk,0x8000u,VM_BLOCK_BYTES));
    vm_resource_grant g=grant(VM_RESOURCE_OBJECT,VM_BLOCK_BYTES);
    CHECK(!vm_block_bind(&disk,&g));enable(&disk.device,0u);
    const machine_result wait=machine_result_make(MACHINE_RESULT_BARRIER,MACHINE_BARRIER_BLOCK);
    pl_u8 payload[512];memset(payload,0xbe,sizeof payload);
    descriptor(0u,DATA,16u,1u,1u);descriptor(1u,DATA+0x100u,512u,3u,2u);descriptor(2u,STATUS,1u,2u,0u);
    arena[STATUS]=0xfeu;submit(&disk.device,0u,0u);
    vm_virtqueue_chain expected;
    CHECK(!vm_virtqueue_peek(&disk.device,0u,&memory,0u,2u,VM_DMA_MAX_BYTES,&expected));
    CHECK(vm_block_poll(&disk,&memory,0u)==wait);
    CHECK(!memcmp(&disk.chain,&expected,sizeof expected));
    memset(arena+DESC,0,4096u); /* Complete using the accepted snapshot, not a re-read. */
    vm_resource_ticket ticket=disk.ticket,other=ticket;++other.sequence;
    CHECK(vm_block_poll(&disk,&memory,0u)==wait&&get(USED+2u,2u)==0u);
    CHECK(vm_block_complete(&disk,&other,payload,512u,0u)==VM_RESOURCE_ERROR_STALE);
    CHECK(!vm_block_complete(&disk,&ticket,payload,512u,0u));
    CHECK(arena[STATUS]==0xfeu&&arena[DATA+0x100u]==0u&&get(USED+2u,2u)==0u);
    CHECK(!vm_block_poll(&disk,&memory,0u));
    CHECK(!memcmp(arena+DATA+0x100u,payload,512u)&&arena[STATUS]==0u&&get(USED+8u,4u)==513u&&get(USED+2u,2u)==1u);
    CHECK(vm_block_complete(&disk,&ticket,payload,512u,0u)==VM_RESOURCE_DUPLICATE);
}
int main(void)
{
    public_result();network_lease();network_receive();block_lease();
    puts("virtqueue: canonical exports, atomic failures and retained device completions passed");
    return 0;
}
