#!/usr/bin/env python3
"""Write a C program whose variables are born and die on tangled paths.

    python3 flow.py SEED

More variables than registers, some reused for unrelated values, assignments
that only some paths make, also in the middle of an expression, jumps into and
out of loops, and calls between a value and its use. Fuel ends every loop.
"""
import random
import sys

r = random.Random(int(sys.argv[1]))
TYPES = ['int', 'unsigned', 'long', 'unsigned long', 'unsigned char', 'short', 'double']
out = ['int printf(const char *, ...);', 'typedef unsigned long U;', 'static U seen; static U cells[8];',
       '__attribute__((noinline)) U mix(U a, U b) { seen += (a ^ a >> 9) * 31; return a * 7 ^ b; }',
       '__attribute__((noinline)) U many(U a, U b, U c, U d, U e, U f, U g, U h) '
       '{ seen += h; return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + h; }',
       'struct trio { U a, b, c; };',
       '__attribute__((noinline)) struct trio three(U a) { return (struct trio){a, a + 1, a ^ 9}; }']


class Function:
    def __init__(self, k):
        self.k, self.labels, self.depth = k, 0, 0
        self.parameters = [(f'p{i}', r.choice(TYPES)) for i in range(r.choice([0, 1, 2, 3, 6, 6, 9]))]
        self.locals = [(f'v{i}', r.choice(TYPES)) for i in range(r.randrange(3, 18))]
        self.types = dict(self.parameters + self.locals)
        self.names = list(self.types)
        self.jumps = [f'L{i}' for i in range(r.randrange(0, 5))]
        self.pending = list(self.jumps)

    def value(self, depth=0):
        """An unsigned long, free of undefined behavior."""
        kind = r.randrange(12 if depth < 3 else 5)
        name = r.choice(self.names)
        if kind < 4:
            return f'(U)(long){name}' if self.types[name] == 'double' else f'(U){name}'
        if kind == 4:
            return f'{r.randrange(1 << r.choice([3, 8, 31]))}ul'
        a, b = self.value(depth + 1), self.value(depth + 1)
        if kind == 9:
            return f'({self.test(depth + 1)} ? {a} : {b})'
        return {5: f'({a} {r.choice("+-*&|^")} {b})', 6: f'({a} >> ({b} & 63))', 7: f'({a} / ({b} | 1))',
                8: f'cells[{a} & 7]', 10: f'mix({a}, {b})', 11: f'({a} << {r.randrange(1, 9)})'}[kind]

    def test(self, depth=2):
        a, b = self.value(depth), self.value(depth)
        kind = r.randrange(4)
        if kind == 0:
            return f'(({a}) & {r.choice([1, 2, 4])})'
        compared = f'({a} {r.choice(["<", ">", "==", "!="])} {b})'
        return f'({compared} {r.choice(["&&", "||"])} ({self.value(depth)} & 1))' if kind == 1 else compared

    def store(self, name=None):
        name = name or r.choice(self.names)
        value = self.value()
        if self.types[name] == 'double':
            return f'{name} = (double)(({value}) & 0xffffff)'
        cast = f'({self.types[name]})'
        return r.choice([f'{name} = {cast}({value})', f'{name} = {cast}({value})',
                         f'{name} = {cast}((U){name} + {value})'])

    def statement(self, depth, loops, switches):
        kind = r.randrange(20)
        if self.pending and r.random() < .15:
            return [f'{self.pending.pop()}:;']
        if kind < 6 or depth > 3:
            return [self.store() + ';']
        if kind < 8:  # an assignment that only some paths make
            return [f'{self.test()} {r.choice(["&&", "||"])} (({self.store()}), 1);']
        if kind == 8:
            return [f'if ({self.test()}) {{ {self.store()}; }} else {{ {self.store()}; }}']
        if kind < 11:
            other = ['} else {', *self.block(depth + 1, loops, switches)] if r.random() < .5 else []
            return [f'if ({self.test()}) {{', *self.block(depth + 1, loops, switches), *other, '}']
        if kind < 14:
            body = self.block(depth + 1, loops + 1, switches)
            form = r.randrange(3)
            if form == 0:
                return [f'while (fuel-- > 0 && {self.test()}) {{', *body, '}']
            if form == 1:
                return ['do {', *body, f'}} while (fuel-- > 0 && {self.test()});']
            return [f'for ({self.store()}; fuel-- > 0; {self.store()}) {{', *body, '}']
        if kind == 14:
            lines = [f'switch ({self.value(1)} & 7) {{']
            for case in r.sample(range(8), r.randrange(1, 7)):
                lines += [f'case {case}:', *self.block(depth + 1, loops, switches + 1)]
                if r.random() < .6:
                    lines.append('break;')
            if r.random() < .5:
                lines += ['default:', *self.block(depth + 1, loops, switches + 1)]
            return [*lines, '}']
        if kind == 15 and (loops or switches):
            return [f'if ({self.test()}) {r.choice(["break", "continue"]) if loops else "break"};']
        if kind == 16 and self.jumps:
            return [f'if (fuel-- > 0 && {self.test()}) goto {r.choice(self.jumps)};']
        if kind == 17:
            return [f'{{ struct trio t = three({self.value(1)}); cells[{r.randrange(8)}] ^= t.a + t.b * t.c; }}']
        if kind == 18:
            return [f'cells[{self.value(2)} & 7] {r.choice(["=", "+=", "^="])} {self.value()};']
        return [f'cells[{r.randrange(8)}] += many({", ".join(self.value(2) for _ in range(8))});'
                if r.random() < .5 else f'if ({self.test()}) return {self.value()};']

    def block(self, depth, loops, switches):
        return [line for _ in range(r.randrange(1, 5 if depth else 12)) for line in self.statement(depth, loops, switches)]

    def text(self):
        head = ', '.join(f'{t} {n}' for n, t in self.parameters) or 'void'
        lines = [f'static __attribute__((noinline)) U f{self.k}({head}) {{', '  int fuel = 60;']
        lines += [f'  {t} {n} = {r.randrange(99)};' for n, t in self.locals]
        # Now and then a value is dead at once, so the first one is a new life.
        lines += self.block(0, 0, 0) + self.block(0, 0, 0)
        lines += [f'{label}:;' for label in self.pending]
        lines += [self.store() + ';' for _ in range(3)]
        used = r.sample(self.names, r.randrange(1, len(self.names) + 1))
        total = ' * 31 + '.join(f'(U)(long){n}' for n in used)
        return [*lines, f'  return {total};', '}']


calls = []
for k in range(3):
    f = Function(k)
    out += f.text()
    for _ in range(3):
        given = ', '.join(str(r.randrange(100)) for _ in f.parameters)
        calls.append(f'  printf("%lx ", f{k}({given})); printf("%lx\\n", seen + cells[0] + cells[3] * 3 + cells[7]);')
print('\n'.join([*out, 'int main(void) {', *calls, '  return 0;', '}']))
