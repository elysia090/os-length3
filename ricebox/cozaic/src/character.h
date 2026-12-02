#ifndef COZAIC_CHARACTER_H
#define COZAIC_CHARACTER_H
#include <stdint.h>

/* Shared raw spelling decoder, not a parser or preprocessing-token lexer.
 * The caller chooses the code-unit bound, raw ASCII range and diagnostic. */
_Static_assert(INT8_MIN==-128&&INT8_MAX==127&&UINT8_MAX==255,
               "character values require an exact signed-byte view");
typedef union {uint8_t bits;int8_t signed_value;} CharByte;
enum CharError {
    CHAR_OK,CHAR_NO_UNIT,CHAR_EMPTY,CHAR_NO_ESCAPE,CHAR_BAD_ESCAPE,
    CHAR_NO_HEX_DIGIT,CHAR_UNIT_OVERFLOW,CHAR_RAW_RANGE,CHAR_NO_CLOSE,CHAR_BAD_CLOSE
};
typedef struct {uint32_t cursor,unit;enum CharError error;} CharLiteral;
static inline CharLiteral char_error(enum CharError error,uint32_t at){
    return (CharLiteral){.cursor=at,.error=error};
}
static inline uint32_t char_hex(uint32_t c){
    const uint32_t d=c-'0',h=(c|32u)-'a';
    return d<=9?d:h<=5?h+10:16;
}
/* A simple escape never denotes NUL. Numeric escapes belong to the
 * spelling reader, not this shared execution-byte map. */
static inline uint32_t simple_char_escape(uint32_t c){
    switch(c){
    case '\'':case '"':case '?':case '\\':return c;
    case 'a':return 7;
    case 'b':return 8;
    case 'f':return 12;
    case 'n':return 10;
    case 'r':return 13;
    case 't':return 9;
    case 'v':return 11;
    default:return 0;
    }
}
/* a is one past the opening quote. max is 2^w-1 for w=8 or w=32. A
 * numeric loop retains its first non-digit for the closing-quote check. */
static inline CharLiteral read_char_literal(const unsigned char *p,uint32_t a,uint32_t end,
                                            uint32_t max,uint32_t raw_min,uint32_t raw_max){
    if(a==end)return char_error(CHAR_NO_UNIT,a);
    uint32_t unit=p[a++],close;
    if(unit=='\'')return char_error(CHAR_EMPTY,a-1);
    if(unit=='\\'){
        if(a==end)return char_error(CHAR_NO_ESCAPE,a);
        const uint32_t esc=p[a++];
        unit=simple_char_escape(esc);
        if(esc=='x'){
            const uint32_t first=a;
            for(;a<end;++a){
                close=p[a];
                const uint32_t d=char_hex(close);
                if(d>=16){
                    if(a==first)return char_error(CHAR_NO_HEX_DIGIT,a);
                    goto finish;
                }
                if(unit>(max>>4))return char_error(CHAR_UNIT_OVERFLOW,a);
                unit=(unit<<4)|d;
            }
            return char_error(a==first?CHAR_NO_HEX_DIGIT:CHAR_NO_CLOSE,a);
        }else if(!unit){
            unit=esc-'0';
            if(unit>=8)return char_error(CHAR_BAD_ESCAPE,a-2);
            for(uint32_t n=1;n<3&&a<end;++n){
                close=p[a];
                const uint32_t d=close-'0';
                if(d>=8)goto finish;
                if(unit>(max>>3))return char_error(CHAR_UNIT_OVERFLOW,a);
                unit=(unit<<3)|d;
                ++a;
            }
        }
    }else if(unit<raw_min||unit>raw_max||unit=='\n'||unit=='\r'){
        return (CharLiteral){a-1,unit,CHAR_RAW_RANGE};
    }
    if(a==end)return char_error(CHAR_NO_CLOSE,a);
    close=p[a];
finish:
    return close=='\''?(CharLiteral){a+1,unit,CHAR_OK}:char_error(CHAR_BAD_CLOSE,a);
}
#endif
