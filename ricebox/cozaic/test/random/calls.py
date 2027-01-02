"""Print a random C program of small functions that call each other from
every place an expression can stand. Two calls whose order C leaves open
never touch the same object, so every compiler has to print the same.

    python3 calls.py SEED
"""
import random
import sys

r = random.Random(int(sys.argv[1]))
TYPES = ['int', 'unsigned', 'long', 'unsigned long', 'short', 'unsigned char', 'signed char', '_Bool']


class Function:
    """A function reads and writes g[k], g[k+1] for its own k, and what its
    pointer argument names. A pure one touches neither."""

    def __init__(self, k):
        self.k, self.name = k, f'f{k}'
        self.pure = r.random() < .5
        self.result = r.choice(TYPES + ['void'] * (0 if self.pure else 2))
        self.params = [r.choice(TYPES) for _ in range(r.randint(0, 4))]
        self.pointer = not self.pure and r.random() < .5
        self.calls = 0


made = []
label = 0


def call(f, scope, depth):
    f.calls += 1
    arguments = [value(scope, depth + 1, True) for _ in f.params]
    if f.pointer:
        arguments.append(r.choice(scope.places))
    return f'{f.name}({", ".join(arguments)})'


class Scope:
    def __init__(self, own, names, written, places, callees):
        self.own, self.names, self.written, self.places, self.callees = own, names, written, places, callees


def value(scope, depth, pure):
    """An expression. A pure one has no effect at all."""
    x = r.random()
    if depth > 3 or x < .2:
        return r.choice(scope.names + [str(r.choice([0, 1, 2, 3, 7, -1, 255, 1000, 65537]))])
    if x < .45:
        fs = [f for f in scope.callees if f.pure]
        if fs:
            return call(r.choice(fs), scope, depth)
    a, b = value(scope, depth + 1, True), value(scope, depth + 1, True)
    if x < .7:
        return f'({a} {r.choice(["+", "-", "*", "&", "|", "^", "<", "==", ">=", "&&", "||"])} {b})'
    if x < .78:
        return f'({a} {r.choice(["/", "%"])} (({b} & 15) + 1))'
    if x < .85:
        return f'(unsigned)({a}) {r.choice(["<<", ">>"])} ({b} & 7)'
    if x < .95:
        return f'({value(scope, depth + 1, True)} ? {a} : {b})'
    return f'({r.choice(TYPES)})({a})'


def acting(scope):
    """A call with effects, placed where nothing else depends on its order."""
    fs = [f for f in scope.callees if not f.pure]
    if not fs:
        return None
    f = r.choice(fs)
    c = call(f, scope, 1)
    # The other operands may read variables, but no memory and no variable
    # that the call can reach through a pointer.
    quiet = Scope(scope.own, scope.quiet, [], scope.places, scope.callees)
    if f.result == 'void':
        return r.choice([c, f'({value(quiet, 2, True)} ? {c} : (void)0)', f'(void)({value(quiet, 2, True)}, {c}, 0)'])
    a = value(quiet, 2, True)
    return r.choice([c, f'({a} + {c})', f'({c} - {a})', f'({a} && {c})', f'({a} || {c})', f'({a} ? {c} : {value(quiet, 2, True)})',
                     f'({c}, {a})', f'-(long)({c})', f'({c} ? {a} : 5)'])


def block(scope, f, depth, loop, room):
    out = []
    pad = '  ' * (depth + 1)
    for _ in range(r.randint(1, 3)):
        x = r.random()
        if x < .3:
            out.append(f'{pad}{r.choice(scope.written)} {r.choice(["=", "+=", "^=", "-="])} {value(scope, 1, True)};')
        elif x < .5:
            c = acting(scope)
            if c:
                target = r.choice(scope.quiet_written)
                out.append(f'{pad}{c};' if r.random() < .3 or c.startswith('(void)') or '(void)0' in c or voided(c, scope)
                           else f'{pad}{target} = {c};')
        elif x < .7 and depth < 3:
            c = value(scope, 1, True)
            t = block(scope, f, depth + 1, loop, room)
            e = block(scope, f, depth + 1, loop, room)
            out.append(f'{pad}if ({c}) {{\n{t}\n{pad}}}' + (f' else {{\n{e}\n{pad}}}' if r.random() < .5 else ''))
        elif x < .8 and depth < 2 and room > 0:
            i = f'i{depth}'
            body = block(scope, f, depth + 1, True, room - 1)
            head = r.choice([f'for (int {i} = 0; {i} < {r.randint(1, 4)}; {i}++)',
                             f'for (int {i} = {r.randint(1, 4)}; {i}-- > 0;)'])
            out.append(f'{pad}{head} {{\n{body}\n{pad}}}')
        elif x < .86 and depth < 3:
            cases = ''.join(f'{pad}case {k}:\n{block(scope, f, depth + 1, loop, room)}\n' + (f'{pad}  break;\n' if r.random() < .7 else '')
                            for k in range(r.randint(1, 5)))
            out.append(f'{pad}switch (({value(scope, 1, True)}) & 7) {{\n{cases}{pad}default: break;\n{pad}}}')
        elif x < .92 and depth:
            out.append(f'{pad}return{"" if f.result == "void" else " " + value(scope, 1, True)};')
            return '\n'.join(out)
        elif x < .95 and loop:
            out.append(f'{pad}if ({value(scope, 1, True)}) {r.choice(["break", "continue"])};')
    return '\n'.join(out) or f'{pad};'


def voided(c, scope):
    return any(f.result == 'void' and f.name + '(' in c for f in scope.callees)


def function(k):
    f = Function(k)
    names = [f'p{i}' for i in range(len(f.params))]
    params = [f'{t} {n}' for t, n in zip(f.params, names)]
    if f.pointer:
        params.append('int *q')
    # A longer function is called once, as those that move are.
    short = r.random() < .4
    callees = [g for g in made if (g.pure or not f.pure) and (g.short or not g.calls or r.random() < .2)][-6:]
    head = f'{r.choice(["static", "static", "static inline", ""])} {f.result} {f.name}({", ".join(params) or "void"})'
    memory = [] if f.pure else [f'g[{2 * k}]', f'g[{2 * k + 1}]'] + (['*q'] if f.pointer else [])
    f.short = short
    if short:
        scope = Scope(k, names + memory or ['3'], [], ['&g[%d]' % (2 * k)], callees)
        effect = f'  {r.choice(memory)} {r.choice(["=", "+=", "^="])} {value(scope, 2, True)};\n' if memory and r.random() < .8 else ''
        early = '' if f.result == 'void' or r.random() < .5 else f'  if ({value(scope, 2, True)}) return {value(scope, 2, True)};\n'
        text = f'{head} {{\n{early}{effect}' + ('' if f.result == 'void' else f'  return {value(scope, 1, True)};\n') + '}\n'
    else:
        locals_ = [f'v{i}' for i in range(r.randint(1, 3))]
        first = Scope(k, names + ['5'], [], [], [g for g in callees if g.pure])
        declared = ''.join(f'  {r.choice(TYPES)} {v} = {value(first, 2, True)};\n' for v in locals_)
        declared += '  int t = 1;\n'
        if r.random() < .3:
            declared += '  int a[3];\n  a[0] = a[1] = a[2] = 4;\n'
            memory = memory + ['a[1]', f'a[{r.choice(locals_)} & 1]']
        scope = Scope(k, names + locals_ + ['t'] + memory, names + locals_ + ['t'] + memory, ['&t', '&g[%d]' % (2 * k)], callees)
        scope.quiet, scope.quiet_written = names + locals_ + ['1'], names + locals_
        text = f'{head} {{\n{declared}{block(scope, f, 0, False, 2)}\n' + \
            ('' if f.result == 'void' else f'  return {value(scope, 1, True)};\n') + '}\n'
    made.append(f)
    return text


count = r.randint(4, 12)
body = ''.join(function(k) for k in range(count))
print('int printf(const char *, ...);\n' + f'int g[{2 * count}];\n' + body)
print('int main(void) {\n  int t = 3;\n  for (int k = 0; k < 6; k++) {')
for f in made:
    if f.calls == 0 or f.short or r.random() < .15:
        arguments = [r.choice(['k', 'k * 77 - 100', '-k', '300 * k']) for _ in f.params] + (['&t'] if f.pointer else [])
        c = f'{f.name}({", ".join(arguments)})'
        print(f'    {c};' if f.result == 'void' else f'    printf("{f.name} %ld\\n", (long){c});')
print(f'    for (int i = 0; i < {2 * count}; i++) printf("%d ", g[i]);\n    printf("%d\\n", t);\n  }}\n  return 0;\n}}')
