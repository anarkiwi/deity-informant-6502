"""Instruction effects as consumed by architecture-independent analysis."""

import pytest
import deity_informant_ir as ir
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
    with pytest.raises(ValueError):
        Nmos.effects(SITE, data)


def test_invalid_address():
    with pytest.raises(ValueError, match="PC"):
        Nmos.effects(ir.Site(ir.Address("code", 65536), "rom", 1), b"\x60")


def test_provider_facts():
    """The base carries the register file, the longest encoding and the address width."""
    assert isinstance(Nmos(), ir.Provider)
    assert Nmos.register_bytes == 16 and Nmos.address_bits == 16
    assert Nmos.scalar_temporaries and Nmos.name == "6502"
    absolute = bytes((0xAD, 0x34, 0x12))
    assert len(absolute) == Nmos.fetch_bytes
    Nmos.effects(SITE, absolute)
    with pytest.raises(ValueError):
        Nmos.effects(SITE, absolute[:-1])
