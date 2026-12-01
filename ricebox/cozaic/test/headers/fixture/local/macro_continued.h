#ifndef LOCAL_MACRO_CONTINUED_H
#define LOCAL_MACRO_CONTINUED_H
#define SCALE(a, \
              b) ((a) + \
                  (b))
#define JOIN(a, b, c) a ## \
                       b ## c
#define FORWARD(x) JOIN(v, x, u)
#define v8u 8u
#endif
