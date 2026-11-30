#include <assert.h>
#include <stdio.h>
extern int gcc_counter;
extern const unsigned gcc_key;
extern unsigned coz_shared;
extern const int coz_readonly;
extern unsigned cozaic_touch(int);
extern int cozaic_read(void);
extern int cozaic_local_shadow(void);
int main(void) {
    assert(gcc_counter==17 && gcc_key==0xdeadbeefu && coz_shared==0x81ffffffu && coz_readonly==-21);
    assert(cozaic_read()==-4);
    const unsigned f=cozaic_touch(-8);
    assert(gcc_counter==9u && coz_shared==(0x81ffffffu + gcc_key%7u) && f==(gcc_key ^ coz_shared));
    gcc_counter=23;
    coz_shared=0x10203;
    assert(cozaic_touch(9)==(gcc_key ^ (0x10203u + gcc_key%7u)));
    assert(gcc_counter==32 && cozaic_read()==11 && coz_shared==(0x10203u+gcc_key%7u));
    assert(cozaic_local_shadow()==91 && gcc_counter==32);
    puts("writable and const scalar data ABI: both directions passed");
}
