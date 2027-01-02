"""NMOS instruction effects, semantic roles and reference execution."""

import msgspec
from deity_informant_ir import Instruction, Provider, Site

from . import _native, call_layout

Cpu = _native.Cpu
semantics = _native.sem
_INSTRUCTION = msgspec.json.Decoder(Instruction)


class Nmos(Provider):
    """Decode one instruction and its ordered CPU-visible access sites."""

    name = "6502"
    register_bytes = len(call_layout.INITIAL)
    fetch_bytes = call_layout.MAX_INSTRUCTION
    address_bits = 16
    scalar_temporaries = True

    @staticmethod
    def effects(site: Site, data: bytes) -> Instruction:
        """Bind the bytes starting at site, with address wrapping at the end of memory."""
        return _INSTRUCTION.decode(_native.effects(msgspec.json.encode(site), data))
