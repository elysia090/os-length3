int main(void) { volatile unsigned v = 0x1234u; return (v >> 4) == 0x123u ? 37 : 99; }
