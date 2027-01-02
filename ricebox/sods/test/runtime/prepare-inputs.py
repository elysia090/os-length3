#!/usr/bin/env python3
"""Authenticate the published Linux archive and emit only the declared test inputs."""
from pathlib import Path
import hashlib
import json
import subprocess
import sys
import tarfile

archive = Path(sys.argv[1])
output = Path(sys.argv[2])
if output.exists():
    raise SystemExit('output must not exist')
with archive.open('rb') as source:
    digest = hashlib.file_digest(source, 'sha256').hexdigest()
if archive.stat().st_size != 115302848 or digest != 'ec84d6a4f34359f322726e323e294b03987a19b1aa544563c846ca1a83060ee3':
    raise SystemExit('archive identity mismatch')
pins = {
    'root/usr/bin/bash': ('bash', 0o755, 'b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f'),
    'root/usr/bin/busybox': ('busybox', 0o755, '5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63'),
    'root/etc/passwd': ('passwd', 0o644, '5c9c1e08e165816c0bdf4506b586c4012e831b86855e0589e09f08a5998edec7'),
}
children = {'bin', 'include', 'lib', 'libexec', 'sbin', 'share', 'x86_64-alpine-linux-musl'}
found, observed = {}, set()
with subprocess.Popen(['zstd', '-dc', str(archive)], stdout=subprocess.PIPE) as process:
    with tarfile.open(fileobj=process.stdout, mode='r|') as stream:
        for member in stream:
            name = member.name.removeprefix('./').rstrip('/')
            if name.startswith('root/usr/') and '/' not in name[len('root/usr/'):]:
                child = name[len('root/usr/'):]
                if child in observed or child not in children or not member.isdir():
                    raise SystemExit('unexpected /usr namespace')
                observed.add(child)
            if name not in pins:
                continue
            if name in found or not member.isfile() or member.mode != pins[name][1]:
                raise SystemExit('input member type, mode or uniqueness mismatch')
            value = stream.extractfile(member).read()
            if hashlib.sha256(value).hexdigest() != pins[name][2]:
                raise SystemExit('input member identity mismatch')
            found[name] = value
    if process.wait() != 0:
        raise SystemExit('archive decompression failed')
if set(found) != set(pins) or observed != children:
    raise SystemExit('missing input or directory declaration')
rows = [{'path': '/usr', 'mode': 0o755, 'complete': True}]
rows += [{'path': '/usr/' + p, 'mode': 0o755} for p in sorted(children)]
rows += [{'path': '/usr/bin/bash', 'mode': 0o755, 'size': len(found['root/usr/bin/bash'])},
         {'path': '/etc', 'mode': 0o755},
         {'path': '/etc/passwd', 'mode': 0o644, 'bytes': list(found['root/etc/passwd'])}]
namespace = json.dumps(rows, separators=(',', ':')).encode()
if hashlib.sha256(namespace).hexdigest() != '49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23':
    raise SystemExit('declared namespace identity mismatch')
output.mkdir()
for name, value in found.items():
    target = output / pins[name][0]
    target.write_bytes(value)
    if target.name in ('bash', 'busybox'):
        target.chmod(0o700)
(output / 'grants.json').write_bytes(namespace)
print('Verified archive, three members and exact declared namespace')
