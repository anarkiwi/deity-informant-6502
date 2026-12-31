"""NMOS register file, call frames and stack layout."""

from . import opcodes
from .isa import REGISTER_NAMES, STATUS_BITS

STACK = opcodes.STACK
BRK_VECTOR = opcodes.BRK_VECTOR

REGS = {name.lower(): offset for offset, name in REGISTER_NAMES.items() if name != "B"}
DATA = tuple(REGS[key] for key in ("a", "x", "y", "sp"))
SP = REGS["sp"]
BYTE_MAX = len(STACK) - 1
INITIAL = tuple(BYTE_MAX if i == SP else 0 for i in range(16))
ENTRY_FLAGS = {reg: bit for reg, bit in STATUS_BITS if reg not in (REGS["i"], REGS["d"])}
ENCODING = {key: op for op, key in opcodes.OPCODES.items() if op not in opcodes.ILLEGAL_OPCODES}
MAX_INSTRUCTION = max(opcodes.MODE_LEN.values())
STACK_OPS = frozenset(op for op in opcodes.OPCODES if opcodes.addressing(op).stack)
PUSHES = frozenset(op for op in STACK_OPS if opcodes.addressing(op).stack > 0)

_CALL = ENCODING["JSR", "abs"]
_RETURN = ENCODING["RTS", "impl"]
RETURNS = frozenset((_RETURN, ENCODING["RTI", "impl"]))
_CALL_SIZE = opcodes.addressing(_CALL).stack
RETURN_BIAS = 1
DUMMY_RETURN = 0x0001 + RETURN_BIAS
ENTRY_SP = INITIAL[SP] - _CALL_SIZE


def frame(sp, resume):
    """Stack writes and callee SP for a call continuing at resume."""
    saved = (int(resume) - RETURN_BIAS) & 0xFFFF
    high, low = opcodes.stack_addresses(_CALL, sp)
    return ((high, saved >> 8), (low, saved & BYTE_MAX)), (int(sp) - _CALL_SIZE) & BYTE_MAX


def return_slots(sp):
    """Stack addresses in the order an RTS reads them."""
    return opcodes.stack_addresses(_RETURN, sp)


def unused_stack(registers):
    """Inactive part of the caller's stack after a return."""
    return slice(STACK.start, STACK[registers[SP]] + 1)
