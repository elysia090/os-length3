#include "local/character_words.h"

int bundle_control(int c) {
    if (c == 'n') c = '\n';
    else if (c == 't') c = '\t';
    else if (c == 'r') c = '\r';
    else if (c == 'b') c = '\b';
    else if (c == 'f') c = '\f';
    return c;
}

int regexp_form_feed(void) {return '\f';}
int regexp_vertical_tab(void) {return '\v';}
int classic_delimiter(int c) {return c == '\\' || c == '[' || c == '(' || c == '?';}
int escaped_question(void) {return '\?' == '?';}
int escaped_signed(void) {return '\xff' < 0 && '\200' == -128;}
int escaped_shift(void) {return '\x80' >> 2;}
unsigned escaped_promotion(void) {return '\377' + 2u;}
int escaped_array(void) {int a['\004']; a['\003']=11; return a[3];}

#if '\xff' < 0 && L'\xff' == 255
#define CHARACTER_PROFILE 32
#else
#define CHARACTER_PROFILE 0
#endif
int character_profile(void) {return CHARACTER_PROFILE;}
