/* GNU ld recognizes the AMD64 TLS instruction sequences during relaxation.
 * The prefixes on the global-dynamic pair reserve the required footprint. */
static void tls_address(Build *x,Buf *b,U32 symbol){
    data[symbol].used=1;
    if(tls_model==COZAIC_TLS_INITIAL_EXEC){
        op3(b,0x48,0x8b,0x15);
        emit_ref(b,symbol,REL_GOTTPOFF);
        op4(b,0x64,0x48,0x03,0x14);put(b,0x25);le32(b,0);
    }else if(tls_model==COZAIC_TLS_LOCAL_EXEC){
        op4(b,0x64,0x48,0x8b,0x14);put(b,0x25);le32(b,0);
        op3(b,0x48,0x81,0xc2);
        emit_ref(b,symbol,REL_TPOFF32);
    }else{
        const U32 pad=x->sp&1u;
        call_stack(x,b,pad,1);
        if(tls_model==COZAIC_TLS_GLOBAL_DYNAMIC){
            op4(b,0x66,0x48,0x8d,0x3d);
            emit_ref(b,symbol,REL_TLSGD);
            op4(b,0x66,0x66,0x48,0xe8);
        }else{
            op3(b,0x48,0x8d,0x3d);
            emit_ref(b,symbol,REL_TLSLD);
            put(b,0xe8);
        }
        emit_ref(b,0,REF_TLS_RESOLVER);
        tls_resolver_emitted=1;
        if(tls_model==COZAIC_TLS_LOCAL_DYNAMIC){
            /* Match the accumulator form used in the TLSLD relaxation. */
            op2(b,0x48,0x05);
            emit_ref(b,symbol,REL_DTPOFF32);
        }
        call_stack(x,b,pad,0);
        op3(b,0x48,0x89,0xc2);
    }
}
