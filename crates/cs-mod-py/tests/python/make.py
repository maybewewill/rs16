"""Runs every program of this folder in real Python and keeps what it prints beside it, for
`tests/python.rs`. Needs Python 3.12 or later:

    python make.py            all programs
    python make.py classes    only those whose name contains "classes"
"""

import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).parent


def main():
    wanted = sys.argv[1:] or [""]
    failed = 0
    for program in sorted(HERE.rglob("*.py")):
        name = program.relative_to(HERE).as_posix()
        if program.name == "make.py" or not any(word in name for word in wanted):
            continue
        done = subprocess.run(
            [sys.executable, "-X", "utf8", "-I", program.name],
            cwd=program.parent, capture_output=True, encoding="utf-8", timeout=60,
        )
        if done.returncode != 0:
            failed += 1
            print(name, "does not run:", done.stderr.strip().splitlines()[-1:])
            continue
        program.with_suffix(".txt").write_text(done.stdout, encoding="utf-8", newline="\n")
    print("Python", sys.version.split()[0], "-", failed, "programs did not run")
    return failed


if __name__ == "__main__":
    sys.exit(main())
