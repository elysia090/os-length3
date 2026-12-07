#include "local/stringify.h"
const char *const labels[] = {
    LABEL_AS_WRITTEN(LABEL_NUMBER),
    LABEL_EXPANDED(LABEL_NUMBER),
    LABEL_AS_WRITTEN(alpha/**/+=  beta),
    LABEL_AS_WRITTEN("a\\b\"" '\n'),
    LABEL_ARGS(1 , 2, (3, 4)),
    LABEL_TAIL(7,/* empty pack */),
    LABEL_NEST(quoted),
    LABEL_FORWARD(through),
    LABEL_DIGRAPH(),
};
