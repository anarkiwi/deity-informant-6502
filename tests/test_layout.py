"""Static NMOS addressing and call layouts against bound instruction effects."""

import pytest
from deity_informant_ir import Address, Site

from deity_informant_6502 import call_layout as layout
from deity_informant_6502 import isa
from deity_informant_6502.provider import Cpu, Nmos, semantics
from deity_informant_6502.vm import PcodeVM, run_sub


@pytest.mark.parametrize("op", range(256))
def test_layout_matches_bound_accesses(op):
    site = Site(Address("m", 0xFFFF), "flat", 0)
    ins = Nmos.effects(site, bytes((op, 0xFF, 0x12)))
    form = isa.addressing(op)
    role = semantics(op)["role"]
    transfers = [a for a in ins.accesses if a.direction != "fetch"]
    stack = [a for a in transfers if a.role == "stack"]
    assert form.stack == sum(1 if a.direction == "write" else -1 for a in stack)
    assert (op in layout.STACK_OPS) == bool(stack)
    assert (op in layout.PUSHES) == any(a.direction == "write" for a in stack)
    assert (op in layout.RETURNS) == (ins.operations[-1].opcode == "RETURN")
    assert form.wild == role["wild"]
    assert form.relative == (ins.operations[-1].opcode == "CBRANCH")
    assert form.immediate == (role["mode"] == "imm")
    assert form.jump_pointer == (role["ctrl"] == "jmpind")
    slots = [a for a in transfers if a.role in ("pointer-low", "pointer-high", "data")]
    data = [a for a in slots if a.role == "data"]
    assert form.slots == (tuple(a.role for a in slots) if data else ())
    assert len(form.slots) == role["loads"] + role["stores"]
    assert form.direct == bool(data and data[0].address.space == "c")
    assert form.absolute == bool(data and len(ins.bytes) == 2 and ins.bytes[-1].length == 2)
    if data and not form.wild:
        access = data[0]
        assert form.index == (access.index.offset if access.index else None)
        if access.index:
            assert form.modulus == access.modulus
    if data and slots[0].role == "pointer-low":
        idx = slots[0].index
        assert form.pointer_index == (idx.offset if idx else None)
        assert form.indirect == ("pre" if idx else "post")
    else:
        assert form.indirect is None
    if role["ctrl"] == "next":
        if role["len"] == 1:
            assert transfers.pop(0).role == "dummy"
        for direction in ("read", "write"):
            assert isa.bus_roles(op, direction) == {
                "bus" if a.role == "dummy" else "data"
                for a in transfers
                if a.direction == direction
            }


def test_bus_roles_keep_dummy_and_final_transfers():
    assert isa.bus_roles(0x81, "read") == {"data"}
    assert isa.bus_roles(0x9D, "read") == {"bus"}
    assert isa.bus_roles(0x1C, "read") == {"bus", "data"}
    assert isa.bus_roles(0xFE, "write") == {"bus", "data"}
    assert isa.bus_roles(0xA9, "read") == frozenset()


def test_pointer_page_wrap():
    assert isa.pointer_pair(0xA1, 0xFC, x=3) == (0xFF, 0)
    assert isa.pointer_pair(0xB1, 0xFF, x=9) == (0xFF, 0)
    assert isa.pointer_pair(0x6C, 0xFF, 0xFF) == (0xFFFF, 0xFF00)
    assert isa.pointer_pair(0x4C, 0xFF, 0xFF) is None
    assert isa.stack_addresses(0, 0) == [0x100, 0x1FF, 0x1FE]
    assert isa.stack_addresses(0x40, 0xFE) == [0x1FF, 0x100, 0x101]


@pytest.mark.parametrize("pc", (0xFFFF, 0xFFFD, 0xABCD))
@pytest.mark.parametrize("sp", (0, 1, 0x80, 0xFF))
def test_frames_match_cpu(pc, sp):
    registers = list(layout.INITIAL)
    registers[layout.SP] = sp
    cpu = Cpu(pc=pc, reg=registers)
    memory = bytearray(65536)
    for offset, byte in enumerate((layout.ENCODING["JSR", "abs"], 0, 8)):
        memory[(pc + offset) & 0xFFFF] = byte
    memory[0x800] = layout.ENCODING["RTS", "impl"]
    resume = (pc + 3) & 0xFFFF
    writes, callee = layout.frame(sp, resume)
    cpu.step(memory)
    assert (cpu.pc, cpu.reg[layout.SP]) == (0x800, callee)
    assert list(writes) == [(a, memory[a]) for a in reversed(layout.return_slots(callee))]
    cpu.step(memory)
    assert (cpu.pc, cpu.reg[layout.SP]) == (resume, sp)
    assert layout.unused_stack(cpu.reg) == slice(0x100, 0x101 + sp)


def test_host_call_convention():
    vm = PcodeVM(bytes(65536))
    assert layout.INITIAL == tuple(Cpu().reg)
    assert layout.DATA == (0, 1, 2, 3)
    assert layout.ENTRY_FLAGS == {8: 0, 9: 1, 13: 6, 14: 7}
    assert layout.BRK_VECTOR == range(0xFFFE, 0x10000)
    assert layout.ENTRY_SP == 0xFD
    vm.mem[0x800] = 0x60
    assert run_sub(vm, 0x800, {}, isa.lift) == layout.DUMMY_RETURN == 2
