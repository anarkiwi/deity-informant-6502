"""CPU state, ordered data bus effects and whole-provider regression checks."""

import hashlib
import json

import pytest

import compare_provider
from deity_informant_6502 import _execution, _native, execution, isa


def test_reference_snapshot(tmp_path, capsys):
    """Pin the independently captured reference across every opcode and input state."""
    path = tmp_path / "cpu.json"
    compare_provider.main(["capture", str(path)])
    assert hashlib.sha256(path.read_bytes()).hexdigest() == (
        "57f24348832124c470feddda5a4a2334e89da1d1a6dc5fbf90fe5c658a646279"
    )
    compare_provider.main(["compare", str(path), str(path)])
    assert "256 opcodes matched across 4 cases" in capsys.readouterr().out


def test_execution_exports_every_native_service():
    names = {name for name in dir(_native._execution) if not name.startswith("_")}
    assert set(execution.__all__) == set(_execution.__all__) == names
    for name in names:
        assert getattr(execution, name) is getattr(_execution, name)
        assert getattr(execution, name) is getattr(_native._execution, name)


def test_compare_locates_bus_difference(tmp_path, capsys):
    paths = [tmp_path / name for name in ("read", "write")]
    for path, write in zip(paths, (False, True)):
        path.write_bytes(json.dumps({"opcodes": {"06": {"bus": [[64, write]]}}}).encode())
    with pytest.raises(SystemExit) as error:
        compare_provider.main(["compare", *map(str, paths)])
    assert error.value.code == 2
    assert "snapshot.opcodes.06.bus[0][1]" in capsys.readouterr().err


@pytest.mark.parametrize(
    "op,a,operand,carry,decimal,result,status",
    [
        (0x69, 0x7F, 1, 0, 0, 0x80, 0xE0),
        (0x69, 0x50, 0x50, 0, 1, 0, 0xE9),
        (0xE9, 0, 1, 1, 1, 0x99, 0xA8),
    ],
)
def test_arithmetic_flags(op, a, operand, carry, decimal, result, status):
    mem = bytearray(65536)
    mem[0x1300:0x1302] = bytes((op, operand))
    reg = _native.Cpu().reg
    reg[0], reg[8], reg[11] = a, carry, decimal
    cpu = _native.Cpu(reg=reg, pc=0x1300, cycles=20)
    assert cpu.step_accesses(mem) == (0x1302, [])
    assert (cpu.reg[0], cpu.status(), cpu.cycles) == (result, status, 22)


def test_wrapped_operand_and_page_crossing():
    mem = bytearray(65536)
    mem[0xFFFE], mem[0xFFFF], mem[0] = 0xBD, 0xFF, 0x21
    mem[0x2200] = 0x80
    reg = _native.Cpu().reg
    reg[1] = 1
    cpu = _native.Cpu(reg=reg, pc=0xFFFE)
    inst = isa.lift(mem, cpu.pc)
    assert (inst["len"], inst["cyc"], inst["pen"]) == (3, 4, ("ax", 0x21FF))
    assert cpu.step_accesses(mem) == (1, [(0x2100, False), (0x2200, False)])
    assert (cpu.pc, cpu.reg[0], cpu.status(), cpu.cycles) == (1, 0x80, 0xA0, 5)


def test_call_and_return_with_wrapped_stack():
    mem = bytearray(65536)
    mem[0xFFFF], mem[0], mem[1] = 0x20, 0x34, 0x12
    mem[0x100], mem[0x1234] = 0xFF, 0x60
    reg = _native.Cpu().reg
    reg[3] = 0
    cpu = _native.Cpu(reg=reg, pc=0xFFFF)
    assert cpu.step_accesses(mem) == (0x1234, [(0x100, True), (0x1FF, True)])
    assert (cpu.reg[3], cpu.cycles, mem[0x100], mem[0x1FF]) == (0xFE, 6, 0, 1)
    assert cpu.step_accesses(mem) == (
        2,
        [(0x1235, False), (0x1FF, False), (0x100, False), (1, False)],
    )
    assert (cpu.reg[3], cpu.cycles) == (0, 12)


def test_read_modify_write_bus_and_role():
    mem = bytearray(65536)
    mem[0x1300], mem[0x1301], mem[0x40] = 6, 0x40, 0x81
    cpu = _native.Cpu(pc=0x1300)
    role = _native.sem(6)["role"]
    assert (role["mn"], role["mode"], role["writes"]) == ("ASL", "zp", {"N", "C", "Z"})
    assert role["rmw"] and role["loads"] == role["stores"] == 1
    assert cpu.step_accesses(mem) == (0x1302, [(0x40, False), (0x40, True), (0x40, True)])
    assert (mem[0x40], cpu.status(), cpu.cycles) == (2, 0x21, 5)


def test_jam_stops_at_faulting_pc():
    mem = bytearray(65536)
    mem[0xFFFE] = 2
    cpu = _native.Cpu(pc=0xFFFE, cycles=20)
    for step in (cpu.step, cpu.step_accesses):
        with pytest.raises(RuntimeError, match="JAM at FFFE"):
            step(mem)
    assert cpu.run(mem, 3) == (1, True)
    assert (cpu.pc, cpu.cycles) == (0xFFFE, 20)
