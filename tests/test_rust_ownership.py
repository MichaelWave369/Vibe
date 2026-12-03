"""R0.3 typed shared borrow and native lifetime witnesses."""
import json
from pathlib import Path
import shutil
import subprocess

import pytest

from vibe.cli import main
from vibe.emitter import emit_code
from vibe.ir import ast_to_ir, serialize_ir
from vibe.parser import parse_source
from vibe.verifier import verify

SOURCE = Path("vibe/examples/native_borrow_rust.vibe").read_text(encoding="utf-8")


def _ir(source=SOURCE):
    return ast_to_ir(parse_source(source))


def test_ownership_projection_and_exact_gate():
    ir = _ir()
    model = ir.rust_ownership
    assert [f.ownership for f in model.inputs] == ["shared_borrow", "move", "shared_borrow", "copy"]
    assert model.lifetimes == ("'v0", "'v2")
    assert [(f.name, f.source_input, f.lifetime) for f in model.outputs] == [
        ("right", "right", "'v2"), ("ready", "ready", None),
        ("left", "left", "'v0"), ("owned", "owned", None),
    ]
    assert json.loads(serialize_ir(ir))["rust_ownership"]["lifetimes"] == ["'v0", "'v2"]
    code, _ = emit_code(ir)
    assert "pub fn native_borrow<'v0, 'v2>" in code
    result = verify(ir, code, use_calibration=False)
    assert result.passed
    assert any(o.obligation_id == "rust.r03.shared_borrow_origin" and o.status == "satisfied" for o in result.obligations)
    assert not any(c.category == "intent" and c.status == "missing_in_output" for c in result.correspondence_entries)
    assert not verify(ir, code.replace("(right, ready, left, owned)", "(left, ready, right, owned)"), use_calibration=False).passed


@pytest.mark.parametrize("source", [
    pytest.param(SOURCE.replace("  outputs:\n    right: borrowed_string", "  outputs:\n    right: string"), id="borrow-to-owned"),
    pytest.param(SOURCE.replace("    owned: string\n\nemit", "    owned: borrowed_string\n\nemit"), id="owned-to-borrow"),
    SOURCE.replace("borrowed_string", "mutable_string"),
    SOURCE.replace("    left: borrowed_string\n    owned: string\n\nemit", "    other: borrowed_string\n    owned: string\n\nemit"),
    SOURCE.replace("emit rust", "emit python"),
    SOURCE.replace("emit rust", "emit typescript"),
])
def test_unsupported_borrow_contracts_are_blocked(tmp_path, source):
    ir = _ir(source)
    # The two mismatch fixtures must actually differ across the interface.
    if ir.emit_target == "rust" and "mutable_string" not in ir.inputs.values():
        assert ir.inputs != ir.outputs
    code, _ = emit_code(ir)
    assert not verify(ir, code, use_calibration=False).passed
    spec = tmp_path / "rejected.vibe"
    spec.write_text(source, encoding="utf-8")
    assert main(["compile", str(spec), "--no-cache"]) != 0
    assert not any(spec.with_suffix(ext).exists() for ext in (".rs", ".py", ".ts"))
    assert main(["cargo-export", str(spec), "--out", str(tmp_path / "rejected")]) != 0
    assert not (tmp_path / "rejected").exists()


def test_native_cargo_shared_borrow(tmp_path):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.skip("Cargo unavailable; native CI requires it")
    spec = tmp_path / "borrow.vibe"
    spec.write_text(SOURCE, encoding="utf-8")
    project = tmp_path / "project"
    assert main(["cargo-export", str(spec), "--out", str(project)]) == 0
    tests = project / "tests/identity.rs"
    tests.write_text(tests.read_text(encoding="utf-8") + '''
#[test]
fn independent_lifetimes() {
    let right = String::from("survives");
    let surviving;
    {
        let left = String::from("short");
        let (r, _, l, _) = vibe_native::native_borrow(&left, String::from("owned"), &right, true);
        assert_eq!(l, "short");
        surviving = r;
    }
    assert_eq!(surviving, "survives");
}
''', encoding="utf-8")
    subprocess.run([cargo, "test", "--offline", "--locked"], cwd=project, check=True, timeout=120)


def test_rustc_rejects_escaping_borrow(tmp_path):
    rustc = shutil.which("rustc")
    if rustc is None:
        pytest.skip("rustc unavailable; native CI requires it")
    code, _ = emit_code(_ir())
    src = tmp_path / "escape.rs"
    src.write_text(code + '''
pub fn escape() -> &'static str {
    let local = String::from("temporary");
    let (r, _, _, _) = native_borrow("left", String::new(), &local, false);
    r
}
''', encoding="utf-8")
    result = subprocess.run([rustc, "--edition=2021", "--crate-type=lib", "--error-format=json", str(src), "-o", str(tmp_path / "escape.rlib")], capture_output=True, text=True, timeout=120)
    assert result.returncode != 0
    diagnostics = [json.loads(line) for line in result.stderr.splitlines() if line.startswith("{")]
    assert any((d.get("code") or {}).get("code") == "E0515" for d in diagnostics)
