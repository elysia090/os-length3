#!/usr/bin/env python3
"""Audit selected current ELF lowering shapes, not whole objects or C equivalence."""

from argparse import ArgumentParser
from pathlib import Path
import json
import os
import re
import subprocess
import tempfile

from elfcheck import read_et_rel, section_bytes

# Operands are decoded at instruction boundaries; ignore addresses, instruction
# scheduling between the selected operations, and all unlisted instructions.
CODE = {
    'fcntl_bits': {
        'fcntl_uint_max': ('mov eax,0xffffffff',),
        'fcntl_directory_mode': ('mov eax,0xf000', 'and eax,ecx', 'mov eax,0x4000'),
    },
    'character_words': {
        'regexp_form_feed': ('mov eax,0xc',),
        'escaped_shift': ('mov eax,0xffffff80', 'sar eax,cl'),
    },
    'enum_words': {
        'dfa_is_fwd': ('mov eax,0x1', 'sete al'),
        'dfa_boundaries': ('mov eax,0x2', 'mov eax,0x1', 'or eax,ecx'),
    },
    'scalar_types': {
        'typedef_signed': ('cdq', 'idiv r8d'),
        'typedef_unsigned': ('xor edx,edx', 'div r8d'),
    },
    'cast_words': {
        'cast_negative': ('setl al',),
        'cast_unsigned_cmp': ('setb al',),
        'cast_logshift': ('shr eax,cl',),
        'cast_arshift': ('sar eax,cl',),
    },
    'lp64_transport': {
        'lp_copy': ('mov DWORD PTR [rbp-0x4],edi', 'mov QWORD PTR [rbp-0x10],rsi',
                    'mov QWORD PTR [rdx],rax', 'mov rax,QWORD PTR [rbp-0x28]'),
        'lp_widen_signed': ('movsxd rax,DWORD PTR [rbp-0x4]',),
        'lp_widen_unsigned': ('mov eax,DWORD PTR [rbp-0x4]',),
        'lp_project': ('mov QWORD PTR [rbp-0x8],rdi', 'mov eax,DWORD PTR [rbp-0x8]'),
        'lp_assignment': ('mov eax,DWORD PTR [rbp-0x8]', 'mov DWORD PTR [rdx],eax'),
        'lp_constant_negative': ('mov rax,0xffffffffffffffff',),
        'lp_receive': ('mov rax,QWORD PTR [rbp+0x10]', 'mov QWORD PTR [rbp-0x30],rax'),
        'lp_forward': ('mov QWORD PTR [rsp+0x30],rax',),
        'lp_inject': ('mov eax,DWORD PTR [rbp-0xc]', 'movsxd rax,DWORD PTR [rbp-0x8]',
                      'movsxd rax,DWORD PTR [rbp-0x8]', 'mov QWORD PTR [rsp+0x30],rax'),
        'lp_project_call': ('mov eax,eax',),
        'lp_widen_call': ('mov eax,eax',),
        'lp_widen_signed_call': ('movsxd rax,eax',),
    },
}
DATA = {
    'character_words': {
        'record_escape': ('.rodata', -1),
        'record_end_record': ('.rodata', 1),
        'record_end_file': ('.rodata', 2),
    },
    'enum_words': {'enum_noent': ('.rodata', 2)},
    'scalar_types': {'typedef_fixed': ('.rodata', -7), 'typedef_mutable': ('.data', 2**32-1)},
    'cast_words': {'cast_touch': ('.data', 9)},
}
PLT32, GOTPCREL = 4, 9
RELOC = {
    'scalar_types': {
        'typedef_extern': (PLT32, 'typedef_provider'), 'typedef_tag': (GOTPCREL, 'typedef_fixed'),
    },
    'cast_words': {name: (GOTPCREL, 'cast_touch') for name in ('cast_global', 'cast_once', 'cast_short')},
    'lp64_transport': {
        **{name: (PLT32, 'lp_peer') for name in ('lp_forward', 'lp_inject', 'lp_project_call')},
        'lp_widen_call': (PLT32, 'lp_peer_word'),
        'lp_widen_signed_call': (PLT32, 'lp_peer_signed_word'),
    },
}
ENV = {**os.environ, 'LC_ALL': 'C'}
INSTRUCTION = re.compile(r'\s*([0-9a-f]+):\t([0-9a-f]{2}(?: [0-9a-f]{2})* *)\t(.+)')


class InstructionMismatch(AssertionError):
    def __init__(self, symbol, expected, decoded):
        super().__init__(f'{symbol}: expected decoded instruction {expected}; found {decoded}')
        self.symbol, self.expected, self.decoded = symbol, expected, decoded


def decode_text(path, text):
    asm = subprocess.check_output(['objdump', '-dw', '-Mintel', '-j', '.text', path],
                                  text=True, env=ENV, timeout=10)
    result = {}
    for line in asm.splitlines():
        if not (match := INSTRUCTION.fullmatch(line)):
            continue
        at, bits, op = match.groups()
        at, bits = int(at, 16), bytes.fromhex(bits)
        assert at not in result and text[at:at+len(bits)] == bits, (path.name, line)
        result[at] = (len(bits), ' '.join(op.split('#', 1)[0].split()))
    return result


def includes(symbol, at, size):
    return symbol['value'] <= at and at+size <= symbol['value']+symbol['size']


def audit(path, profile):
    raw, sections, symbols, relocs = read_et_rel(path)
    sec = {s['name']: s for s in sections}
    assert all(not s['size'] for s in sections if s['type'] in (4, 9) and s['name'] != '.rela.text')
    text = section_bytes(raw, sec['.text'])
    funcs = {s['name']: s for s in symbols if s['bind'] == 1 and s['type'] == 2
             and s['section'] == sec['.text']['index']}
    declared_data = DATA.get(profile, {})
    data = {s['name']: s for s in symbols if s['type'] == 1}
    assert len(data) == sum(s['type'] == 1 for s in symbols) and data.keys() == declared_data.keys()
    for name, (section, value) in declared_data.items():
        target, symbol = sec[section], data[name]
        assert (target['type'], target['flags'] & 7) == (1, 3 if section == '.data' else 2)
        assert (symbol['bind'], symbol['section'], symbol['size']) == (1, target['index'], 4)
        assert symbol['value'] + 4 <= target['size'], name
        start = symbol['value']
        observed = section_bytes(raw, target)[start:start+4]
        assert int.from_bytes(observed, 'little') == value % 2**32, (name, observed.hex())
    if profile == 'enum_words':
        names = {s['name'] for s in symbols}
        assert not names.intersection(('D_FWD', 'D_ANCH', 'F_BOL', 'F_BOT', 'ENOENT', 'NEXT', 'AFTER_BYTE'))

    insns, seen = decode_text(path, text), {}
    for offset, info, addend in relocs:
        kind, symbol = info & 0xffffffff, symbols[info >> 32]
        assert addend == -4 and symbol['bind'] == 1, (profile, offset, kind, symbol)
        # Four-byte fields at the end of E8 rel32 or a REX MOV with RIP
        # displacement. The field must be part of that decoded instruction.
        assert kind in (PLT32, GOTPCREL), (profile, kind)
        width = 5 if kind == PLT32 else 7
        at = offset + 4 - width
        size, op = insns[at]
        assert size == width, (profile, at, op, size)
        if kind == PLT32:
            assert text[at] == 0xe8 and op.startswith('call ') and symbol['section'] == 0
        else:
            assert op.startswith('mov ') and op.endswith(',QWORD PTR [rip+0x0]') and symbol in data.values()
        owners = [name for name, fn in funcs.items() if includes(fn, at, size)]
        assert len(owners) == 1 and owners[0] not in seen, (profile, at, owners)
        seen[owners[0]] = (kind, symbol['name'])
    assert seen == RELOC.get(profile, {}), (profile, seen)

    for name, expected in CODE[profile].items():
        fn = funcs[name]   # Relate decoded evidence to the ELF function symbol, not to a text label.
        body = [op for at, (size, op) in sorted(insns.items()) if includes(fn, at, size)]
        found = iter(body)
        for op in expected:
            if op not in found:
                raise InstructionMismatch(name, op, body)
    return dict(functions=len(CODE[profile]), instructionObservations=sum(map(len, CODE[profile].values())),
                dataSymbols=len(data), relocations=len(relocs))


def verify_mutations(compiler):
    fixture = Path(__file__).resolve().parent.parent / 'headers' / 'fixture'
    count = 0
    for profile, before, after, symbol, expected, substituted in (
        ('fcntl_bits', b'return 037777777777;', b'return 037777777776;',
         'fcntl_uint_max', 'mov eax,0xffffffff', 'mov eax,0xfffffffe'),
        ('cast_words', b'return ((int)x) >> 3;', b'return ((unsigned int)x) >> 3;',
         'cast_arshift', 'sar eax,cl', 'shr eax,cl'),
        ('lp64_transport', b'lp_widen_signed(int x) { return x; }',
         b'lp_widen_signed(int x) { unsigned int v = x; return v; }',
         'lp_widen_signed', 'movsxd rax,DWORD PTR [rbp-0x4]', 'mov eax,DWORD PTR [rbp-0x8]'),
    ):
        with tempfile.TemporaryDirectory(prefix='cozaic-words-mutation-') as d:
            work = Path(d)
            source = (fixture / f'{profile}.c').read_bytes()
            assert source.count(before) == 1, profile
            (work/'local').mkdir()
            header = fixture / 'local' / f'{profile}.h'
            (work/'local'/header.name).write_bytes(header.read_bytes())
            (work/'test.c').write_bytes(source.replace(before, after))
            obj = work/'test.o'
            subprocess.run([compiler, '-c', 'test.c', '-o', 'test.o'], cwd=work, check=True,
                           env={**ENV, 'PATH': ''}, timeout=10)
            try:
                audit(obj, profile)
            except InstructionMismatch as e:
                assert (e.symbol, e.expected) == (symbol, expected) and substituted in e.decoded, str(e)
            else:
                raise AssertionError(f'{profile}: the valid-source mutation passed the shape audit')
            count += 1
    return count


if __name__ == '__main__':
    p = ArgumentParser(description=__doc__)
    p.add_argument('--objects', type=Path, required=True)
    p.add_argument('--compiler', type=Path, help='also recompile valid-source negative controls with the native CLI')
    opts = p.parse_args()
    reports = {profile: audit(opts.objects/f'{profile}.o', profile) for profile in CODE}
    print(json.dumps(dict(objects=reports, rejectedSourceMutations=verify_mutations(opts.compiler.resolve())
                          if opts.compiler else 0)))
