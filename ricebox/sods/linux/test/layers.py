"""Unprivileged round trip with erofs-utils. Only this test concatenates the layers."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from merge import merge


def pack(path):
    image = path.with_suffix('.erofs')
    subprocess.run(['mkfs.erofs', '-b4096', '-T0', '-x-1', '-E', 'noinline_data',
                    image, path], check=True, stdout=subprocess.DEVNULL)
    return image


with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    base, app = root/'base', root/'app'
    for layer in (base, app):
        (layer/'dir').mkdir(parents=True)
    (base/'dir/hidden').touch()
    (app/'dir/.wh..wh..opq').touch()
    (app/'dir/new').write_text('ok')
    (base/'gone').touch()
    (app/'.wh.gone').touch()
    (base/'file').write_bytes(b'X' * 8193)
    os.link(base/'file', base/'hard')
    os.link(base/'file', base/'replace')
    (app/'replace').write_text('Y')
    (app/'link').symlink_to('replace')
    layers = [pack(base), pack(app)]
    manifest = root/'merged'
    header, referenced = merge(manifest, layers)
    assert referenced == sum(p.stat().st_size for p in layers)
    assert (manifest/'0000').stat().st_size == header
    for i, path in enumerate(layers, 1):
        assert (manifest/f'{i:04}').samefile(path)
    with (root/'disk').open('wb') as out:
        for part in sorted(manifest.iterdir()):
            with part.open('rb') as inp:
                shutil.copyfileobj(inp, out)
    tree = root/'tree'
    subprocess.run(['fsck.erofs', f'--extract={tree}', root/'disk'], check=True)
    assert sorted(p.name for p in tree.iterdir()) == ['dir', 'file', 'hard', 'link', 'replace']
    assert list((tree/'dir').iterdir()) == [tree/'dir/new']
    assert (tree/'link').read_text() == 'Y'
    assert (tree/'file').read_bytes() == (tree/'hard').read_bytes() == b'X' * 8193
    assert (tree/'hard').samefile(tree/'file')
    (root/'truncated').write_bytes(layers[0].read_bytes()[:-1])
    try:
        merge(root/'invalid', [root/'truncated'])
    except ValueError:
        assert not (root/'invalid').exists()
    else:
        raise AssertionError('truncated layer was accepted')
