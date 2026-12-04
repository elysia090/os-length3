import argparse
import os
from pathlib import Path
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument("--compiler", type=Path, required=True)
args = p.parse_args()
compiler = args.compiler.resolve()
cc = os.environ.get("CC", "gcc")
with tempfile.TemporaryDirectory(prefix="cozaic-pp-test-") as work:
    env = {**os.environ, "LC_ALL": "C"}
    candidate_env = {**env, "PATH": ""}
    flags = ["-E", "-P", "-DVALUE=21", "-x", "c", "-"]
    for source in (b"int preprocessed = VALUE * 2;\n", b"int preprocessed = VALUE * 2;"):
        reference = subprocess.check_output([cc, *flags], cwd=work, env=env, input=source)
        observed = subprocess.check_output([compiler, *flags], cwd=work, env=candidate_env, input=source)
        assert observed == reference == b"int preprocessed = 21 * 2;\n"
    for av, data, reason in (
        (["-E", "-x", "c", "-"], b"int a;\n", b"-E requires -P"),
        (["-E", "-P", "-"], b"int a;\n", b"standard input requires -x c"),
        (["-E", "-P", "-x", "c", "-"], b'#include "unknown.h"\n', b"standard input cannot request local headers"),
        (["-E", "-P", "-x", "c", "-", "-D=1"], b"int a;\n", b"invalid command-line macro definition"),
    ):
        result = subprocess.run([compiler, *av], cwd=work, env=candidate_env, input=data, capture_output=True)
        assert result.returncode and not result.stdout and reason in result.stderr, result
    args = ["-E", "-P", "-x", "c", "-", "-DF=1+2"]
    data = b"int a = F;\n"
    reference = subprocess.check_output([cc, *args], cwd=work, env=env, input=data)
    observed = subprocess.check_output([compiler, *args], cwd=work, env=candidate_env, input=data)
    assert observed == reference == b"int a = 1+2;\n"
    assert not list(Path(work).iterdir()), "preprocessing must not publish object files"
print("Narrow -E -P -D on stdin matched the GCC reference and never spawned it")
