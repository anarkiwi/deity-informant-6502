# Building and comparing the provider

Use stable Rust, Python 3.12 or later on Linux, and a virtual environment.

```sh
python -S tools/gen_pcode.py --check --out src/templates_gen.rs
python -S tools/gen_sem.py --check --out src/names_gen.rs
cargo test --locked
python -m pip install -e '.[dev]'
pytest -n auto --dist=worksteal
```

To refresh the generated files, omit `--check`. Opcode data and register names live in `deity_informant_6502/opcodes.py` and `isa.py`. The micro-operation definitions live in `tools/lifter.py`. Generation runs without the extension. Build the extension again before testing changed templates.

## Reproduce the reference comparison

Keep the reference provider in an isolated environment with tqdm. Use the same comparison script in each environment. Run outside either source tree with the installed packages.

```sh
"$REFERENCE/bin/python" "$TOOLS/compare_provider.py" capture old.json --module cloudchaymber
"$CANDIDATE/bin/python" "$TOOLS/compare_provider.py" capture new.json
"$CANDIDATE/bin/python" "$TOOLS/compare_provider.py" compare old.json new.json
```

The reference digest in `tests/test_execution.py` was obtained from cloudchaymber 0.24.0. Keep the reference unchanged for mechanical ports. Inspect the first differing instruction, case and field before accepting any intentional change. The Rust effects test separately checks each ordered read and write value, including intermediate writes.
