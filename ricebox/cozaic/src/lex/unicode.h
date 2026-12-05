#ifndef COZAIC_UNICODE_H
#define COZAIC_UNICODE_H
#include <stdint.h>

typedef struct { uint32_t value,width; } Utf8Character;

static inline Utf8Character decode_utf8(const unsigned char *p,uint32_t room){
    if(!room)return (Utf8Character){0};
    const unsigned first=p[0];
    if(first<0x80)return (Utf8Character){first,1};
    if(first<0xc2||first>0xf4)return (Utf8Character){0};
    const uint32_t width=first<0xe0?2u:first<0xf0?3u:4u;
    if(room<width)return (Utf8Character){0};
    uint32_t value=first&(0x7fu>>width);
    for(uint32_t i=1;i<width;i++){
        const unsigned byte=p[i]-0x80u;
        if(byte>=64)return (Utf8Character){0};
        value=(value<<6)|byte;
    }
    if((width==3&&value<0x800)||(width==4&&value<0x10000)||
       value-0xd800u<0x800u||value>0x10ffffu)return (Utf8Character){0};
    return (Utf8Character){value,width};
}

static inline uint32_t utf8_unit(uint32_t code,uint32_t *width){
    if(code<0x80){*width=1;return code;}
    if(code<0x800){*width=2;return (0xc0u|(code>>6))<<8|(0x80u|(code&63u));}
    const uint32_t tail=(0x80u|((code>>6)&63u))<<8|(0x80u|(code&63u));
    if(code<0x10000){*width=3;return (0xe0u|(code>>12))<<16|tail;}
    *width=4;
    return (0xf0u|(code>>18))<<24|(0x80u|((code>>12)&63u))<<16|tail;
}

static inline int universal_character(uint32_t code){
    return (code>=0xa0u||code=='$'||code=='@'||code=='`')&&
           code-0xd800u>=0x800u&&code<=0x10ffffu;
}

/* C17 D.1 and D.2. This path is reached for an extended identifier
 * character after its source encoding has already been decoded. */
static inline int extended_identifier_character(uint32_t code,int initial){
    if(initial&&(code-0x0300u<=0x6fu||code-0x1dc0u<=0x3fu||
                 code-0x20d0u<=0x2fu||code-0xfe20u<=0x0fu))return 0;
    if(code>=0x10000u)return code<=0xefffdu&&(code&0xffffu)<=0xfffdu;
    static const uint16_t admitted[][2]={
        {0x00a8,0x00a8},{0x00aa,0x00aa},{0x00ad,0x00ad},{0x00af,0x00af},
        {0x00b2,0x00b5},{0x00b7,0x00ba},{0x00bc,0x00be},{0x00c0,0x00d6},
        {0x00d8,0x00f6},{0x00f8,0x167f},{0x1681,0x180d},{0x180f,0x1fff},
        {0x200b,0x200d},{0x202a,0x202e},{0x203f,0x2040},{0x2054,0x2054},
        {0x2060,0x206f},{0x2070,0x218f},{0x2460,0x24ff},{0x2776,0x2793},
        {0x2c00,0x2dff},{0x2e80,0x2fff},{0x3004,0x3007},{0x3021,0x302f},
        {0x3031,0x303f},{0x3040,0xd7ff},{0xf900,0xfd3d},{0xfd40,0xfdcf},
        {0xfdf0,0xfe44},{0xfe47,0xfffd},
    };
    for(unsigned i=0;i<sizeof admitted/sizeof *admitted;i++){
        if(code<admitted[i][0])return 0;
        if(code<=admitted[i][1])return 1;
    }
    return 0;
}
#endif
