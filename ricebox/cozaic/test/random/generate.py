"""Print a random C17 program whose output does not depend on the compiler.

Every program is free of undefined and unspecified behavior: signed
arithmetic runs in wider or unsigned types, shifts and divisors are
masked, indices stay in range, and an expression has at most one side
effect. The program folds everything it computes into one checksum per
function and prints it.
"""
import random
import sys

INTEGERS = {
    "signed char": (8, True), "unsigned char": (8, False), "short": (16, True),
    "unsigned short": (16, False), "int": (32, True), "unsigned": (32, False),
    "long": (64, True), "unsigned long": (64, False), "long long": (64, True),
    "unsigned long long": (64, False), "_Bool": (1, False),
}
REALS = ["float", "double", "long double"]
BINARY = ["+", "-", "*", "&", "|", "^"]


PRELUDE = """int printf(const char *, ...);
unsigned long sink;
static int holds(long value) { return (value & 7) != 5; }
static unsigned long twist(unsigned long v) { return v * 0x9e3779b97f4a7c15u ^ v >> 7; }
unsigned long turn(unsigned long v) { return (v << 13 | v >> 51) + 1; }
static const char *const names[4] = {"", "zero", "a longer name", "x"};
"""


class Program:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.lines = []
        self.functions = []
        self.records = []

    def pick(self, *weighted):
        return self.r.choices([w[1] for w in weighted], [w[0] for w in weighted])[0]

    def integer_type(self):
        return self.r.choice(list(INTEGERS))

    def scalar_type(self):
        return self.r.choice(REALS) if self.r.random() < 0.2 else self.integer_type()

    def constant(self, ty):
        r = self.r
        if ty in REALS:
            return r.choice(["0.0", "1.5", "-2.25", "1024.0", "0.125", "3.0f", "7.5L", "-0.0"])
        bits, signed = INTEGERS[ty]
        if bits == 1:
            return str(r.randrange(2))
        value = r.choice([r.randrange(16), r.randrange(256), r.randrange(1 << min(bits, 31)),
                          (1 << (bits - 1)) - 1, r.randrange(1 << (bits - 1))])
        if signed and r.random() < 0.4:
            return f"(-{value}{'L' if bits == 64 else ''})"
        return f"{value}{'' if signed else 'u'}{'L' if bits == 64 else ''}"

    # Expressions. `scope` lists (text, type) of readable scalar places.
    def leaf(self, scope, ty=None):
        same = [t for t, k in scope if (k not in REALS if ty is None else k == ty)]
        if same and self.r.random() < 0.8:
            return self.r.choice(same)
        return self.constant(ty or self.integer_type())

    def truth(self, scope, depth):
        r = self.r
        kind = r.randrange(7) if depth > 0 else 0
        if kind == 1:
            return f"({self.truth(scope, depth - 1)} && {self.truth(scope, depth - 1)})"
        if kind == 2:
            return f"({self.truth(scope, depth - 1)} || {self.truth(scope, depth - 1)})"
        if kind == 3:
            return f"!{self.truth(scope, depth - 1)}"
        if kind == 4:
            return f"(({self.expression(scope, depth - 1)}) & {r.choice([1, 2, 8, 128, 4096, 65536])})"
        if kind == 5:
            ty = r.choice(REALS)
            return (f"({self.real(scope, ty, depth - 1)} {r.choice(['<', '>', '<=', '>=', '==', '!='])} "
                    f"{self.real(scope, ty, depth - 1)})")
        a, b = self.expression(scope, depth - 1), self.expression(scope, depth - 1)
        return f"({a} {r.choice(['<', '>', '<=', '>=', '==', '!='])} {b})"

    def real(self, scope, ty, depth):
        """A real value of small magnitude, exact in every type used."""
        r = self.r
        if r.random() < 0.3:
            return self.leaf(scope, ty)
        if depth <= 0 or r.random() < 0.3:
            return f"({ty})(int)(({self.leaf(scope, r.choice(['int', 'unsigned', 'long', 'short']))}) & 1023)"
        a, b = self.real(scope, ty, depth - 1), self.real(scope, ty, 0)
        return self.pick((3, f"({a} + {b})"), (3, f"({a} - {b})"), (1, f"(- {a})"),
                         (2, f"({a} * 0.5f)"), (1, f"({self.truth(scope, depth - 1)} ? {a} : {b})"))

    def expression(self, scope, depth):
        r = self.r
        if depth <= 0:
            return self.leaf(scope)
        kind = r.randrange(14)
        a = self.expression(scope, depth - 1)
        if kind < 5:
            wide = r.choice(["unsigned", "unsigned long"])
            return f"(({wide})({a}) {r.choice(BINARY)} ({self.expression(scope, depth - 1)}))"
        if kind == 5:
            wide = r.choice(["unsigned", "unsigned long", "int", "long"])
            shift = r.choice(["<<", ">>"]) if wide[0] == "u" else ">>"
            bits = INTEGERS[wide][0] - 1
            count = r.randrange(bits + 1) if r.random() < 0.6 else f"(({self.leaf(scope)}) & {bits})"
            return f"(({wide})({a}) {shift} {count})"
        if kind == 6:
            wide = r.choice(["unsigned", "unsigned long", "int", "long"])
            divisor = r.choice([1, 2, 3, 5, 7, 8, 10, 16, 100, 1000, 4096]) if r.random() < 0.7 else \
                f"((({self.leaf(scope)}) & 1023) + 1)"
            if wide[0] != "u" and r.random() < 0.3 and isinstance(divisor, int) and divisor > 1:
                divisor = f"(-{divisor})"
            return f"(({wide})({a}) {r.choice('/%')} ({wide}){divisor})"
        if kind == 7:
            return f"({self.integer_type()})({a})"
        if kind == 8:
            return f"({self.truth(scope, depth - 1)} ? {a} : {self.expression(scope, depth - 1)})"
        if kind == 9:
            return self.truth(scope, depth - 1)
        if kind == 10:
            return f"(~({a}))"
        if kind == 11:
            wide = r.choice(["unsigned", "unsigned long"])
            return f"(- ({wide})({a}))"
        if kind == 12 and self.functions:
            return self.call(scope, depth)
        ty = r.choice(REALS)
        return f"({r.choice(['int', 'long', 'unsigned long', 'unsigned', 'short'])})" \
               f"({self.real(scope, ty, depth - 1)} + 4096)"

    def argument(self, scope, ty, depth):
        if ty in REALS:
            return self.real(scope, ty, depth)
        if ty.startswith("struct"):
            return f"make_{ty[7:]}({self.expression(scope, depth - 1)})"
        return f"({ty})({self.expression(scope, depth - 1)})"

    def call(self, scope, depth):
        name, result, parameters, variadic = self.r.choice(self.functions)
        arguments = [self.argument(scope, p, min(depth - 1, 1)) for p in parameters]
        if variadic:
            count = self.r.randrange(4)
            arguments[0] = str(count)
            for i in range(count):
                arguments.append(self.argument(scope, "unsigned long", 1))
                arguments.append(self.argument(scope, "double", 1))
        text = f"{name}({', '.join(arguments)})"
        if result.startswith("struct"):
            return f"fold_{result[7:]}({text})"
        return f"(long){text}" if result in REALS else text

    # Records.
    def record(self, index):
        r = self.r
        fields = []
        for i in range(r.randrange(1, 7)):
            kind = r.randrange(6)
            if kind == 0:
                base = r.choice(["int", "unsigned", "long", "unsigned long", "short", "unsigned char"])
                fields.append((f"m{i}", base, r.randrange(1, INTEGERS[base][0] + 1), 0))
            elif kind == 1:
                fields.append((f"m{i}", self.integer_type(), 0, r.randrange(1, 6)))
            else:
                fields.append((f"m{i}", self.scalar_type(), 0, 0))
        name = f"R{index}"
        self.records.append((name, fields))
        body = " ".join(f"{ty} {f}{f':{width}' if width else ''}{f'[{count}]' if count else ''};"
                        for f, ty, width, count in fields)
        self.lines.append(f"struct {name} {{ {body} }};")
        make, fold = [], []
        for i, (f, ty, width, count) in enumerate(fields):
            value = f"(int)((seed >> {i}) & 255)" if ty in REALS else f"seed * {i * 2 + 3} + {i}"
            if count:
                make.append(f"for (int i = 0; i < {count}; i++) s.{f}[i] = ({ty})(seed + (unsigned)i);")
                fold.append(f"for (int i = 0; i < {count}; i++) h = h * 31 + (unsigned long)s.{f}[i];")
            else:
                make.append(f"s.{f} = {value};")
                fold.append(f"h = h * 31 + (unsigned long)(long)s.{f};")
        self.lines.append(f"static struct {name} make_{name}(unsigned long seed) "
                          f"{{ struct {name} s; {' '.join(make)} return s; }}")
        self.lines.append(f"static unsigned long fold_{name}(struct {name} s) "
                          f"{{ unsigned long h = 7; {' '.join(fold)} return h; }}")

    # Statements. `places` lists assignable scalars, `loops` counts names.
    def assignment(self, scope, places):
        r = self.r
        text, ty = r.choice(places)
        if ty in REALS:
            step = r.choice([f"{text} {r.choice(['=', '+=', '-='])} {self.real(scope, ty, 1)}", f"{text}++", f"--{text}",
                             f"sink ^= (unsigned long)(long)({r.choice([text + '--', '++' + text])} + 9)",
                             f"{text} += ({self.leaf(scope)}) & 511"])
            return f"{step}; " \
                   f"if ({text} > 100000 || {text} < -100000) {text} = 1;"
        value = self.expression(scope, 3)
        if ty == "_Bool":
            return f"{text} = {value};"
        kind = r.randrange(5)
        if kind == 0:
            # A step may overflow a signed type, so only narrow or unsigned ones take it.
            if INTEGERS[ty][0] < 32 or not INTEGERS[ty][1]:
                step = r.choice([f"{text}++", f"++{text}", f"{text}--", f"--{text}"])
                target, target_type = r.choice(places)
                if r.random() < 0.5 and target != text and "[" not in target + text and \
                        target_type not in REALS and "->" not in target + text:
                    return f"{target} = {step};"
                return f"{step};"
        if kind == 1 and (INTEGERS[ty][0] < 32 or not INTEGERS[ty][1]):
            return f"{text} {r.choice(BINARY)}= ({'unsigned long' if INTEGERS[ty][0] == 64 else 'unsigned'})({value});"
        if kind == 2:
            return f"{text} {r.choice(['&', '|', '^'])}= {value};"
        if kind == 3:
            return f"{text} {r.choice(['/=', '%='])} {r.randrange(2, 200)};"
        return f"{text} = ({ty})({value});"

    def special(self, scope, places, records, arrays):
        """Forms that the general grammar rarely or never reaches."""
        r = self.r
        integers = [(t, k) for t, k in places if k not in REALS and k != "_Bool"]
        target, target_type = r.choice(integers or [("sink", "unsigned long")])
        kind = r.randrange(9)
        if kind == 0 and arrays:
            name, ty, count = r.choice(arrays)
            test = r.choice(["*w != 3", "holds(*w)", "(*w & 1 || holds(n))"])
            return (f"{{ {ty} *w = {name}; int n = {count}; unsigned long t = 0; while (n > 0 && {test}) "
                    f"{{ t = t * 3 + (unsigned long)*w++; n--; }} {target} ^= ({target_type})(t + n); }}")
        if kind == 1 and arrays:
            name, ty, count = r.choice(arrays)
            return (f"{{ {ty} *w = {name}, *e = {name} + {count}; long t = 0; do {{ t += e - w; "
                    f"if (w[0] & 2) *w = ({ty})(t & 63); }} while (++w < e); {target} ^= ({target_type})t; }}")
        if kind == 2:
            label = f"again{r.randrange(1 << 30)}"
            return (f"{{ int left = {r.randrange(1, 6)}; {label}: {self.assignment(scope, places)} "
                    f"if (holds(left) | (--left > 0)) if (left > 0) goto {label}; }}")
        if kind == 3:
            ty = r.choice(["float", "double", "long double"])
            unit = {"float": "1.0fi", "double": "1.0i", "long double": "1.0Li"}[ty]
            a, b = (self.real(scope, ty, 0) for _ in range(2))
            step = r.choice(["c += d;", "c -= d;", "c = c * d;", "c = -c;", "c = c + 2;", "c = 3 - d;", "c *= 2;"])
            return (f"{{ {ty} _Complex c = {a} + {b} * {unit}, d = {b} - {a} * {unit}; {step} "
                    f"{ty} *part = ({ty} *)&c; {target} ^= ({target_type})((long)part[0] * 5 + (long)part[1] + (c == d) + !c); }}")
        if kind == 4:
            count = r.randrange(1, 20)
            return (f"{{ int n = (int)(({self.leaf(scope)}) & 7) + {count}; long v[n]; for (int i = 0; i < n; i++) "
                    f"v[i] = i * {r.randrange(1, 9)}; unsigned long t = sizeof v; for (int i = 0; i < n; i++) t = t * 7 + "
                    f"(unsigned long)v[n - 1 - i]; {target} ^= ({target_type})t; }}")
        if kind == 5 and records:
            variable, record = r.choice(records)
            return r.choice([
                f"{variable} = make_{record}({self.expression(scope, 1)});",
                f"{variable} = {self.truth(scope, 1)} ? {variable} : make_{record}(({self.leaf(scope)}));",
                f"{{ struct {record} u[3]; u[({self.leaf(scope)}) & 1] = u[2] = {variable}; {variable} = u[2]; }}",
                f"{{ struct {record} *w = &{variable}; *w = *&(struct {record}[2]){{{variable}, make_{record}(1)}}[1]; }}"])
        if kind == 6:
            return (f"{{ unsigned long (*go)(unsigned long) = {self.truth(scope, 1)} ? twist : turn; "
                    f"{target} ^= ({target_type})go({self.expression(scope, 1)}); }}")
        if kind == 7:
            return (f"{{ const char *s = names[({self.leaf(scope)}) & 3]; unsigned h = 0; while (*s) h = h * 33 + (unsigned)*s++; "
                    f"{target} ^= ({target_type})h; }}")
        return (f"{target} ^= ({target_type})table[({self.leaf(scope)}) & 31][({self.leaf(scope)}) & 3] + "
                f"({target_type})__builtin_ctz(({self.leaf(scope)}) | 64);")

    def statement(self, scope, places, depth, loops, returns):
        r = self.r
        if r.random() < 0.15:
            return "  " * (4 - depth) + self.special(scope, places, self.locals, self.arrays)
        indent = "  " * (4 - depth)
        kind = r.randrange(12) if depth > 0 else 0
        block = lambda s=scope, l=loops: "\n".join(
            self.statement(s, places, depth - 1, l, returns) for _ in range(r.randrange(1, 4)))
        if kind == 1:
            return f"{indent}if ({self.truth(scope, 2)}) {{\n{block()}\n{indent}}}"
        if kind == 2:
            return f"{indent}if ({self.truth(scope, 2)}) {{\n{block()}\n{indent}}} else {{\n{block()}\n{indent}}}"
        if kind in (3, 4, 5) and loops < 2:
            i = f"i{depth}"
            inner = scope + [(i, "int")]
            tail = r.choice(["", f"if ({self.truth(inner, 1)}) continue;", f"if ({self.truth(inner, 1)}) break;"])
            head = r.choice([f"for (int {i} = 0; {i} < {r.randrange(1, 9)}; {i}++) {{",
                             f"for (int {i} = {r.randrange(1, 9)}; {i}-- > 0;) {{"])
            return f"{indent}{head}\n{block(inner, loops + 1)}\n{indent}  {tail}\n{block(inner, loops + 1)}\n{indent}}}"
        if kind == 6 and loops < 2:
            i = f"n{depth}"
            return (f"{indent}{{ int {i} = {r.randrange(1, 7)}; do {{\n{block(scope + [(i, 'int')], loops + 1)}\n"
                    f"{indent}}} while (--{i} > 0); }}")
        if kind == 7:
            dense = r.random() < 0.6
            values = r.sample(range(12), r.randrange(2, 9)) if dense else \
                r.sample([0, 1, 5, 9, 100, 255, 1000, 70000], r.randrange(1, 7))
            cases = "\n".join(f"{indent}case {v}:\n{block()}\n{indent}{r.choice(['break;', ''])}" for v in values)
            mask = "& 15" if dense else r.choice(["& 1", "& 255", ""])
            return (f"{indent}switch (({r.choice(['int', 'unsigned', 'long'])})({self.expression(scope, 1)}) {mask}) {{\n"
                    f"{cases}\n{indent}default:;\n{block()}\n{indent}}}")
        if kind == 8 and returns:
            return f"{indent}if ({self.truth(scope, 2)}) goto done;"
        if kind == 9:
            ty = self.scalar_type()
            name = f"t{depth}"
            value = self.real(scope, ty, 1) if ty in REALS else self.expression(scope, 2)
            return (f"{indent}{{ {ty} {name} = {value};\n"
                    + "\n".join(self.statement(scope + [(name, ty)], places + [(name, ty)], depth - 1, loops, returns)
                                for _ in range(2)) + f"\n{indent}}}")
        return indent + self.assignment(scope, places)

    def function(self, index):
        r = self.r
        name = f"f{index}"
        variadic = r.random() < 0.15
        result = r.choice([self.scalar_type(), self.integer_type(),
                           f"struct {r.choice(self.records)[0]}" if self.records else "int"])
        parameters = ["int"] if variadic else []
        for _ in range(r.randrange(0, 11)):
            parameters.append(f"struct {r.choice(self.records)[0]}" if self.records and r.random() < 0.2
                              else self.scalar_type())
        head = ", ".join(f"{ty} p{i}" for i, ty in enumerate(parameters)) + (", ..." if variadic else "")
        scope = [(f"p{i}", ty) for i, ty in enumerate(parameters) if not ty.startswith("struct")]
        places = [p for p in scope if not (variadic and p[0] == "p0")]
        body = []
        self.locals, self.arrays = [], []
        for i in range(r.randrange(2, 9)):
            ty = self.scalar_type()
            value = self.real(scope, ty, 1) if ty in REALS else self.expression(scope, 2)
            quality = r.choice(["", "", "", "volatile ", "register "])
            body.append(f"  {quality}{ty} v{i} = {value};")
            scope.append((f"v{i}", ty))
            places.append((f"v{i}", ty))
        for i in range(r.randrange(0, 3)):
            ty, count = self.integer_type(), r.choice([4, 8, 16])
            body.append(f"  {ty} a{i}[{count}] = {{{', '.join(self.constant(ty) for _ in range(r.randrange(1, count)))}}};")
            self.arrays.append((f"a{i}", ty, count))
            index_text = lambda: f"a{i}[({self.leaf(scope)}) & {count - 1}]"
            for _ in range(3):
                places.append((index_text(), ty))
            scope.append((index_text(), ty))
            if r.random() < 0.5:
                body.append(f"  {ty} *q{i} = a{i} + {r.randrange(count)};")
                places.append((f"*q{i}", ty))
                scope.append((f"*q{i}", ty))
        for i in range(r.randrange(0, 3)):
            if not self.records:
                break
            record, fields = r.choice(self.records)
            body.append(f"  struct {record} s{i} = make_{record}({self.expression(scope, 1)}), *z{i} = &s{i};")
            self.locals.append((f"s{i}", record))
            for f, ty, width, count in fields:
                access = r.choice([f"s{i}.{f}", f"z{i}->{f}"]) + (f"[{r.randrange(count)}]" if count else "")
                scope.append((access, ty))
                places.append((access, ty))
        if variadic:
            body.append("  unsigned long extra = 0; { __builtin_va_list ap; __builtin_va_start(ap, "
                        f"p{len(parameters) - 1}); for (int i = 0; i < p0; i++) {{ "
                        "extra = extra * 31 + __builtin_va_arg(ap, unsigned long); "
                        "extra += (unsigned long)(long)__builtin_va_arg(ap, double); } __builtin_va_end(ap); }")
            scope.append(("extra", "unsigned long"))
        for _ in range(r.randrange(2, 7)):
            body.append(self.statement(scope, places, 3, 0, True))
        body.append("done:;\n  unsigned long h = 17;")
        for text, ty in dict(scope).items():
            body.append(f"  h = h * 1000003 + (unsigned long){'(long)' if ty in REALS else ''}{text};")
        final = ("(int)(h & 1023)" if result in REALS else
                 f"make_{result[7:]}(h)" if result.startswith("struct") else "h")
        body.append(f"  return {final};")
        linkage = r.choice(["static ", ""])
        self.lines.append(f"{linkage}{result} {name}({head or 'void'}) {{\n" + "\n".join(body) + "\n}")
        # Later functions may call this one only if it has a fixed cost.
        self.functions.append((name, result, parameters, variadic))

    def text(self):
        self.lines.append(PRELUDE + "static const int table[32][4] = {" + ", ".join(
            "{" + ", ".join(str(self.r.randrange(-99, 99)) for _ in range(4)) + "}" for _ in range(32)) + "};")
        for i in range(self.r.randrange(0, 5)):
            self.record(i)
        count = self.r.randrange(2, 5)
        for i in range(count):
            saved = self.functions
            self.functions = saved[-2:] if i < 3 else saved[-1:]
            chosen = self.functions
            self.function(i)
            self.functions = saved + self.functions[len(chosen):]
        body = []
        for name, result, parameters, variadic in self.functions:
            for _ in range(3):
                self.functions = [(name, result, parameters, variadic)]
                body.append(f'  printf("%lx\\n", (unsigned long){self.call([], 2)});')
        self.lines.append("int main(void) {\n" + "\n".join(body) + "\n  return 0;\n}")
        return "\n".join(self.lines) + "\n"


if __name__ == "__main__":
    print(Program(int(sys.argv[1])).text(), end="")
