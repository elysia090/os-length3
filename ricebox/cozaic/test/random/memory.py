"""Print a random C17 program that reads the same places again and again.

Between two reads the place may change through another pointer, a byte
view, a call or one arm of a branch, or its address may change. A compiler
that takes a register for a copy that it is no longer prints another
checksum. Usage: memory.py SEED
"""
import random
import sys

TYPES = ["signed char", "unsigned char", "short", "unsigned short", "int", "unsigned", "long", "unsigned long"]
PRELUDE = """int printf(const char *, ...);
typedef struct Record {
    signed char sc; unsigned char uc; short ss; unsigned short us; int si; unsigned ui;
    long sl; unsigned long ul; unsigned table[4]; struct Record *link;
} Record;
static Record store[3];
unsigned long total;
int shared = 5;
static int hidden = 9;
static void mix(unsigned long v) { total = (total << 9 | total >> 55) ^ v * 0x9e3779b97f4a7c15u; }
void poke(Record *r, int *p) { r->si ^= 77; r->ul += 3; r->table[r->uc & 3]++; *p += 11; shared--; hidden ^= 6; }
unsigned long peek(const Record *r) { return r->ul + (unsigned long)r->si; }
"""
FIELDS = ["sc", "uc", "ss", "us", "si", "ui", "sl", "ul"]


class Function:
    def __init__(self, r, number):
        self.r, self.number, self.lines = r, number, []
        self.locals = [(f"v{i}", r.choice(TYPES)) for i in range(r.randrange(3, 14))]
        self.pointers = ["a", "b", "c"]

    def place(self):
        r = self.r
        kind = r.randrange(12)
        pointer = r.choice(self.pointers)
        if kind < 5:
            return f"{pointer}->{r.choice(FIELDS)}"
        if kind == 5:
            return f"{pointer}->table[{r.choice(['0', '1', '3', 'i & 3', 'j & 3', f'{self.local()} & 3'])}]"
        if kind == 6:
            return r.choice(["shared", "hidden", "seen", "*p", "*q", "total"])
        if kind == 7:
            return f"((unsigned char *){pointer})[{r.choice(['0', '5', '9', '17', '26', 'i & 31'])}]"
        if kind == 8:
            return f"{pointer}->link->{r.choice(FIELDS)}"
        if kind == 9:
            return r.choice(["flag", "i", "j"])
        return self.local()

    def local(self):
        return self.r.choice(self.locals)[0]

    def value(self, depth=0):
        r = self.r
        kind = r.randrange(9)
        if depth > 2 or kind < 4:
            return self.place()
        if kind == 4:
            return str(r.choice([0, 1, 2, 7, 128, 255, 65535, 1 << 20]))
        if kind == 5:
            return f"({r.choice(TYPES)}){self.place()}"
        if kind == 6:
            return f"({self.condition(depth + 1)} ? {self.value(depth + 1)} : {self.value(depth + 1)})"
        if kind == 7:
            return f"({self.condition(depth + 1)})"
        return f"((unsigned long){self.value(depth + 1)} {r.choice('+-*&|^')} {self.value(depth + 1)})"

    def condition(self, depth=0):
        r = self.r
        kind = r.randrange(5)
        if kind == 0:
            return self.place()
        if kind == 1:
            return f"{self.place()} {r.choice(['==', '!='])} 0"
        if kind == 2 and depth < 2:
            return f"{self.condition(depth + 1)} {r.choice(['&&', '||'])} {self.condition(depth + 1)}"
        return f"{self.place()} {r.choice(['<', '>', '<=', '>=', '==', '!='])} {self.place()}"

    def statement(self, depth):
        r = self.r
        kind = r.randrange(24)
        pad = "    " * depth
        if kind < 7:
            self.lines.append(f"{pad}{self.target()} = {self.value()};")
        elif kind < 10:
            op = r.choice(["+=", "-=", "^=", "&=", "|="])
            self.lines.append(f"{pad}{self.unsigned_target()} {op} (unsigned){self.value()};")
        elif kind == 10:
            self.lines.append(f"{pad}{self.r.choice(['++', '--'])}{self.unsigned_target()};")
        elif kind == 11:
            target = self.unsigned_target()
            self.lines.append(f"{pad}if ({r.choice(['--', '++', ''])}{target}) mix({target}); else mix(1);")
        elif kind == 12:
            self.lines.append(f"{pad}{r.choice(self.pointers)} = {r.choice(['store', 'store + 1', 'store + 2', 'a->link', 'b->link', 'c'])};")
        elif kind == 13:
            self.lines.append(f"{pad}{r.choice('pq')} = {r.choice(['&seen', '&shared', '&a->si', '&b->si', 'q', 'p'])};")
        elif kind == 14:
            self.lines.append(f"{pad}{r.choice(['poke(a, &seen);', 'poke(b, p);', 'mix(peek(c));', 'poke(store, q);'])}")
        elif kind == 20:  # read, change in some other way, read again
            place, name = f"{r.choice(self.pointers)}->{r.choice(FIELDS)}", self.local()
            change = r.choice(["poke(a, p);", "poke(b, q);", "poke(c, &seen);",
                               f"{r.choice(self.pointers)}->{place.split('>')[1]} = {self.value(2)};"])
            self.lines.append(f"{pad}{name} = {place}; {change} mix({name} + {place});")
        elif kind == 21:  # the flags of one arm only
            name = self.r.choice([n for n, t in self.locals if t.startswith("unsigned")] or ["i"])
            self.lines.append(f"{pad}if ({self.condition(2)}) {name} {r.choice(['-=', '&=', '^='])} {self.value(2)};")
            self.lines.append(f"{pad}if ({name}) mix(2); else mix(3);")
        elif kind == 15 and depth < 4:
            self.lines.append(f"{pad}for (unsigned n{depth} = 0; n{depth} < {r.randrange(1, 5)}; n{depth}++) {{")
            self.block(depth + 1)
            if r.random() < 0.4:
                self.lines.append(f"{pad}    if ({self.condition()}) {r.choice(['break', 'continue'])};")
            self.lines.append(pad + "}")
        elif kind in (16, 17) and depth < 4:
            self.lines.append(f"{pad}if ({self.condition()}) {{")
            self.block(depth + 1)
            if r.random() < 0.5:
                self.lines.append(pad + "} else {")
                self.block(depth + 1)
            self.lines.append(pad + "}")
        elif kind == 18 and depth < 3:
            self.lines.append(f"{pad}switch ({self.place()} & 7) {{")
            for case in range(r.randrange(2, 8)):
                self.lines.append(f"{pad}case {case}:")
                self.block(depth + 1, 2)
                if r.random() < 0.7:
                    self.lines.append(f"{pad}    break;")
            self.lines.append(pad + "}")
        else:
            self.lines.append(f"{pad}mix({self.value()});")

    def target(self):
        place = self.place()
        return "seen" if place == "total" else place

    def unsigned_target(self):
        names = [n for n, t in self.locals if t.startswith("unsigned")]
        choices = [f"{self.r.choice(self.pointers)}->{f}" for f in ("uc", "us", "ui", "ul")]
        return self.r.choice(choices + names + ["i", "j"])

    def block(self, depth, most=5):
        for _ in range(self.r.randrange(1, most + 1)):
            self.statement(depth)

    def text(self):
        self.block(1, 24)
        head = [f"static void work{self.number}(Record *a, Record *b, unsigned i, unsigned j) {{",
                "    Record *c = store + 2;", "    int seen = 3, *p = &seen, *q = &shared;",
                "    volatile unsigned flag = 1;"]
        head += [f"    {t} {n} = ({t}){self.r.randrange(1 << 16)};" for n, t in self.locals]
        tail = [f"    mix({n});" for n, _ in self.locals] + ["    mix(seen); mix(i ^ j); mix(*p); mix(*q); mix(flag);", "}"]
        return "\n".join(head + self.lines + tail)


def program(seed):
    r = random.Random(seed)
    functions = [Function(r, i).text() for i in range(6)]
    calls = "\n".join(f"        work{i}(store + round % 3, store + round / 2 % 3, round, round * {r.randrange(9)}u);\n"
                      f'        printf("%lx\\n", total);' for i in range(6))
    return f"""{PRELUDE}
{chr(10).join(functions)}
int main(void) {{
    for (int i = 0; i < 3; i++) store[i].link = store + (i + 1) % 3;
    for (unsigned round = 0; round < 9; round++) {{
{calls}
        for (int i = 0; i < 3; i++) {{
            Record *r = store + i;
            mix(r->sc); mix(r->uc); mix(r->ss); mix(r->us); mix(r->si); mix(r->ui); mix(r->sl); mix(r->ul);
            for (int k = 0; k < 4; k++) mix(r->table[k]);
        }}
    }}
    printf("%lx %d %d\\n", total, shared, hidden);
}}
"""


if __name__ == "__main__":
    print(program(int(sys.argv[1])))
