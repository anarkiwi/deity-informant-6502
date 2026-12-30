"""NMOS instruction effects, semantic roles and reference execution."""

import msgspec
from deity_informant_ir import Instruction, Site

from . import _native

Cpu = _native.Cpu
semantics = _native.sem
_INSTRUCTION = msgspec.json.Decoder(Instruction)


class Nmos:
    """Decode one instruction and its ordered CPU-visible access sites."""

    @staticmethod
    def effects(site: Site, data: bytes) -> Instruction:
        """Bind the bytes starting at site, with address wrapping at the end of memory."""
        return _INSTRUCTION.decode(_native.effects(msgspec.json.encode(site), data))
