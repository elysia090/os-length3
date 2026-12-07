#!/usr/bin/env python3
"""C17 source phases through native artifacts and the existing Worker."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


parser = argparse.ArgumentParser(description=__doc__)
for option in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--'+option, type=Path, required=True)
args = parser.parse_args()
co, old, root, out = (getattr(args, attr).resolve() for attr in
                      ('compiler', 'baseline', 'reference_root', 'results'))
out.mkdir(parents=True, exist_ok=True)
env = {k: v for k, v in os.environ.items() if k not in (
    'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES')}
env.update(LC_ALL='C', SOURCE_DATE_EPOCH='1700000000')
strict = {**env, 'PATH': ''}
gcc = root/'usr/bin/gcc'
target = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), f'-B{root}/usr/libexec/gcc/{target}/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
pp = ['-E', '-P', 'unit.c']
obj = ['-c', '-MMD', 'unit.c']
manifest = {'objects': [], 'preprocessed': [], 'rejects': []}


def run(command, cwd, status=0, settings=env):
    result = subprocess.run(command, cwd=cwd, env=settings, capture_output=True, timeout=20)
    assert result.returncode == status, (command, result.returncode, result.stdout, result.stderr)
    if status:
        assert not result.stdout, (command, result.stdout)
    return result


def write(cwd, files):
    for path, data in files.items():
        to = cwd/path
        to.parent.mkdir(parents=True, exist_ok=True)
        to.write_bytes(data)


def to_worker(files):
    return [[name, data.decode('ascii')] for name, data in files.items()]


def physical_site(file, data, at):
    return dict(file=file, line=data[:at].count(b'\n')+1, column=at-data.rfind(b'\n', 0, at))


def stamp(path):
    st = path.stat()
    return path.read_bytes(), st.st_ino, st.st_mtime_ns


def save_object(name, files, cwd):
    binary = name+'.o'
    (out/binary).write_bytes((cwd/'unit.o').read_bytes())
    manifest['objects'].append(dict(name=name, files=to_worker(files), object=binary, dependencies=list(files)))


def save_text(name, files, text, offsets=(), locations=()):
    manifest['preprocessed'].append(dict(name=name, files=to_worker(files), text=text.decode('ascii'),
        dependencies=list(files), offsets=list(offsets), locations=list(locations)))


def reject(name, files, cwd, file, at, reason, held):
    write(cwd, files)
    diag = physical_site(file, files[file], at)
    expected = f'{file}:{diag["line"]}:{diag["column"]}: error: {reason}\n'.encode()
    for flags in (pp, obj):
        actual = run([co, *flags], cwd, 1, strict)
        assert actual.stderr == expected, (name, actual.stderr, expected)
        assert [stamp(cwd/f) for f in ('unit.o', 'unit.d')] == held
    manifest['rejects'].append(dict(name=name, files=to_worker(files), diagnostic={**diag, 'reason': reason}))


# For these ASCII witnesses, compare the whole output with trivia removed.
# Treat a quoted spelling, a pp-number and every multibyte punctuator as
# atoms, so a false join or a split cannot pass a whitespace comparison.
tok = re.compile(
    rb'(?:u8|[LuU])?"(?:[^"\\\n]|\\.)*"|[LuU]?\'(?:[^\'\\\n]|\\.)*\'|'
    rb'/\*[\s\S]*?\*/|//[^\n]*|'
    rb'[A-Za-z_][A-Za-z_0-9]*|(?:[0-9]|\.[0-9])(?:[EePp][+-]|[A-Za-z0-9_.])*|'
    rb'%:%:|<<=|>>=|\.\.\.|->|\+\+|--|<<|>>|<=|>=|==|!=|&&|\|\||'
    rb'[+\-*/%&^|]=|##|<:|:>|<%|%>|%:|\S'
)


def tokens(text):
    return [t for t in tok.findall(text) if not t.startswith((b'/*', b'//'))]


assert run([gcc, '-dumpmachine'], out).stdout == target.encode()+b'\n'
assert run([gcc, '-dumpfullversion'], out).stdout == b'16.2.0\n'
canonical = (b'#define PICK(x) (x)\n'
             b"#if ('\\n' == 10) && ((1 ^ 5) | (1 & ~1)) == 4\n"
             b'int probe(void){int a[2];a[0]=PICK(27);/* keep */return a[0];}\n'
             b'#else\nint probe(void){return 0;}\n#endif\n')
encode = dict(zip(b'#\\^[]|{}~', b"=/'()!<>-"))
encoded = b''.join(b'??'+bytes([encode[c]]) if c in encode else bytes([c]) for c in canonical)
assert all(b'??'+bytes([code]) in encoded for code in encode.values())
header = 'local/value.h'
driver = b'int probe(void); int main(void){return probe()!=27;}\n'
count = 0
with tempfile.TemporaryDirectory(prefix='cozaic-c1-') as scratch:
    cwd = Path(scratch)
    (cwd/'driver.c').write_bytes(driver)
    for label, eol in (('lf', b'\n'), ('crlf', b'\r\n')):
        original = canonical.replace(b'\n', eol)
        write(cwd, {'unit.c': original})
        baseline = run([old, *pp], cwd, settings=strict).stdout
        run([old, *obj], cwd, settings=strict)
        object_bytes = (cwd/'unit.o').read_bytes()
        raw = encoded.replace(b'\n', eol)
        files = {'unit.c': raw}
        write(cwd, files)
        assert run([co, *pp], cwd, settings=strict).stdout == baseline
        assert tokens(run([*ref, *pp], cwd).stdout) == tokens(baseline)
        run([co, *obj], cwd, settings=strict)
        assert (cwd/'unit.o').read_bytes() == object_bytes
        assert (cwd/'unit.d').read_bytes() == b'unit.o: unit.c\n'
        save_object(label+'-trigraphs', files, cwd)
        run([*ref, '-c', 'unit.c', '-o', 'gcc.o'], cwd)
        for name in ('unit', 'gcc'):
            exe = cwd/(name+'-check')
            run([*ref, '-static', '-no-pie', 'driver.c', name+'.o', '-o', exe], cwd)
            run([exe], cwd)

        # Insert a trigraph-derived splice at each byte boundary of the
        # plain program. CRLF is a single physical line-ending sequence.
        chosen = {original.index(x)+1 for x in (b'PICK', b'\\n', b'&&', b'27', b'probe', b'/*', b'*/')}
        for at in range(len(original)):
            if at and original[at-1:at+1] == b'\r\n':
                continue
            data = original[:at]+b'??/'+eol+original[at:]
            files = {'unit.c': data}
            write(cwd, files)
            assert run([co, *pp], cwd, settings=strict).stdout == baseline, (label, at)
            assert tokens(run([*ref, *pp], cwd).stdout) == tokens(baseline), (label, at)
            run([co, *obj], cwd, settings=strict)
            assert (cwd/'unit.o').read_bytes() == object_bytes, (label, at)
            if at in chosen:
                save_object(label+'-trigraph-splice-'+str(at), files, cwd)
            count += 1

        root_file = (b'/* #include "never.h"\n*/ %: /* gap\n*/ inclu??/\nde /* gap\n*/ "local/value.h"\n'
                     b'??=if /* gap\n*/ defined /* gap\n*/ (VALUE)\n'
                     b'int probe(void) ??< return VALUE; ??>\n'
                     b'%:else /* #else\n hidden */\nint probe(void){return 0;}\n%:endif /* gap\n*/\n')
        leaf = (b'??=pragma /* #undef\n*/ once\n'
                b'%:define /* gap\n*/ VALUE /* gap\n*/ 2??/\n7 /* #include "never.h"\n*/\n')
        files = {'unit.c': root_file.replace(b'\n', eol), header: leaf.replace(b'\n', eol)}
        write(cwd, files)
        actual = run([co, *pp], cwd, settings=strict).stdout
        assert tokens(actual) == tokens(run([*ref, *pp], cwd).stdout)
        run([co, *obj], cwd, settings=strict)
        assert (cwd/'unit.d').read_bytes() == b'unit.o: unit.c local/value.h\n'
        run([*ref, '-static', '-no-pie', 'driver.c', 'unit.o', '-o', 'header-check'], cwd)
        run([cwd/'header-check'], cwd)
        save_object(label+'-directive-comments', files, cwd)
        offsets = [actual.index(b'{'), actual.index(b'27'), actual.index(b';', actual.index(b'27'))]
        data = files['unit.c']
        sites = [physical_site('unit.c', data, data.index(mark)) for mark in (b'??<', b'VALUE;', b';')]
        save_text(label+'-original-offsets', files, actual, offsets, sites)

        # Leading trivia is inspected for directive dispatch; ordinary
        # lines must still preserve locations and compact each comment once.
        decorated = (b'   // #define VALUE 0\n#define VALUE 27\n'
                     b'  /* #undef VALUE\n*/ \t /**/ int front(void){return VALUE;}\n'
                     b'  /* last */  // /* not an open block\n').replace(b'\n', eol)
        write(cwd, {'unit.c': b'int front(void){return 27;}\n'})
        run([old, *obj], cwd, settings=strict)
        expected = (cwd/'unit.o').read_bytes()
        files = {'unit.c': decorated}
        write(cwd, files)
        text = run([co, *pp], cwd, settings=strict).stdout
        assert text == run([old, *pp], cwd, settings=strict).stdout
        run([co, *obj], cwd, settings=strict)
        assert (cwd/'unit.o').read_bytes() == expected
        save_object(label+'-ordinary-leading-trivia', files, cwd)
        save_text(label+'-ordinary-leading-trivia', files, text,
                  [text.index(b'front')], [physical_site('unit.c', decorated, decorated.index(b'front'))])

    # Overlaps are consumed from the original stream. A pair formed by
    # phase 2 is never consumed as a phase-1 trigraph.
    data = (b'#define Q "x?\\\n?=y"\n#define OVER "a????-b"\nQ OVER\n'
            b'// newline from two physical backslashes: \\\\\n\nkept\n')
    write(cwd, {'unit.c': data})
    want = [b'"x??=y"', b'"a??~b"', b'kept']
    text = run([co, *pp], cwd, settings=strict).stdout
    assert tokens(text) == tokens(run([*ref, *pp], cwd).stdout) == want
    save_text('phase-order', {'unit.c': data}, text)

    # Comments inside arguments are a single gap. A marker after an
    # ordinary token stays on the same preprocessing line.
    data = (b'#define STR(x) #x\n#define L 7\n#define u8 8\n'
            b'# /* null\n*/\n%: /* null */\n'
            b"STR(a /* \\n here\n*/ b) L'a' u8\"valid\"\n"
            b'a /* text\n*/ #define UNBOUND 5\nUNBOUND\n%:%: keep\n')
    write(cwd, {'unit.c': data})
    text = run([co, *pp], cwd, settings=strict).stdout
    assert tokens(text) == tokens(run([*ref, *pp], cwd).stdout)
    assert tokens(text)[:3] == [b'"a b"', b"L'a'", b'u8"valid"'] and tokens(text)[-3:] == [b'UNBOUND', b'%:%:', b'keep']
    save_text('pp-token-boundaries', {'unit.c': data}, text)

    # The C17 splice requires adjacency to the newline. A backslash
    # followed by spaces remains inside this single-line comment.
    data = b'// backslash then space \\ \nkept\n'
    write(cwd, {'unit.c': data})
    assert run([co, *pp], cwd, settings=strict).stdout == data

    # Splicing inside UCN spellings cannot turn a suffix or a part of a
    # pp-number into a macro name. Preserve the spelling in -E output.
    data = (b'#define WORD 77\n#define ARG(x) x \\u03B1\n#define ESC u03B1\n'
            b'WORD\\u03??/\nB1 1\\u03??/\nB1WORD WORD\nARG(7) \\ESC\n'
            b'1\\u03??/\nBE+WORD 1\\U000003BE-WORD\n')
    write(cwd, {'unit.c': data})
    text = run([co, *pp], cwd, settings=strict).stdout
    assert text.strip() == (b'WORD\\u03B1 1\\u03B1WORD 77\n7 \\u03B1 \\ u03B1\n'
                            b'1\\u03BE+77 1\\U000003BE-77')
    save_text('ucn-boundaries', {'unit.c': data}, text)

    held = [stamp(cwd/n) for n in ('unit.o', 'unit.d')]
    for label, eol in (('lf', b'\n'), ('crlf', b'\r\n')):
        for name, data, mark, reason in (
            ('terminal-trigraph-splice', b'#include "missing.h"\n??/\n', b'??/',
             'line splicing requires a continued line'),
            ('input-before-include', b'#include "missing.h"\n??/\n??< \0\n', b'\0',
             'source must be non-NUL ASCII'),
            ('unclosed-active-comment', b'%:if 1 /* opening\n%:endif\n', b'/*',
             'unterminated block comment in source file'),
            ('line-error-priority', b'int n=__VA_ARGS__; /* unterminated\n', b'/*',
             'unterminated block comment in source file'),
            ('unclosed-skipped-comment', b'%:if 0\n??/\n /* opening\n%:endif\n', b'/*',
             'unterminated block comment in source file'),
            ('moved-operand', b'??=if 1 ??\' /* gap\n*/ )\n%:endif\n', b')',
             'expected conditional operand'),
        ):
            text = data.replace(b'\n', eol)
            reject(label+'-'+name, {'unit.c': text}, cwd, 'unit.c', text.index(mark), reason, held)

(out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print(f'PASS nine trigraphs, {count} derived LF/CRLF splice boundaries, comment framing, UCNs and physical diagnostics')
