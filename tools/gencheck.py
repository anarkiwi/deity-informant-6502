"""Write or verify a generated source file."""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

# Resolve the checkout's opcode definitions when running a generator as a script.
_ROOT = Path(__file__).resolve().parents[1]
if sys.path[0] == str(_ROOT / "tools"):
    sys.path.insert(0, str(_ROOT))


def main(argv, doc, generate, tool) -> int:
    """Write ``generate()`` to ``--out``, or with ``--check`` return 1 where it differs from
    it; ``doc`` the tool's docstring, ``tool`` its path for the message."""
    ap = argparse.ArgumentParser(description=doc.splitlines()[0])
    ap.add_argument("--check", action="store_true", help="fail if the checked-in file is stale")
    ap.add_argument("--out", type=Path, required=True, help="the file to write or check")
    args = ap.parse_args(argv)
    out, src = args.out, generate()
    if args.check:
        if not out.exists() or out.read_text() != src:
            print("%s is stale; run %s" % (out, tool), file=sys.stderr)
            return 1
        return 0
    out.write_text(src)
    return 0
