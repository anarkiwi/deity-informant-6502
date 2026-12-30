"""Capture one CPU provider per process and compare its ordered execution records."""

import argparse
import hashlib
import json
from importlib import import_module
from pathlib import Path

from tqdm import tqdm

IMAGE = bytes((a ^ (a >> 8)) & 255 for a in range(65536))
# PC, operand bytes, A/X/Y/SP and C/Z/I/D/B/V/N in native register order.
CASES = {
    "binary": (0x42FD, 0x01, 0x23, [0x7F, 0x20, 0x80, 0xFF], [0, 0, 0, 0, 0, 0, 0]),
    "carry": (0x4000, 0xFE, 0x40, [0xFF, 2, 3, 1], [1, 1, 1, 0, 1, 1, 1]),
    "decimal": (0xFFFF, 0x50, 0xFF, [0x50, 0xFF, 1, 0], [0, 1, 0, 1, 0, 1, 0]),
    "wrapped": (0xFFFE, 0xFF, 0x21, [0, 1, 2, 0xFE], [1, 0, 1, 1, 1, 0, 1]),
}


def _json(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def _normalize(value):
    """Preserve sequence order and canonicalize sets and tuple-keyed mappings."""
    if isinstance(value, dict):
        if all(isinstance(k, str) for k in value):
            return {k: _normalize(v) for k, v in value.items()}
        return {
            "items": sorted(([_normalize(k), _normalize(v)] for k, v in value.items()), key=_json)
        }
    if isinstance(value, (set, frozenset)):
        return {"set": sorted(map(_normalize, value), key=_json)}
    if isinstance(value, (tuple, list)):
        return list(map(_normalize, value))
    return value


def _execution(native, isa, op, case):
    pc, lo, hi, data, flags = case
    mem = bytearray(IMAGE)
    for i, byte in enumerate((op, lo, hi)):
        mem[(pc + i) & 0xFFFF] = byte
    lift = isa.lift(mem, pc)
    cpu = native.Cpu(reg=[*data, 0, 0, 0, 0, *flags, 0], pc=pc, cycles=37)
    try:
        next_pc, bus = cpu.step_accesses(mem)
    except RuntimeError as exc:
        if not str(exc).startswith("JAM"):
            raise
        next_pc, bus = None, []
    return {
        "lift": lift,
        "jam": next_pc is None,
        "returned_pc": next_pc,
        "pc": cpu.pc,
        "cycles": cpu.cycles,
        "registers": cpu.reg,
        "status": cpu.status(),
        "bus": bus,
        "final_writes": {str(a): mem[a] for a, write in bus if write},
        "memory": hashlib.sha256(mem).hexdigest(),
    }


def capture(module, *, progress=True):
    """Return a canonical snapshot of every opcode in all input states."""
    native = import_module(f"{module}._native")
    isa = import_module(f"{module}.isa")
    records = {}
    for op in tqdm(range(256), desc=module, unit="opcode", disable=not progress):
        records[f"{op:02x}"] = _normalize(
            {
                "template": isa.template(op)._asdict(),
                "semantics": native.sem(op),
                "executions": {
                    name: _execution(native, isa, op, case) for name, case in CASES.items()
                },
            }
        )
    return _json({"version": 1, "cases": CASES, "opcodes": records}).encode()


def _compare(a, b, path):
    if type(a) is type(b):
        if isinstance(a, dict):
            if a.keys() != b.keys():
                raise ValueError(f"{path} differing keys {sorted(a.keys() ^ b.keys())}")
            for key in a:
                _compare(a[key], b[key], f"{path}.{key}")
            return
        if isinstance(a, list):
            if len(a) != len(b):
                raise ValueError(f"{path} lengths {len(a)} != {len(b)}")
            for i, (x, y) in enumerate(zip(a, b)):
                _compare(x, y, f"{path}[{i}]")
            return
        if a == b:
            return
    raise ValueError(f"{path} expected {a!r}, got {b!r}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    cmds = parser.add_subparsers(dest="command", required=True)
    save = cmds.add_parser("capture")
    save.add_argument("output", type=Path)
    save.add_argument("--module", default="deity_informant_6502")
    compare = cmds.add_parser("compare")
    compare.add_argument("expected", type=Path)
    compare.add_argument("actual", type=Path)
    args = parser.parse_args(argv)
    if args.command == "capture":
        data = capture(args.module)
        args.output.write_bytes(data)
        print(hashlib.sha256(data).hexdigest(), args.output)
        return
    try:
        expected, actual = (json.loads(p.read_bytes()) for p in (args.expected, args.actual))
        _compare(expected, actual, "snapshot")
        if set(expected["opcodes"]) != {f"{op:02x}" for op in range(256)}:
            raise ValueError("incomplete opcode set")
    except (ValueError, KeyError) as exc:
        parser.error(str(exc))
    print(f"256 opcodes matched across {len(expected['cases'])} cases each")


if __name__ == "__main__":
    main()
