#!/usr/bin/env python3
"""
Regenerates `tests/differential/corpus/` (VELO-SPEC-038, M35).

Extracts every self-contained VELO program embedded in the Stage 0 Rust test suites
(`tests/**/*.rs`, raw strings `r#"..."#` and plain strings containing `fn main`) into
standalone `.velo` files. The corpus mixes valid programs and intentionally invalid
ones; `differential_diagnostics.rs` runs each file through Stage 0 (`velo check`) and
the self-hosted `veloc check` and compares the error codes they report.

Programs using `import` are skipped (they need sibling module files). File names are
`<test-file>_<sha256-prefix>.velo`, so regeneration is deterministic and idempotent.

Usage (from the repository root):
    python3 tests/differential/generate_corpus.py
"""

import glob
import hashlib
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "tests", "differential", "corpus")

RAW = re.compile(r'r(#+)"(.*?)"\1', re.S)
PLAIN = re.compile(r'"((?:[^"\\]|\\.)*fn main(?:[^"\\]|\\.)*)"', re.S)


def programs(text):
    for m in RAW.finditer(text):
        yield m.group(2)
    for m in PLAIN.finditer(text):
        yield bytes(m.group(1), "utf-8").decode("unicode_escape")


def main():
    os.makedirs(OUT, exist_ok=True)
    for old in glob.glob(os.path.join(OUT, "*.velo")):
        os.remove(old)
    seen = set()
    count = 0
    for path in sorted(glob.glob(os.path.join(ROOT, "tests", "**", "*.rs"), recursive=True)):
        with open(path, encoding="utf-8") as fh:
            text = fh.read()
        base = os.path.splitext(os.path.basename(path))[0]
        for prog in programs(text):
            if "fn " not in prog or "import " in prog:
                continue
            digest = hashlib.sha256(prog.encode("utf-8")).hexdigest()[:10]
            if digest in seen:
                continue
            seen.add(digest)
            with open(os.path.join(OUT, f"{base}_{digest}.velo"), "w", encoding="utf-8") as fh:
                fh.write(prog)
            count += 1
    print(f"wrote {count} programs to {os.path.relpath(OUT, ROOT)}")


if __name__ == "__main__":
    main()
