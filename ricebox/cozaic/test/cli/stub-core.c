/* A deliberately tiny fake API used only by cli.test.py; not shipped in CLI. */
#include <string.h>
#include "../../src/compile-scratch.h"

/* The real compiler normally owns the scratch shared with preprocessing. */
CompileScratch cozaic_scratch;
static unsigned char in[COZAIC_INPUT_CAP],out[128];
static unsigned at;
static const char *err;
unsigned char *compiler_input(void){return in;}
const unsigned char *compiler_output(void){return out;}
const char *compiler_error(void){return err;}
unsigned compiler_error_at(void){return at;}
unsigned compiler_set_tls_model(unsigned model){return model<=COZAIC_TLS_LOCAL_EXEC;}
unsigned compiler_run_hosted(unsigned n){return compiler_run(n);}
unsigned compiler_run(unsigned n){
    err=0;at=0;
    for(unsigned i=0;i+4<=n;i++){
        if(memcmp(in+i,"FAIL",4)==0){err="stub rejected token";at=i;return 0;}
    }
    if(n>=7&&memcmp(in,"EOFDIAG",7)==0){err="unterminated form";at=n;return 0;}
    if(n>=5&&memcmp(in,"LARGE",5)==0)return COZAIC_OUTPUT_CAP+1;
    if(n>=3&&memcmp(in,"LIE",3)==0){out[0]=0;return sizeof out;}
    memset(out,0,sizeof out);
    out[0]=0x7f;out[1]='E';out[2]='L';out[3]='F';out[4]=2;out[5]=1;out[6]=1;
    out[16]=1;out[18]=62;out[20]=1;out[40]=64;out[52]=64;out[58]=64;out[60]=1;
    return sizeof out;
}
