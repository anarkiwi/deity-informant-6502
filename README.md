# Deity Informant 6502

NMOS 6502 and 6510 instruction templates, reference execution, data dependencies and bit rules for Rust and Python. The CPU implements the [Deity Informant IR](https://github.com/anarkiwi/deity-informant-ir) instruction provider.

```sh
pip install deity-informant-6502
```

```python
from deity_informant_6502.provider import Cpu, semantics

memory = bytearray(65536)
memory[0x200:0x202] = bytes([0xA9, 42])
cpu = Cpu(pc=0x200)
cpu.step(memory)
assert cpu.reg[0] == 42
print(semantics(0xA9)["role"])
```

For Rust, depend on the Git package `deity-informant-6502` and use `Template::of`, `sem::Sem::of`, `Nmos` and `Cpu::step`. See the [provider contract](docs/provider.md), [build instructions](docs/build.md) and [attribution](NOTICE).
