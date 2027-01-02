# CPU provider contract

The Rust library exposes a packed instruction decoder, the derived semantic tables, a flat or host-bus reference interpreter and a projection to the version 1 [IR records](https://github.com/anarkiwi/deity-informant-ir/blob/v0.1.0/docs/contract.md). Python uses the same compiled code. The provider does not require Jennings, DI, a machine model or an analysis package.

## Choosing an interface

| Need | Rust | Python |
| --- | --- | --- |
| Opcode names, lengths and addressing modes | `sem::OPCODES`, `Template::of` | `opcodes`, `isa.template` |
| Bound operations, control, page penalty and operand provenance | `instantiate_bytes`, `Insn::ctrl`, `Insn::pen` | `isa.lift(memory, pc)` |
| Register roles, address dependencies and bit rules | `sem::Sem::of` | `provider.semantics(opcode)` |
| Template dummy cycles | `sem::bus_slots(opcode)` | `isa.bus_roles(opcode, direction)` |
| Stack and call frames | `encoding` | `call_layout` |
| Ordered IR operations and access sites | `InstructionEffects::effects(&Nmos, &site, bytes)` | `provider.Nmos.effects(site, data)` |
| Reference execution | `Cpu::step` on a `Bus` | `provider.Cpu.step` on a bytearray |

The input to `effects` begins at the opcode. Supply the following operand bytes in fetch order, including bytes at the start of memory if the instruction wraps. A truncated instruction fails, in Python with the IR's `Truncated`, as does a PC outside the address space. Trailing bytes are ignored. Use a distinct site variant for each decoded form at a PC in a given mapping.

```python
from deity_informant_ir import Address, Site
from deity_informant_6502.provider import Nmos

site = Site(Address("code", 0xFFFE), "flat", 0)
jump = Nmos.effects(site, bytes([0x6C, 0xFF, 0x12]))
assert [a.base.offset for a in jump.accesses if a.direction == "read"] == [0x12FF, 0x1200]
```

## Address and transfer layout

Python's `isa.addressing(opcode)` describes the data address, register indices, wrapping modulus and stack transfer count. Its `slots` are ordered data trace roles. The roles include both pointer bytes of an indirect data access and both transfers of a read-modify-write operation. Fetches, stack transfers, dummy cycles and control vectors have no data slots. Use `isa.pointer_pair(opcode, b1, b2, x)` for pointer byte addresses and `isa.stack_addresses(opcode, sp)` for stack addresses in transfer order.

`sem::bus_slots` flags dummy cycles by template operation index. `isa.bus_roles` returns the set of roles for a template's `"read"` or `"write"` operations. A dummy cycle contributes `"bus"`, a value transfer contributes `"data"`, and either direction can contain both. Use the bound instruction effects for the full access sequence, including fetches and expanded control transfers.

## Projection

The packed templates use the shared IR opcode enum. Packed varnodes also store a temporary-file index and an operand slot. The projection binds the slot and records the contributing instruction byte addresses. Register, temporary, constant and CPU memory spaces are named `r`, `u`, `c` and `m`. The host supplies the site address space and mapping label. Only the host can resolve a CPU address to backing RAM, ROM or a device.

Each instruction ends in a transfer. BRANCH and CBRANCH carry the destination in `aux`. For CBRANCH, the false destination follows the instruction. CALL carries the destination in `aux` and the continuation as input. The stack writes preceding it save the address of the last operand. RETURN and BRANCHIND consume a computed destination. CALLOTHER with the JAM opcode in `aux` signals a halt at the current PC. Its inputs are the PC and the opcode. The provider expands stack, vector, indirect jump and conditional branch reads explicitly. RTI and BRK share the status operations of PLP and PHP respectively. Base cycles and page penalties stay on the CPU template.

Access records are ordered potential sites. Fetches attach to the first operation and use their own ordinals. The predicate of a discarded LOAD determines whether a conditional dummy read occurs. Preserve dummy writes even when the final value matches another store. Pointer bytes have separate identities. An effective address is the first operand of its data operation. Base and index describe a decomposition where available. Zero-page and stack offsets wrap within their page. Absolute indexing wraps in the full address space. The indirect jump's high-byte read wraps within the pointer page.

Use `step_accesses` for ordered data addresses and write flags with flat memory. Rust buses can record values and fetches as well. The IR describes the default fetch order. Bus implementations can override fetch scheduling through `Bus::lead`. The reference model follows the source templates' undocumented-opcode conventions, including the ANE/LXA constant. Agreement with this model does not establish timing or electrical behavior for every physical chip.

## Execution services

The optional Rust feature `execution` enables the native Jennings runner, transition kernels, orbit checks and access tracing. Python wheels include the native bindings under `deity_informant_6502.execution`. The decoder needs no Python Jennings installation. The `vm` module implements the P-Code VM, and `sleigh` builds the language specification using Ghidra or, with the `sleigh` extra, pypcode.
