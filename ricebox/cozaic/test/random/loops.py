#!/usr/bin/env python3
"""Write a C program of loops whose laps mostly have a closed form.

    python3 loops.py SEED

The loops mix widths, signs, steps, bounds near the ends of a type, several
ways out, inner loops, memory cells and overlapping copies. Unsigned
arithmetic wraps around; signed values stay small. Each loop has fuel, so
all of them end.
"""
import random
import sys

r = random.Random(int(sys.argv[1]))
UNSIGNED = ['unsigned char', 'unsigned short', 'unsigned', 'unsigned long']
SIGNED = ['signed char', 'short', 'int', 'long']
BITS = {t: 8 << i for row in (UNSIGNED, SIGNED) for i, t in enumerate(row)}
out = ['int printf(const char *, ...);', 'typedef unsigned long U;', 'static U cell; static unsigned words[8];',
       'static unsigned char bytes[4096]; static unsigned shorts[1024];',
        'struct pair { int a; unsigned long b; };', 'static U value; static struct pair one;']
calls = []


def near(bits):
    return r.choice([r.randrange(0, 60), (1 << bits) - r.randrange(1, 90), 1 << r.randrange(bits),
                     r.randrange(1 << bits)])


def function(k):
    types, names, body = {}, [], []
    for i in range(r.randrange(2, 6)):
        name = f'v{i}'
        types[name] = r.choice(UNSIGNED + UNSIGNED[2:] + SIGNED[2:])
        names.append(name)
    unsigned = [n for n in names if types[n] in UNSIGNED]
    small = [n for n in names if n not in unsigned]
    counter = r.choice(names)
    moved = {counter}
    step = r.choice([1, 1, 1, 2, 3, 5, 7, 8, 16])
    limit = r.randrange(0, 200)
    place = {'value': '*p', 'index': 'words[3]', 'static': 'cell', 'member': 'q->b'}
    memory = place[r.choice(list(place))]

    def term(target):
        # Signed variables take part only where their growth stays small.
        pool = unsigned if target in unsigned else []
        kind = r.randrange(7)
        name = r.choice(names)
        if target not in unsigned:
            return r.choice([str(r.randrange(-9, 9)), '(int)(n & 15)', f'(int)({counter} & 1 ? 1 : 1)'])
        if kind == 0:
            return str(r.randrange(1000))
        if kind == 1:
            return 'n'
        if kind == 2:
            return f'{name} * {r.randrange(1, 99)}u'
        if kind == 3:
            return f'({r.choice(UNSIGNED + SIGNED)}){name}'
        if kind == 4:
            return f'({name} << {r.randrange(1, 7)}) + (U)m'
        if kind == 5 and pool:
            return f'{r.choice(pool)} * n - {r.choice(pool)}'
        return name

    def change(name):
        if name in unsigned:
            op = r.choice(['+=', '-=', '+=', '+=', '='])
            return f'{name} {op} {term(name)};'
        return f'{name} += {term(name)};'

    if counter in unsigned:
        bits = BITS[types[counter]]
        start, bound = near(bits), near(bits)
        if r.random() < .7:
            start, bound = sorted((r.randrange(0, 300) % (1 << bits), r.randrange(0, 300) % (1 << bits)))
        up = r.random() < .65
        if not up:
            start, bound = bound, start
        bound = f'{bound}ul'
        start = f'{start}ul'
    else:
        up = r.random() < .6
        start, bound = r.randrange(-100, 100), r.randrange(-100, 100)
        if up == (start > bound):
            start, bound = bound, start
    sign = '+' if up else '-'
    move = r.choice([f'{counter} {sign}= {step}', f'{counter} = {counter} {sign} {step}'])
    if step == 1:
        move = r.choice([f'{counter}{sign * 2}', f'{sign * 2}{counter}'])
    test = f'{counter} {r.choice(["<", "<=", "!="] if up else [">", ">=", "!="])} {r.choice([str(bound), "bound"])}'
    if r.random() < .1:
        test = f'{bound if r.random() < .5 else "bound"} {">" if up else "<"} {counter}'
    for _ in range(r.randrange(1, 5)):
        kind = r.randrange(11)
        name = r.choice(names)
        if kind < 5 and name != counter:
            body.append(change(name))
        elif kind == 5:
            body.append(f'{memory} += {r.choice(unsigned) if unsigned else 3};')
        elif kind == 6 and unsigned:
            j = r.choice(unsigned)
            body.append(f'for (int j = 0; j < {r.randrange(1, 6)}; j++) {j} += j * {r.randrange(1, 9)} + n;')
        elif kind > 8 and unsigned:
            # A quotient no lap changes, which fails where it must not run.
            low = r.choice(['m % 3', 'n % 3', 'bound & 1', 'q->a', '*p & 3', 'words[5]'])
            into = r.choice(unsigned)
            body.append(r.choice([f'if ({low}) {into} += m / ({low});', f'{into} += {low} ? n % ({low}) : 5;',
                                  f'{into} ^= m / ({low} | 1) + {r.choice(names)};',
                                  f'{into} ^= bound / (words[2] + 7ul);', f'if (!({low})) break; {into} ^= m / ({low});']))
        elif kind == 7:
            other = r.choice(names)
            body.append(f'if ({other} {r.choice(["==", ">", "<"])} {r.randrange(0, 400)}) '
                        + r.choice(['break;', 'return 77;', '{ cell++; break; }']))
        elif kind == 8 and r.random() < .5:
            index = f'({counter} & 63)' if r.random() < .5 else '(fuel & 1023)'
            use = r.choice([f'shorts{index}', f'bytes{index}']).replace('(', '[').replace(')', ']')
            other = r.choice(unsigned) if unsigned else 'x'
            read = r.choice([f'if ({use} > {r.randrange(1 << 32)}u) break;', f'if ({use} < {other}) break;',
                             f'{other} += {use};', f'{other} = {use};', f'{use}++;', f'words[3] += {use};'])
            body = [read] if r.random() < .7 else [*body, read]
            if r.random() < .5:
                break
        elif kind == 8:
            to, distance = r.choice(['bytes', 'shorts']), r.choice([0, 1, 3, 4, 8, 64, 300])
            i = f'({counter} & 0) + fuel'
            # Not both moving by a side effect: the order would be open.
            body = [r.choice([f'{to}[{i}] = {r.choice(["7 + n", f"{to}[fuel + {distance}]"])};',
                              f'{to}[x + {distance}] = {to}[x]; x++;',
                              f'{to}[x] = {to}[x + {distance}]; x++;',
                              f'{to}[x++] = {to}[fuel + {distance}];'])]
            break
    fuel = 'if (fuel-- == 0) break;'
    body.insert(r.choice([0, len(body)]), fuel)
    text = [f'static U loop{k}(U n, U m, U bound, U *p, struct pair *q) {{',
            f'  unsigned fuel = {r.choice([limit, limit, 333])}, x = {r.randrange(20)};']
    for name in names:
        value = start if name == counter else r.randrange(100) if name in small else f'{near(BITS[types[name]])}ul'
        text.append(f'  {types[name]} {name} = {value};')
    lines = ' '.join(body)
    form = r.randrange(3)
    if form == 0:
        text.append(f'  for (; {test}; {move}) {{ {lines} }}')
    elif form == 1:
        text.append(f'  while ({test}{r.choice(["", " && n != 9", " && fuel", " && m % 3 && n / (m % 3) != 1"])}) {{ {lines} {move}; }}')
    else:
        text.append(f'  do {{ {lines} {move}; }} while ({test});')
    text.append('  printf("' + ' %lx' * (len(names) + 2) + '\\n", (U)fuel, (U)x, '
                + ', '.join(f'(U){n}' for n in names) + ');')
    text.append('  return 1;\n}')
    out.extend(text)
    arguments = f'{r.choice([0, 1, 3, 9, 1 << 33])}ul, {near(64)}ul, {r.choice([0, 5, 250, 70000, (1 << 64) - 3])}ul'
    calls.append(f'  printf("%lx ", loop{k}({arguments}, &value, &one)); report();')


for k in range(12):
    function(k)
out += ['static void report(void) {',
        '  U h = cell * 31 + value * 7 + one.b + one.a + words[3];',
        '  for (int i = 0; i < 4096; i++) h = h * 33 + bytes[i];',
        '  for (int i = 0; i < 1024; i++) h = h * 33 + shorts[i];', '  printf("%lx\\n", h);', '}',
        'int main(void) {', '  for (int i = 0; i < 4096; i++) bytes[i] = i * 37;',
        '  for (int i = 0; i < 1024; i++) shorts[i] = i * 12345;', *calls, '  return 0;', '}']
print('\n'.join(out))
