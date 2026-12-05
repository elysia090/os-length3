const int token_byte = '\xff';
const unsigned token_mask = 0xffffffff;
enum { TOKEN_NEG = '\xff', TOKEN_ZERO, TOKEN_ONE = -4294967295u };

int main(void) {
    int a[03u];
    a[2]=TOKEN_ONE;
    if(a[2]!=1 || TOKEN_NEG!=-1 || TOKEN_ZERO || token_byte!=-1 || token_mask!=4294967295u)
        return 1;
    /* Pair equal 32-bit payloads with different types in expression lowering. */
    return ('\x80' >> 2)!=-32 || (0xffffff80 >> 2)!=1073741792u ||
           '\xff'/2!=0 || 037777777777/2!=2147483647u;
}
