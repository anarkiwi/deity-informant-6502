"""Operand provenance, cycle classes, flags and NMOS bus effects."""

import pytest

from deity_informant_6502 import isa
from deity_informant_6502.isa import Template, derive_template, lift, template


@pytest.mark.parametrize(
    "op,length,cyc,ctrl,pen",
    [
        (0xA9, 2, 2, ("next",), None),  # LDA #
        (0xBD, 3, 4, ("next",), ("ax",)),  # LDA abs,X
        (0xB9, 3, 4, ("next",), ("ay",)),  # LDA abs,Y
        (0x9D, 3, 5, ("next",), None),  # STA abs,X: always 5
        (0xF0, 2, 2, ("br", 9, 1), ("branch",)),  # BEQ: Z = 1
        (0x10, 2, 2, ("br", 14, 0), ("branch",)),  # BPL: N = 0
        (0x4C, 3, 3, ("jmp",), None),
        (0x6C, 3, 5, ("jmpind",), None),
        (0x20, 3, 6, ("jsr",), None),
        (0x60, 1, 6, ("rts",), None),
        (0x40, 1, 6, ("rti",), None),
        (0x00, 1, 7, ("brk",), None),
        (0x02, 1, 0, ("jam",), None),
        (0x93, 2, 6, ("next",), None),  # SHA (zp),Y
        (0x9F, 3, 5, ("next",), None),  # SHA abs,Y
        (0x9E, 3, 5, ("next",), None),  # SHX abs,Y
        (0x9C, 3, 5, ("next",), None),  # SHY abs,X
        (0x9B, 3, 5, ("next",), None),  # TAS abs,Y
    ],
)
def test_fields(op, length, cyc, ctrl, pen):
    t = template(op)
    assert isinstance(t, Template)
    assert (t.len, t.cyc, t.ctrl, t.pen) == (length, cyc, ctrl, pen)


def test_sh_provenance():
    # H+1 is the operand high byte for abs,X / abs,Y, and the byte loaded from zp+1 for (zp),Y.
    for op in (0x9B, 0x9C, 0x9E, 0x9F):
        assert ((2,), "hi1") in template(op).prov.values()
    t = template(0x93)
    assert t.prov == {(0, 0): ((1,), "id"), (1, 0): ((1,), "hi1")}
    assert t.ops[1][0] == "LOAD" and t.ops[1][2][0][0] == "c"


def test_unbound_operand_constant_fails():
    def no_prov(mem, pc):
        rec = lift(mem, pc)
        rec["prov"]["ops"] = {}
        return rec

    with pytest.raises(NotImplementedError, match="A9 op 0 input 0"):
        derive_template(0xA9, no_prov)
    assert not derive_template(0xEA, no_prov).prov


def test_status_round_trip():
    reg = [0xA5] * 16
    for value in range(256):
        assert isa.unpack_status(value, reg) is reg
        assert reg[:4] == [0xA5] * 4 and reg[12] == 0xA5
        assert isa.pack_status(reg) == value & 0xCF
        assert isa.pack_status(reg, fixed=0x30) == value | 0x30


def test_registers():
    from deity_informant_6502 import _native  # pylint: disable=import-outside-toplevel

    assert dict(_native.REGISTERS) == isa.REGISTER_NAMES
    assert tuple(isa.REGISTER_NAMES[i] for i, _ in isa.STATUS_BITS) == tuple("CZIDVN")


@pytest.mark.parametrize(
    "opcode,expected",
    [
        (0xEA, []),
        (0xBD, [("LOAD", 2)]),
        (0x9D, [("LOAD", 1)]),
        (0xEE, [("STORE", 2)]),
        (0xFE, [("LOAD", 1), ("STORE", 2)]),
    ],
)
def test_bus_only(opcode, expected):
    ops = template(opcode).ops
    dummy = isa.bus_only(ops)
    assert [(mn, len(ins)) for i, (mn, _, ins) in enumerate(ops) if i in dummy] == expected


def test_wrapped_operand_and_relative_target():
    memory = bytearray(0x10000)
    memory[0xFFFF], memory[0] = 0xD0, 0x80
    record = lift(memory, 0xFFFF)
    assert record["ctrl"] == ("br", ["r", 9, 1], 0, 0xFF81, 1)
    assert record["prov"]["ctrl"] == ([1], "rel", 0xFF81)


def test_indirect_indexed_base():
    record = isa.sentinel_lift(0xB1)
    kind, base = template(0xB1).pen
    assert kind == "iy"
    word = ["u", base, 2]
    ops = record["ops"]
    assert any(mn == "INT_OR" and out == word for mn, out, _ in ops)
    assert any(mn == "INT_ADD" and ins[0] == word for mn, _, ins in ops)
