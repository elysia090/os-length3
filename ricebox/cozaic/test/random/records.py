"""Print a random C17 program that passes and returns records of every shape.

Scalars, records and variable arguments mix in the parameter lists, so each
value goes wherever the calling convention puts it. Bodies give records whole
and partial initial values, take members of results, and choose between
records. With -DCALLER or -DCALLEE only one side is compiled, so that two
compilers can call each other.

    python3 records.py SEED
"""
import random
import sys

r = random.Random(int(sys.argv[1]))
WHOLE = ['signed char', 'unsigned char', 'short', 'unsigned short', 'int', 'unsigned', 'long', 'unsigned long', '_Bool']
REAL = ['float', 'double', 'long double']


class Scalar:
    def __init__(self, name, bits=0):
        self.name, self.bits, self.real = name, bits, name in REAL

    def declare(self, name):
        return f'{self.name} {name}' + (f' : {self.bits}' if self.bits else '')

    def leaves(self, path):
        return [(path, self.real)]


class Array:
    def __init__(self, item, count):
        self.item, self.count = item, count

    def declare(self, name):
        return self.item.declare(f'{name}[{self.count}]')

    def leaves(self, path):
        return [leaf for i in range(self.count) for leaf in self.item.leaves(f'{path}[{i}]')]


class Record:
    """Of a union only the first member is used, the largest or not."""

    def __init__(self, name, members, union):
        self.name, self.members, self.union = f'{"union" if union else "struct"} {name}', members, union

    def declare(self, name):
        return f'{self.name} {name}'

    def define(self):
        return f'{self.name} {{ ' + ' '.join(m.declare(f'm{i}') + ';' for i, m in enumerate(self.members)) + ' };'

    def leaves(self, path):
        used = self.members[:1] if self.union else self.members
        return [leaf for i, m in enumerate(used) for leaf in m.leaves(f'{path}.m{i}')]


def scalar():
    return Scalar(r.choice(WHOLE + REAL * 2))


records = []


def member():
    x = r.random()
    if x < .15:
        name = r.choice(['int', 'unsigned', 'unsigned long'])
        return Scalar(name, r.randint(1, 32))
    if x < .3:
        return Array(scalar(), r.randint(1, 4))
    if x < .45 and records:
        return r.choice(records)
    return scalar()


for k in range(r.randint(3, 8)):
    members = [member() for _ in range(r.choice([1, 1, 2, 2, 3, 4, 6]))]
    records.append(Record(f'R{k}', members, r.random() < .15))


def parameter():
    return r.choice(records) if r.random() < .55 else scalar()


def number(real):
    return r.choice(['0.25', '1.5', '-3.0', '100.0', '0.5']) if real else str(r.choice([0, 1, 2, 5, -1, 77, 255, 1000, 65537]))


def value(names, real, depth=0):
    """A number made from leaves of its own kind, so no conversion can overflow."""
    own = [path for path, other in names if other == real]
    x = r.random()
    if depth > 2 or x < .55:
        return r.choice(own) if own and r.random() < .8 else number(real)
    a, b = value(names, real, depth + 1), value(names, real, depth + 1)
    if x < .8:
        return f'({a} {r.choice("+-" if real else "+-&|^")} {b})'
    if x < .9:
        return f'({value(names, False, depth + 1)} ? {a} : {b})'
    if real:
        return f'({value(names, False, depth + 1)} & 15)'
    return f'({value(names, True, depth + 1)} < {value(names, True, depth + 1)})'


def initial(kind, names):
    """An initializer for the whole of a value, or only for its first members."""
    if isinstance(kind, Scalar):
        text = value(names, kind.real)
        return f'{{{text}}}' if r.random() < .1 else text
    items = [kind.item] * kind.count if isinstance(kind, Array) else kind.members[:1] if kind.union else kind.members
    if r.random() < .3:
        items = items[:r.randint(1, len(items))]
    return '{' + ', '.join(initial(item, names) for item in items) + '}'


def same(kind, variables):
    return [name for name, other in variables if other is kind]


def function(k):
    fixed = [parameter() for _ in range(r.choice([0, 1, 2, 3, 5, 9, 14]))]
    extra = [parameter() for _ in range(r.randint(1, 8))] if fixed and r.random() < .25 else []
    # A narrow argument arrives promoted, and a float as a double.
    extra = [Scalar('double' if t.name == 'float' else 'int')
             if isinstance(t, Scalar) and t.name not in ('int', 'unsigned', 'long', 'unsigned long', 'double', 'long double')
             else t for t in extra]
    result = parameter()
    variables = [(f'p{i}', t) for i, t in enumerate(fixed)]
    head = f'{result.declare(f"f{k}")}({", ".join([t.declare(n) for n, t in variables] + ["..."] * bool(extra)) or "void"})'
    body = []
    if extra:
        body.append(f'__builtin_va_list list; __builtin_va_start(list, p{len(fixed) - 1});')
        for i, t in enumerate(extra):
            body.append(f'{t.declare(f"e{i}")} = __builtin_va_arg(list, {t.name});')
            variables.append((f'e{i}', t))
        body.append('__builtin_va_end(list);')
    names = [leaf for name, t in variables for leaf in t.leaves(name)]
    for i in range(r.randint(0, 3)):
        kind = r.choice([result, parameter()])
        others = same(kind, variables)
        whole = others and not isinstance(kind, Scalar) and r.random() < .4
        body.append(f'{kind.declare(f"v{i}")} = {r.choice(others) if whole else initial(kind, names)};')
        variables.append((f'v{i}', kind))
        names += kind.leaves(f'v{i}')
    for _ in range(r.randint(0, 3)):
        if names:
            path, real = r.choice(names)
            body.append(f'{path} {r.choice(["=", "+=", "-="])} {value(names, real)};')
    if isinstance(result, Scalar):
        answer = value(names, result.real)
    else:
        others = same(result, variables)
        if not others:
            body.append(f'{result.declare("z")} = {initial(result, names)};')
            others = ['z']
        answer = r.choice(others)
        if r.random() < .4:
            answer = f'{value(names, False)} ? {answer} : {r.choice(others)}'
    return result, fixed + extra, head, f'{head} {{\n  ' + '\n  '.join([*body, f'return {answer};']) + '\n}\n'


def show(kind, name):
    return ' '.join(f'printf("%.20Lg ", (long double){path});' if real else f'printf("%ld ", (long){path});'
                    for path, real in kind.leaves(name)) + ' printf("\\n");'


functions = [function(k) for k in range(r.randint(2, 7))]
print('int printf(const char *, ...);')
for record in records:
    print(record.define())
print('#if defined CALLER || defined CALLEE\n#define SIDE\n#else\n#define SIDE static\n#endif')
for _, _, head, _ in functions:
    print(f'SIDE {head};')
print('#ifndef CALLER')
for *_, text in functions:
    print('SIDE ' + text)
print('#endif\n#ifndef CALLEE\nint main(void) {')
for k, (result, kinds, _, _) in enumerate(functions):
    for lap in range(r.choice([1, 1, 2])):
        print('  {')
        arguments = []
        for i, t in enumerate(kinds):
            if isinstance(t, Scalar) and r.random() < .5:
                arguments.append(f'({t.name}){number(t.real)}')
            else:
                print(f'    {t.declare(f"a{i}")} = {initial(t, [])};')
                arguments.append(f'a{i}')
        call = f'f{k}({", ".join(arguments)})'
        leaves = [(path, real) for path, real in result.leaves('') if '[' not in path]
        if leaves and not isinstance(result, Scalar) and r.random() < .3:
            path, real = r.choice(leaves)
            print(f'    {"long double" if real else "long"} x = {call}{path}; {show(Scalar("double" if real else "long"), "x")}')
        else:
            print(f'    {result.declare("x")} = {call}; {show(result, "x")}')
        for i, t in enumerate(kinds):
            if f'a{i}' in arguments and not isinstance(t, Scalar):
                print('    ' + show(t, f'a{i}'))
        print('  }')
print('  return 0;\n}\n#endif')
