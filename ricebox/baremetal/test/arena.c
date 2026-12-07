#include <assert.h>
#include "platform.h"

int main(void) {
    uint8_t bytes[1024], *p = NULL;
    struct arena a = {bytes,sizeof bytes};
    assert(slice(a,sizeof bytes,0,&p) == OK && p == bytes+sizeof bytes);
    assert(slice(a,sizeof bytes,1,&p) == RANGE && p == bytes+sizeof bytes);
    assert(slice(a,SIZE_MAX,2,&p) == RANGE);
    assert(slice(a,1,SIZE_MAX,&p) == RANGE);
    assert(slice(a,512,512,&p) == OK && p == bytes+512);
    assert(storage_write() == READ_ONLY);
}
