extern int gcc_counter;
extern const unsigned gcc_key;
extern unsigned coz_shared;
extern const int coz_readonly;
unsigned cozaic_touch(int delta){
    gcc_counter += delta;
    coz_shared += gcc_key % 7u;
    return gcc_key ^ coz_shared;
}
int cozaic_read(void) { return gcc_counter + coz_readonly; }
int cozaic_local_shadow(void) { int gcc_counter=91; return gcc_counter++; }
