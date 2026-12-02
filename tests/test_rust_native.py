"""Rust Native R0.1 contract and compiled execution witnesses."""
from pathlib import Path
import shutil
import subprocess

import pytest

from vibe.cli import main
from vibe.emitter import emit_code
from vibe.generator_rust import rust_support_error
from vibe.ir import ast_to_ir
from vibe.parser import parse_source
from vibe.synthesis import generate_candidates
from vibe.verifier import verify

SOURCE = Path("vibe/examples/native_identity_rust.vibe").read_text(encoding="utf-8")


def _ir(source=SOURCE):
    return ast_to_ir(parse_source(source))


def test_native_emission_and_gate(tmp_path):
    ir = _ir()
    assert rust_support_error(ir) is None
    code, backend = emit_code(ir)
    assert backend.target == "rust" and backend.extension == ".rs"
    assert code == emit_code(ir)[0]
    assert "#![forbid(unsafe_code)]" in code
    assert "pub fn native_identity" in code
    assert len(generate_candidates(ir, 12)) == 1
    assert verify(ir, code, use_calibration=False).passed
    case = tmp_path / "native.vibe"
    case.write_text(SOURCE, encoding="utf-8")
    assert main(["compile", str(case), "--no-cache"]) == 0
    assert case.with_suffix(".rs").read_text(encoding="utf-8") == code


@pytest.mark.parametrize("source", [
    SOURCE.replace("Return inputs unchanged.", "Invent a new payment algorithm."),
    SOURCE.replace("    ready: boolean\n\nemit", "    different: boolean\n\nemit"),
    SOURCE.replace("number", "any"),
    SOURCE.replace("label", "match"),
    SOURCE + "\nconstraint:\n  no network\n",
    SOURCE + "\nbridge:\n  epsilon_floor = 0.7\n  measurement_safe_ratio = 0.99\n",
])
def test_unsupported_or_failed_gate_never_emits(source, tmp_path):
    case = tmp_path / "rejected.vibe"
    case.write_text(source, encoding="utf-8")
    ir = _ir(source)
    code, _ = emit_code(ir)
    assert not verify(ir, code, use_calibration=False).passed
    assert main(["compile", str(case), "--no-cache"]) != 0
    assert not case.with_suffix(".rs").exists()


def test_tampered_candidate_is_critical_violation():
    ir = _ir()
    code, _ = emit_code(ir)
    result = verify(ir, code.replace("(amount, label, ready)\n", "(0.0, label, ready)\n"), use_calibration=False)
    assert not result.passed
    assert any(o.obligation_id == "rust.r01.exact_identity" and o.critical and o.status == "violated" for o in result.obligations)


def test_native_rustc_witness(tmp_path):
    rustc = shutil.which("rustc")
    if rustc is None:
        pytest.skip("rustc unavailable; native CI requires it")
    code, _ = emit_code(_ir())
    src = tmp_path / "native.rs"
    src.write_text(code + '''
#[test]
fn identity_witness() {
    let (amount, label, ready) = native_identity(-1.25, String::from("Φ"), true);
    assert_eq!(amount.to_bits(), (-1.25_f64).to_bits());
    assert_eq!(label, "Φ");
    assert!(ready);
    let (zero, empty, flag) = native_identity(-0.0, String::new(), false);
    assert_eq!(zero.to_bits(), (-0.0_f64).to_bits());
    assert!(empty.is_empty());
    assert!(!flag);
}
''', encoding="utf-8")
    executable = tmp_path / "native-test"
    subprocess.run([rustc, "--edition=2021", "--test", str(src), "-o", str(executable)], check=True)
    subprocess.run([str(executable)], check=True)
