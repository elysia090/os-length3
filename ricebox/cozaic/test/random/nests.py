#!/usr/bin/env python3
"""Write a C program of nested loops whose inner count follows the outer lap.

    python3 nests.py SEED

Both loops are short, but they start anywhere in their types, also just
is inside them must not be touched.
"""
import random
import sys

r = random.Random(int(sys.argv[1]))
UNSIGNED = {'unsigned char': 8, 'unsigned short': 16, 'unsigned': 32, 'unsigned long': 64}
SIGNED = {'short': 16, 'int': 32, 'long': 64}
FEW = 40
out = ['int printf(const char *, ...);', 'typedef unsigned long U;', 'static U cell, spare;']
calls = []


def start(kind):
    """A place for a counter that then moves by less than a few hundred."""
    if kind in SIGNED:
        return r.choice([0, 0, 0, 1, 7, -5, -20, -300, 1000])
    bits = UNSIGNED[kind]
    return r.choice([0, 0, 0, 1, 7, 100, (1 << bits) - r.randrange(1, 60), (1 << (bits - 1)) - r.randrange(60)])


def function(k):
    outer = r.choice([*UNSIGNED, *SIGNED, 'unsigned', 'unsigned long'])
    inner = r.choice([outer, outer, *UNSIGNED, *SIGNED])
    sums = [r.choice(['unsigned', 'unsigned long', 'unsigned long', 'unsigned short']) for _ in range(r.randrange(1, 4))]
    first, step = start(outer), r.choice([1, 1, 1, 1, 2, 3, -1, -2])
    counted = f'laps{r.choice(["", " && i != 9"])}' if r.random() < .5 else None
    apart = r.randrange(9)
    low, high = r.choice([('0', 'i'), ('0', 'i'), ('0', f'i + {apart}'), ('i', f'i + {apart}'), (str(apart), 'i'),
                          (f'i - {apart}', 'i'), ('i', 'n'), ('n', 'i'), ('0', f'{r.randrange(90)} - i'), ('0', 'n'),
                          ('0', f'i * {r.randrange(1, 4)}'), ('n', f'n + {apart}'), ('i', 'n - i'), ('m', 'i'), *[('0', '(n & 15)')] * 4])
    test = r.choice(['<', '<', '<='])
    down = r.random() < .2
    used = r.choice(['j', 'j', '1', 'i', f'j * {r.randrange(2, 9)}u', f'(U)j + {r.randrange(9)}', '(U)i', '(U)i', '(U)x', '(U)x', 'm', '(U)a0',
                     f'j * m', 'a0', '*p', 'm / n', 'cell', 'i * 3u + j'])
    body = [f'a{r.randrange(len(sums))} {r.choice(["+=", "+=", "-="])} {used};']
    if r.random() < .4:
        body.append(r.choice([f'a{r.randrange(len(sums))} += {r.choice(["j", "i", "1", "n"])};', 'x++;', 'cell += j;',
                              '*p += j;', 'for (int l = 0; l < 3; l++) a0 += l + 0u + j;', 'i++;']))
    around = []
    for _ in range(r.randrange(3)):
        around.append(r.choice([f'a{r.randrange(len(sums))} += {r.choice(["i", "(U)i", "i * (i + 0u)", "(U)i * i", "x", "j", "a0", "a0"])};',
                                'cell += i;', 'x += 3;', 'x -= i;', 'if (x == 20) break;']))
    text = [f'static U nest{k}({outer} n, U m, U *p, unsigned laps) {{', f'  unsigned x = {r.choice([r.randrange(30), (1 << 32) - r.randrange(1, 90)])}u;',
            f'  {outer} i = {first}{"l" if outer in SIGNED else "ul"}; {inner} j = 0;']
    text += [f'  {t} a{i} = {r.randrange(1 << 16)};' for i, t in enumerate(sums)]
    begin, go, move = (high, f'j {">" if test == "<" else ">="} {low}', 'j--') if down else (low, f'j {test} {high}', 'j++')
    loop = f'for (j = {begin}; {go}; {move}) {{ {" ".join(body)} }}'
    pieces = [loop, *around]
    r.shuffle(pieces)
    end = counted or f'i {r.choice(["<", "!="]) if step > 0 else r.choice([">", "!="])} n'
    drop = 'laps--; ' if counted else ''
    text.append(f'  while ({end}) {{ {drop}{" ".join(pieces)} i += {step}; }}')
    text.append('  printf("' + '%lx ' * (len(sums) + 3) + '", (U)i, (U)j, (U)x, '
                + ', '.join(f'(U)a{i}' for i in range(len(sums))) + ');\n  return cell;\n}')
    # Run the same laps here, to pass only arguments that keep them short and
    # that no lap fails on.
    limit = first + step * r.randrange(0, FEW)
    if counted:
        limit = r.choice([r.randrange(FEW), r.randrange(300)])
    touches = 'p' in ' '.join(body) or 'm / n' in ' '.join(body)
    out.extend(text)
    calls.append((k, outer, inner, first, step, low, high, test, down, counted, limit, touches, 'i++' in ' '.join(body)))


def wrapped(value, kind):
    bits = {**UNSIGNED, **SIGNED}[kind]
    value &= (1 << bits) - 1
    return value - (1 << bits) if kind in SIGNED and value >> (bits - 1) else value


def runs(n, m, laps, call):
    """How many inner laps there are, or None if too many or not portable."""
    _, outer, inner, i, step, low, high, test, down, counted, _, _, extra = call
    wide = max({**UNSIGNED, **SIGNED}[outer], 32)
    kind = {32: 'unsigned' if outer == 'unsigned' else 'int', 64: outer}[wide]
    total, passed = 0, 0
    while (laps > passed and (' i != 9' not in counted or i != 9)) if counted else i != n:
        a, b = (eval(text, {'i': i, 'n': n, 'm': m}) for text in (low, high))
        for value, text in ((a, low), (b, high)):
            if kind in SIGNED and text != 'm' and wrapped(value, kind) != value:
                return None
        a, b = wrapped(a, kind), wrapped(b, kind)
        if min(a, b) - down < 0 and (inner in ('unsigned', 'unsigned long') or kind in UNSIGNED):
            return None
        begin, bound = (b, a) if down else (a, b)
        if wrapped(begin, inner) != begin or wrapped(bound, inner) != bound or low == 'm':
            return None
        count = max(0, b - a + (test == '<='))
        # The counter passes its bound by one, which must not wrap around.
        if wrapped(bound + (-1 if down else 1), inner) != bound + (-1 if down else 1):
            return None
        total += count
        passed += 1
        if extra and count or total > 20000 or passed > 300:
            return None
        if outer in SIGNED and wrapped(i + step, outer) != i + step:
            return None
        i = wrapped(i + step, outer)
    return total


made = 0
while made < 40:
    size, before = len(out), len(calls)
    function(made)
    call = calls.pop()
    outer, limit, counted, touches = call[1], call[10], call[9], call[11]
    lines = []
    for _ in range(12):
        n = r.choice([limit, call[3] + r.randrange(-3, 60)]) if not counted else r.choice([0, 0, call[3] + r.randrange(-9, 60)])
        n, m = wrapped(n, outer), r.choice([0, 3, 1 << 33, (1 << 64) - 5])
        laps = limit if counted else 0
        total = runs(n, m, laps, call)
        if total is None:
            continue
        safe = '&spare' if total or r.random() < .1 else '0'
        if total and 'm / n' in '\n'.join(out[size:]) and n == 0:
            continue
        lines.append(f'  cell += nest{made}({n}{"l" if outer in SIGNED else "ul"}, {m}ul, {safe}, {laps}); printf("%lx %lx\\n", cell, spare);')
        if len(lines) == 3:
            break
    if lines:
        calls.append('\n'.join(lines))
        made += 1
    else:
        del out[size:]
print('\n'.join([*out, 'int main(void) {', *calls, '  return 0;', '}']))
