#!/usr/bin/env python3
"""Preprocess random sources with Cozaic and a reference compiler and compare
the tokens, or that both refuse.

    python3 directives.py --cozaic PATH [--cc cc] [--first N] [--count N] [--keep DIR]

A source defines macros that call each other and themselves, stringize, paste
and forward variable arguments, tests them in nested conditions, includes
guarded and repeated files, and is written with splices, trigraphs, comments
and line ends at any place a token allows.
"""
import argparse
import concurrent.futures
import os
import pathlib
import random
import re
import subprocess
import sys
import tempfile

TOKEN = re.compile(r'''
    /\*[\s\S]*?\*/ | //.* | (?:u8|[uUL])?"(?:\\.|[^"\\\n])*" | (?:[uUL])?'(?:\\.|[^'\\\n])*'
  | \.?[0-9](?:[eEpP][+-]|[\w.])* | [A-Za-z_]\w*
  | \.\.\. | <<= | >>= | -> | \+\+ | -- | << | >> | <= | >= | == | != | && | \|\| | \#\#
  | [-+*/%&|^]= | \S''', re.X)


def tokens(text):
    """Cozaic leaves comments for its compiler, which skips them."""
    return [t for t in TOKEN.findall(text) if t[:2] not in ('/*', '//')]


def first_difference(a, b):
    at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
    return f'token {at}: {" ".join(a[max(0, at - 4):at + 5])}  |  {" ".join(b[max(0, at - 4):at + 5])}'


WORDS = ['alpha', 'beta', 'x', 'yy', 'value', 'if', 'L', 'u', 'e1', '_t']
SIGNS = ['+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>', '<', '>', '<=', '==', '!=', '&&', '||', '!', '~', '?', ':',
         '=', '+=', '->', '.', '++', '--', ';', '[', ']', '...', '<<=']
NUMBERS = ['0', '1', '2', '7', '10u', '0x1F', '3ul', '1e', '2.5e+3', '.5', '0b', '08x']
TRIGRAPHS = {'#': '??=', '[': '??(', ']': '??)', '^': "??'", '{': '??<', '}': '??>', '|': '??!', '~': '??-', '\\': '??/'}


class Source:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.macros, self.out, self.files = {}, [], {}
        self.names = [f'M{i}' for i in range(self.r.randrange(3, 12))]

    def plain(self):
        r = self.r
        kind = r.randrange(10)
        if kind < 4: return r.choice(WORDS)
        if kind < 6: return r.choice(NUMBERS)
        if kind < 9: return r.choice(SIGNS)
        return r.choice(['"s"', '"a\\"b"', "'c'", "'\\''", '"??"', 'L"w"', '"\\\\"'])

    def argument(self, depth):
        r, out = self.r, []
        for _ in range(r.choice([0, 1, 1, 2, 4])):
            kind = r.randrange(6)
            if kind == 0: out += ['(', *self.argument(depth + 1), *([','] if r.random() < .5 else []), ')']
            elif kind == 1 and depth < 3: out += self.use(depth + 1)
            else: out.append(self.plain())
        return out

    def use(self, depth=0):
        """A macro's name, mostly with the arguments it asks for."""
        r, name = self.r, self.r.choice(self.names)
        shape = self.macros.get(name)
        if not shape or r.random() < .1: return [name]
        parameters, variable = shape
        count = len(parameters) + (r.randrange(1, 4) if variable else 0)
        if r.random() < .02: count += 1
        out = [name, '(']
        for k in range(count): out += ([','] if k else []) + self.argument(depth)
        return out + ([')'] if r.random() < .995 else [])

    def body(self, parameters, variable):
        r, out = self.r, []
        named = parameters + (['__VA_ARGS__'] if variable else [])
        for _ in range(r.choice([0, 1, 2, 3, 5, 8])):
            kind = r.randrange(9)
            if kind < 3 and named: out.append(r.choice(named))
            elif kind == 3 and named: out += ['#', r.choice(named)]
            # GCC lets a comma stand before pasted variable arguments.
            elif kind == 4: out += [r.choice([*parameters, 'x', 'M', '1']), '##', r.choice([*parameters, 'yy', '2', '1'])]
            elif kind == 5: out.append(r.choice(self.names))
            elif kind == 6: out += self.use(2)
            else: out.append(self.plain())
        return out

    def define(self):
        r, name = self.r, self.r.choice(self.names)
        if name in self.macros: self.line(['#', 'undef', name])
        if r.random() < .4:
            self.macros[name] = None
            text = ['#', 'define', name, '\0', *self.body([], False)]
        else:
            parameters = ['a', 'b', 'x', 'yy'][:r.randrange(4)]
            variable = r.random() < .3
            self.macros[name] = parameters, variable
            listed = [t for p in [*parameters, *(['...'] if variable else [])] for t in (',', p)][1:]
            text = ['#', 'define', name, '\1(', *listed, ')', *self.body(parameters, variable)]
        self.line(text)
        if r.random() < .1: self.line(text, plain=True)

    def test(self, depth=0, inside=False):
        """An expression of #if. Division and shifts stay defined. Inside a
        call, GCC also expands the name that `defined` asks for."""
        r = self.r
        kind = r.randrange(5 if depth > 3 else 14)
        if kind < 2 or inside and kind < 4: return [r.choice(['0', '1', '2', '3u', '0x10', '077', '5L', '-1', "'a'", "'\\n'", '4294967296', '18446744073709551615u'])]
        if kind == 2: return [r.choice(['defined', '!defined']), r.choice(self.names)]
        if kind == 3: return ['defined', '(', r.choice(self.names), ')']
        if kind == 4: return [r.choice([n for n in self.names if n not in self.macros] or ['none'])]
        if kind == 5: return [r.choice(['!', '-', '~', '+']), '(', *self.test(depth + 1, inside), ')']
        if kind == 6: return ['(', *self.test(depth + 1, inside), '?', *self.test(depth + 1, inside), ':', *self.test(depth + 1, inside), ')']
        if kind == 7: return ['(', '(', *self.test(depth + 1, inside), '&', '0xffff', ')', r.choice(['<<', '>>']), str(r.randrange(20)), ')']
        if kind == 8: return ['(', *self.test(depth + 1, inside), ')', r.choice(['/', '%']), str(r.randrange(1, 9))]
        if kind == 9: return ['ARITH', '(', *self.test(depth + 1, True), ',', *self.test(depth + 1, True), ')']
        if kind == 10: return ['0', '&&', '(', '1', '/', '0', ')'] if r.random() < .5 else ['1', '||', '(', '1', '%', '0', ')']
        return ['(', *self.test(depth + 1, inside), r.choice(['+', '-', '*', '<', '>', '<=', '>=', '==', '!=', '&', '|', '^', '&&', '||']),
                *self.test(depth + 1, inside), ')']

    def space(self, directive):
        r = self.r
        kind = r.randrange(24)
        if kind == 0: return ' /* note */ '
        if kind == 1: return ' /* one\n   two " \' */ '
        if kind == 2: return ' \\\n '
        if kind == 3: return '\t'
        if kind == 4 and not directive: return '\n'
        if kind == 5 and not directive: return ' // rest " of\n'
        if kind == 6: return ' /**/ '
        return ' '

    def line(self, tokens, plain=False):
        r, text, directive = self.r, '', tokens[0] == '#'
        for k, t in enumerate(tokens):
            if t == '\0': text += ' '; continue
            if t == '\1(': text += '('; continue
            if not plain:
                if r.random() < .03 and t in TRIGRAPHS: t = TRIGRAPHS[t]
                elif r.random() < .03 and len(t) > 1 and '?' not in t:
                    at = r.randrange(1, len(t)); t = t[:at] + r.choice(['\\\n', '??/\n']) + t[at:]
            text += ('' if k == 0 else ' ' if plain else self.space(directive)) + t
        self.out.append(text if plain or not directive else r.choice(['', '', ' ', '/* lead */']) + text)

    def block(self, depth=0):
        r = self.r
        for _ in range(r.randrange(2, 7)):
            kind = r.randrange(12)
            if kind < 4: self.define()
            elif kind == 4 and self.macros:
                name = r.choice(list(self.macros)); del self.macros[name]; self.line(['#', 'undef', name])
            elif kind == 5: self.line(['#'])
            elif kind == 6 and self.files: self.line(['#', 'include', f'"{r.choice(list(self.files))}"'], plain=True)
            elif kind < 9 and depth < 4: self.condition(depth)
            else:
                for _ in range(r.randrange(1, 4)): self.line([*self.argument(0), *self.use(), *self.argument(0)] or ['x'])

    def condition(self, depth):
        r = self.r
        kept = dict(self.macros)
        first = r.randrange(3)
        self.line(['#', 'if', *self.test()] if first == 0 else ['#', r.choice(['ifdef', 'ifndef']), r.choice(self.names)])
        for arm in range(r.randrange(1, 4)):
            last = arm and r.random() < .5
            if arm: self.line(['#', 'else'] if last else ['#', 'elif', *self.test()])
            self.line(['arm', str(arm)], plain=True)
            if r.random() < .3: self.out.append(r.choice(["#unknown rest", '#if garbage (\n#endif', '#define', '#include <none>']) if r.random() < .05 else 'quiet')
            self.block(depth + 1)
            self.macros = dict(kept)
            if last: break
        self.line(['#', 'endif'])
        # Which arm was taken is not known here.
        for name in self.names: self.line(['#', 'undef', name], plain=True)
        self.macros = {}

    def write(self):
        r = self.r
        self.out = ['#define ARITH(p, q) ((p) + (q) * 3)']
        main = self.out
        for k in range(r.randrange(3)):
            self.out = []
            guard = f'GUARD_{k}'
            style = r.randrange(3)
            if style == 0: self.out += [f'#ifndef {guard}', f'#define {guard}']
            if style == 1: self.out.append('#pragma once')
            self.line(['file', str(k), *self.use()], plain=True)
            if style == 0: self.out.append('#endif')
            self.files[f'part{k}.h'] = self.out
        self.out = main
        self.block()
        files = {'unit.c': self.out, **self.files}
        end = r.choice(['\n', '\n', '\n', '\r\n'])
        return {name: ('\n'.join(lines) + '\n').replace('\n', end) for name, lines in files.items()}


def check(seed, options, directory):
    base = pathlib.Path(directory) / str(seed)
    base.mkdir()
    for name, text in Source(seed).write().items(): (base / name).write_text(text, newline='')
    def run(command):
        return subprocess.run([*command, '-E', '-P', 'unit.c'], cwd=base, capture_output=True, text=True, timeout=20)
    wanted = run([options.cc, '-std=c17', '-pedantic-errors', '-Wno-expansion-to-defined'])
    given = run([options.cozaic])
    def fail(what, detail): return seed, what, detail
    if given.returncode not in (0, 1): return fail('crashed', str(given.returncode))
    if wanted.returncode and given.returncode: outcome = 'refused by both'
    elif wanted.returncode: return fail('accepted', wanted.stderr)
    elif given.returncode: return fail('refused', given.stderr)
    else:
        a, b = tokens(wanted.stdout), tokens(given.stdout)
        if a != b: return fail('different', first_difference(a, b))
        outcome = 'same'
    for file in base.iterdir(): file.unlink()
    base.rmdir()
    return seed, outcome, ''


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--cozaic', required=True, type=pathlib.Path)
    parser.add_argument('--cc', default='cc')
    parser.add_argument('--first', type=int, default=1)
    parser.add_argument('--count', type=int, default=1000)
    parser.add_argument('--keep', help='keep the files of every source that fails here')
    options = parser.parse_args()
    options.cozaic = options.cozaic.resolve()
    tally, failed = {}, 0
    with tempfile.TemporaryDirectory() as temporary:
        directory = options.keep or temporary
        os.makedirs(directory, exist_ok=True)
        with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
            for seed, outcome, detail in pool.map(lambda s: check(s, options, directory), range(options.first, options.first + options.count)):
                tally[outcome] = tally.get(outcome, 0) + 1
                if outcome not in ('same', 'refused by both'):
                    failed += 1
                    print(f'source {seed}: {outcome}: {detail.strip()[:300]}')
    print(', '.join(f'{count} {outcome}' for outcome, count in sorted(tally.items())))
    return failed != 0


if __name__ == '__main__':
    sys.exit(main())
