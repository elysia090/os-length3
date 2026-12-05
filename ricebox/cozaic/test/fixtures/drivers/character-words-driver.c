#include <stdio.h>

int bundle_control(int), classic_delimiter(int);
int regexp_form_feed(void), regexp_vertical_tab(void), escaped_question(void);
int escaped_signed(void), escaped_shift(void), escaped_array(void), character_profile(void);
unsigned escaped_promotion(void);
extern const int record_escape, record_end_record, record_end_file;

int main(int argc, char **argv) {
    (void)argv;
    if (bundle_control('b')!=8 || bundle_control('f')!=12 || bundle_control('q')!='q' ||
        bundle_control('n')!=10 || bundle_control('t')!=9 || bundle_control('r')!=13) return 1;
    if (regexp_form_feed()!=12 || regexp_vertical_tab()!=11 ||
        classic_delimiter('\\')!=1 || classic_delimiter('a')!=0 || escaped_question()!=1) return 2;
    if (escaped_signed()!=1 || escaped_shift()!=-32 || escaped_promotion()!=1 ||
        escaped_array()!=11 || character_profile()!=32) return 3;
    if (record_escape!=(argc==1?-1:127) || record_end_record!=1 || record_end_file!=2) return 4;
    printf("record escape: %d\n",record_escape);
    return 0;
}
