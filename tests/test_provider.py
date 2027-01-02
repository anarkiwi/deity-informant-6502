"""Instruction effects as consumed by architecture-independent analysis."""

import pytest
import deity_informant_ir as ir
from deity_informant_ir.provider import Truncated
from deity_informant_ir.testing import conform
from deity_informant_6502 import isa
from deity_informant_6502.provider import Nmos, semantics

SITE = ir.Site(ir.Address("code", 0xFFFF), "flat", 0)


def effects(*data):
    return Nmos.effects(SITE, bytes(data))


def test_ir_round_trip():
    cpu: ir.InstructionEffects = Nmos()
    instructions = []
    for opcode in range(256):
        site = ir.Site(SITE.pc, SITE.mapping, opcode)
        ins = cpu.effects(site, bytes([opcode, 255, 255]))
        length = isa.length(opcode)
        assert sum(s.length for s in ins.bytes) == length == semantics(opcode)["len"]
        assert [a.base.offset for a in ins.accesses if a.direction == "fetch"] == [
            (0xFFFF + i) & 0xFFFF for i in range(length)
        ]
        assert ins.site == site
        instructions.append(ins)
    digest = "a" * 64
    scope = ir.Scope(
        "nmos",
        digest,
        (ir.State("reset", digest),),
        (ir.Entry(SITE.pc, ()),),
        (),
        (),
        "flat",
        "ram",
        "step",
        "off",
        ir.Finite((1,)),
    )
    snap = ir.Snapshot(
        version=1,
        scope=scope,
        graph=ir.Graph(digest, tuple(instructions), ()),
        evidence=(),
        results=(),
        correspondence=(),
    )
    assert ir.decode(ir.encode(snap)) == snap


def test_pointer_accesses():
    indexed = effects(0xA1, 255)
    lo, hi, data = indexed.accesses[2:]
    assert [(a.role, a.modulus, a.index.offset, a.base.offset) for a in (lo, hi)] == [
        ("pointer-low", 256, 1, 255),
        ("pointer-high", 256, 1, 0),
    ]
    assert data.index is None and data.base is None
    indirect = effects(0xB1, 255)
    assert indirect.accesses[-1].index.offset == 2
    jump = effects(0x6C, 255, 18)
    assert [a.base.offset for a in jump.accesses[3:]] == [0x12FF, 0x1200]
    assert jump.operations[-1].opcode == ir.Opcode.BRANCHIND
    assert jump.accesses[-1].address.origins == (ir.Address("code", 0), ir.Address("code", 1))


def test_wrap_and_stack():
    read = effects(0xBD, 0xFF, 0xAB)
    assert [s.length for s in read.bytes] == [1, 2]
    access = read.accesses[-1]
    assert (access.modulus, access.base.offset, access.index.offset) == (65536, 0xABFF, 1)
    assert effects(0xB5, 0xFF).accesses[-1].modulus == 256
    assert effects(0xB6, 0xFF).accesses[-1].index.offset == 2
    assert effects(0xB9, 0xFF, 0x11).accesses[-1].index.offset == 2
    writes = effects(0x20, 0xFF, 0xFF).accesses[3:]
    assert len(writes) == 2
    assert all(a.role == "stack" and a.index.offset == 3 and a.modulus == 256 for a in writes)


@pytest.mark.parametrize("data", [b"", b"\xa9", b"\x20\x04"])
def test_truncation(data):
    with pytest.raises(Truncated):
        Nmos.effects(SITE, data)


def test_invalid_address():
    with pytest.raises(ValueError, match="PC"):
        Nmos.effects(ir.Site(ir.Address("code", 65536), "rom", 1), b"\x60")


def _encodings(jam):
    """Each opcode that is, or is not, a JAM, with operands at the end of a page."""
    for opcode in range(256):
        if (semantics(opcode)["kind"] == "Jam") == jam:
            yield bytes((opcode, 255, 255)[: isa.length(opcode)])


def test_conformance():
    seen = conform(Nmos, _encodings(False))
    assert {"LOAD", "STORE", "CALL", "RETURN", "BRANCHIND", "CBRANCH"} <= set(seen)
    assert Nmos.scalar_temporaries and Nmos.register_bytes == 16


@pytest.mark.parametrize("data", list(_encodings(True)), ids=bytes.hex)
def test_jam_is_external(data):
    """A JAM halts through CALLOTHER, which the contract reserves and the suite refuses."""
    with pytest.raises(NotImplementedError, match="external operation"):
        conform(Nmos, [data])
