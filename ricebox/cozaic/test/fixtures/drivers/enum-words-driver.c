int dfa_is_fwd(int), dfa_boundaries(void), default_open_flags(void);
int enum_signed(void), enum_atoms(void), enum_parameter(int), enum_shadow(void), enum_array(void), enum_separate_tag(void);
extern const int enum_noent;
int main(void) {
    if (dfa_is_fwd(1)!=1 || dfa_is_fwd(0)!=0 || dfa_boundaries()!=3 ||
        default_open_flags()!=526336 || enum_noent!=2) return 1;
    if (enum_signed()!=1 || enum_atoms()!=14 || enum_parameter(5)!=6 || enum_shadow()!=19 ||
        enum_array()!=17 || enum_separate_tag()!=11) return 2;
    return 0;
}
