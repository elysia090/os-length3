int prototype(struct PrototypeTag { int field; } *);
struct PrototypeTag { long field; };

enum { MARK = 3 };

static int modern(enum { MARK = 5 } value, struct LocalTag { int field; } *ptr)
{
    struct LocalTag local = {MARK + value};
    return ptr ? ptr->field : local.field;
}

struct LocalTag { long field; };

static int legacy(value)
    enum { MARK = 7 } value;
{
    return MARK + value;
}

int legacy_tag(ptr)
    struct LegacyTag { int field; } *ptr;
{
    struct LegacyTag local = {7};
    return ptr ? ptr->field : local.field;
}

struct LegacyTag { long field; };

int main(void)
{
    return sizeof(struct PrototypeTag) != sizeof(long) ||
           sizeof(struct LocalTag) != sizeof(long) ||
           sizeof(struct LegacyTag) != sizeof(long) ||
           MARK != 3 || modern(1, 0) != 6 || legacy(2) != 9;
}
