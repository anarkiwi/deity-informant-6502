"""Check the generated Rust tables and the Python template generator."""

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.append(str(ROOT / "tools"))

import gen_pcode  # noqa: E402  pylint: disable=wrong-import-position
import gen_sem  # noqa: E402  pylint: disable=wrong-import-position
import lifter  # noqa: E402  pylint: disable=wrong-import-position

from deity_informant_6502 import isa  # noqa: E402  pylint: disable=wrong-import-position

GENERATED = {
    gen_pcode: ROOT / "src/templates_gen.rs",
    gen_sem: ROOT / "src/names_gen.rs",
}


@pytest.mark.parametrize("op", range(256))
def test_native_templates_match_source(op):
    assert isa.template(op) == lifter.template(op)
    mem = bytearray(0x10000)
    for pc, low, high in ((0xFFFE, 0xFF, 0), (0xFFFF, 0x80, 0xFF), (0x7F, 0, 0x80)):
        mem[pc], mem[(pc + 1) & 0xFFFF], mem[(pc + 2) & 0xFFFF] = op, low, high
        assert isa.lift(mem, pc) == lifter.lift(mem, pc)


@pytest.mark.parametrize("tool", [gen_pcode, gen_sem])
def test_check_reports_stale_and_write_refreshes(tool, tmp_path):
    out = ["--out", str(tmp_path / "gen.rs")]
    assert tool.main(["--check", *out]) == 1
    (tmp_path / "gen.rs").write_text("stale")
    assert tool.main(["--check", *out]) == 1
    assert tool.main(out) == 0 and (tmp_path / "gen.rs").read_text() == tool.generate()
    assert tool.main(["--check", *out]) == 0


@pytest.mark.parametrize("tool", list(GENERATED))
def test_the_checked_in_files_are_current(tool):
    assert tool.main(["--check", "--out", str(GENERATED[tool])]) == 0


@pytest.mark.parametrize("tool", [gen_pcode, gen_sem])
def test_out_is_required(tool):
    with pytest.raises(SystemExit):
        tool.main(["--check"])
