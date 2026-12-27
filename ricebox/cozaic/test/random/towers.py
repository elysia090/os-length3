#!/usr/bin/env python3
"""Write a C program of loops whose results are polynomials of high degree,
or exclusive ors of evenly spaced numbers.

    python3 towers.py SEED

Sums of sums, powers of counters and nests of up to four loops, in types of
every width, from starts close to where a type ends. Everything that a loop
leaves behind is printed.
"""
import random
import sys

r = random.Random(int(sys.argv[1]))
WIDTH = {'unsigned char': 8, 'unsigned short': 16, 'unsigned': 32, 'unsigned long': 64}
out = ['int printf(const char *, ...);', 'typedef unsigned long U;', 'static U cell;']
calls = []


def number(bits=64):
    return r.choice([0, 1, r.randrange(20), r.randrange(1 << bits), (1 << bits) - r.randrange(1, 40),
                     (1 << (bits - 1)) - r.randrange(40)])


def power(x, m):
    """A product that is computed in an unsigned type."""
    return ' * '.join([f'(U){x}', *[r.choice([x, x, x, m, f'({x} + {r.randrange(9)}u)', str(r.randrange(2, 9))])
                                    for _ in range(r.randrange(0, 4))]])


def tower(k):
    """Every variable gains the one above it, some also other things."""
    size = r.randrange(2, 7)
    kind = [r.choice(['unsigned long', 'unsigned long', 'unsigned long', 'unsigned', 'unsigned short']) for _ in range(size)]
    if r.random() < .6:
        kind = [r.choice(['unsigned long', 'unsigned'])] * size
    step = r.choice([1, 1, 1, 2, 3, 7, -1, -4])
    lines = []
    for v in range(size - 1):
        gain = r.choice([f'v{v + 1}', f'v{v + 1}', f'v{v + 1}', f'v{v + 1} * 3u', f'v{v + 1} * m', f'(U)v{size - 1} * v{size - 1}',
                         f'v{v + 1} + {power("i", "m")}', 'v%d + v%d' % (v + 1, r.randrange(v + 1, size)), 'i'])
        lines.append(f'v{v} {r.choice(["+=", "+=", "+=", "-="])} {gain};')
    lines.append(f'v{size - 1} += {r.choice(["i", "i", "1", "m", "5", "(U)i * i", "(U)i * i * i"])};')
    if r.random() < .3:
        r.shuffle(lines)
    if r.random() < .2:
        lines.append('cell += v0;')
    names = ''.join(f', v{v}' for v in range(size))
    out.append(f'__attribute__((noinline)) void f{k}(U n, U m{"".join(f", {t} v{v}" for v, t in enumerate(kind))}) {{\n'
               f'  {r.choice(["U", "U", "long", "unsigned"])} i = {r.choice([0, 0, 3, -5])};\n'
               f'  for (U lap = 0; lap < n; lap++) {{ {" ".join(lines)} i += {step}; }}\n'
               f'  printf("{"%lx " * (size + 2)}\\n", (U)i, cell{names.replace("v", "(U)v")});\n}}')
    return [[r.choice([0, 1, 2, 3, 4, 5, 6, 7, 8, r.randrange(300)]), number(), *[number(WIDTH[t]) for t in kind]] for _ in range(4)]


def nest(k):
    kind = r.choice(['U', 'U', 'unsigned', 'int', 'long'])
    depth = r.choice([2, 3, 3, 4])
    names = 'ijkl'[:depth]
    outside = r.random() < .3
    near = r.randrange(1, 9) if r.random() < .4 else 0  # every loop runs up to an n that may be anywhere
    tail = ''
    text = ''
    for level, name in enumerate(names):
        bound = 'n' if not level else r.choice([names[level - 1]] * 5 + ['n', '3', 'i', f'{names[level - 1]} + 2'])
        start = r.choice(['0', '0', '0', '0', '1']) if level else r.choice(['0', '0', '2'])
        if level > 1 and r.random() < .3:
            bound = f'{names[level - 1]} + {names[level - 2]}'
        if near:
            start, bound = (names[level - 1] if level else f'n - {near}'), r.choice(['n', 'n', 'n', names[level - 1] + ' + 3']) if level else 'n'
        declare = '' if outside and r.random() < .7 else f'{kind} '
        if outside and declare == '':
            tail += f'  {kind} {name} = 7;\n'
        text += f'for ({declare}{name} = {start}; {name} {r.choice(["<", "<", "<", "<="]) if not near else "<"} {bound}; {name}++) {{ '
        if level + 1 < depth and r.random() < .3:
            text += f'b += {power(name, "m")}; '
    inside = r.choice([name for name in names[-2:]])
    text += f'a {r.choice(["+=", "+=", "-="])} {power(inside, "m")}; '
    for level in range(depth, 0, -1):
        if r.random() < .15:
            text += r.choice(['b += a; ', 'a ^= 5; ', 'cell += b; ', f'b -= {names[level - 1]}; '])
        text += '} '
    shown = [name for name in names if f'{kind} {name} = 7' in tail]
    out.append(f'__attribute__((noinline)) void f{k}({kind} n, U m, {r.choice(["U", "unsigned"])} a, U b) {{\n{tail}  {text}\n'
               f'  printf("%lx %lx %lx {"%lx " * len(shown)}\\n", (U)a, b, cell{"".join(f", (U){name}" for name in shown)});\n}}')
    bits = 32 if kind in ('unsigned', 'int') else 64
    far = lambda: r.choice([9, 1 << (bits - 1), 1 << (bits - 2), (1 << 40) + 3, (1 << bits) - 1]) - r.randrange(4, 9)
    if kind in ('int', 'long'):
        far = lambda: r.choice([9, 0, -3, (1 << (bits - 1)) - 12, 9 - (1 << (bits - 1)), 1 << (bits - 3)]) % (1 << 64)
    return [[far() if near else r.randrange([0, 0, 40, 14, 9][depth]), number(), number(32), number()] for _ in range(4)]


def toggle(k):
    kind = r.choice([*WIDTH, 'unsigned long', 'int', 'long'])
    counter = r.choice(['U', 'U', 'unsigned', 'int'])
    term = r.choice(['i + m', 'i', 'm - i', 'i * 4 + m', 'm - i * 2', 'm + i * 1024', 'm', 'i * 3 + m', '(i << 5) - m', 'n - i'])
    form = r.choice([f's ^= {term};', f's = s ^ ({term});', f's = ({term}) ^ s;'])
    if kind in ('int', 'long') or counter == 'int':
        form = form.replace(term, f'({"int" if kind == "int" else "long"})({term.replace("i", "(U)i")})')
    extra = r.choice(['', '', 'cell += i;', 'cell ^= i;', 't ^= i + 1;', 't += s;', 's ^= 3;'])
    out.append(f'__attribute__((noinline)) void f{k}({counter} n, U m, {kind} s) {{\n  U t = 1;\n'
               f'  for ({counter} i = {r.choice([0, 0, 5])}; i < n; i++) {{ {form} {extra} }}\n'
               f'  printf("%lx %lx %lx\\n", (U)s, t, cell);\n}}')
    return [[r.choice([*range(12), r.randrange(500)]), number(), number(8)] for _ in range(5)]


for k in range(24):
    for given in r.choice([tower, nest, nest, toggle])(k):
        calls.append(f'  f{k}({", ".join(f"{g}ul" for g in given)});')
print('\n'.join([*out, 'int main(void) {', *calls, '  return 0;', '}']))
