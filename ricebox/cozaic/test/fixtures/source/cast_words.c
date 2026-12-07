#include "local/cast_words.h"

int cast_order(u32 an, u32 bn) {return (int)an - (int)bn;}
int cast_printed(int printed, u32 len) {printed |= (int)(len & 1); return printed;}
int cast_negative(u32 x) {return (int)x < 0;}
int cast_unsigned_cmp(int x) {return (u32)x < 10;}
u32 cast_logshift(int x) {return ((u32)x) >> 3;}
int cast_arshift(u32 x) {return ((int)x) >> 3;}
int cast_constant(void) {return (int)4294967295u;}
int cast_unary(u32 x) {return (int)~x;}
int cast_nested(int x) {return (int)(unsigned int)(int)x;}

int cast_touch=9;
int cast_global(void) {return (int)cast_touch;}
int cast_once(void) {return (int)cast_touch++;}
int cast_short(u32 x) {return (int)(x && ++cast_touch);}
int cast_parenthesized(int x) {(x)=7; ++(x); (x)++; return x;}
int cast_slot(u32 i) {int v[4]; v[2]=23; return (int)v[(int)i];}

typedef struct {int low; u32 high;} CastPair;
int cast_member(int low, u32 high) {return (int)((CastPair){low,high}).high;}
int cast_config(u32 len) {return (int)(len & CAST_MASK);}
