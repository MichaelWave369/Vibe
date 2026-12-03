"""Cross-language verifier parity and fail-closed native checks."""
from pathlib import Path
import shutil
import subprocess

import pytest

from vibe.cli import main

ROOT = Path(__file__).resolve().parents[1]
IDENTITY = (ROOT / "vibe/examples/native_identity_rust.vibe").read_text(encoding="utf-8")
BORROW = (ROOT / "vibe/examples/native_borrow_rust.vibe").read_text(encoding="utf-8")


@pytest.fixture(scope="module")
def native_binary(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.skip("Cargo unavailable; native CI requires it")
    target = tmp_path_factory.mktemp("native-target")
    manifest = ROOT / "native/verifier/Cargo.toml"
    subprocess.run([cargo, "build", "--offline", "--locked", "--manifest-path", str(manifest), "--target-dir", str(target)], check=True, timeout=120)
    binary = target / "debug/vibe-native-verifier"
    if not binary.exists():
        binary = binary.with_suffix(".exe")
    return binary


@pytest.mark.parametrize("source", [
    IDENTITY,
    BORROW,
    IDENTITY.replace("    label: string\n", "").replace("    ready: boolean\n", ""),
    BORROW.replace("    right: borrowed_string\n    ready: boolean\n    left: borrowed_string\n    owned: string", "    owned: string\n    left: borrowed_string\n    ready: boolean\n    right: borrowed_string"),
])
def test_independent_native_parity_and_mutations(tmp_path, native_binary, source):
    spec = tmp_path / "contract.vibe"
    spec.write_text(source, encoding="utf-8")
    wire = tmp_path / "contract.txt"
    assert main(["native-contract", str(spec), "--out", str(wire)]) == 0
    assert main(["compile", str(spec), "--no-cache"]) == 0
    artifact = spec.with_suffix(".rs")
    original = artifact.read_bytes()
    projection = wire.read_bytes()

    def check():
        return subprocess.run([str(native_binary), str(wire), str(artifact)], capture_output=True, text=True, timeout=15)

    # Python writes text with platform line endings. Native canonical bytes are LF.
    artifact.write_bytes(original.replace(b"\r\n", b"\n"))
    canonical = artifact.read_bytes()
    assert check().returncode == 0
    for mutated in [canonical + b"// extra\n", canonical.replace(b"forbid(unsafe_code)", b"allow(unsafe_code)"), b"\xff", b"x" * 65537]:
        artifact.write_bytes(mutated)
        assert check().returncode != 0
    artifact.write_bytes(canonical)
    for mutated in [projection.replace(b"goal\tidentity", b"goal\tarbitrary"), projection.replace(b"v1", b"v2"), projection + b"\n"]:
        wire.write_bytes(mutated)
        assert check().returncode != 0
    wire.write_bytes(projection)
    assert check().returncode == 0


@pytest.mark.parametrize("source", [
    IDENTITY.replace("emit rust", "emit python"),
    IDENTITY.replace("Return inputs unchanged.", "Arbitrary behavior."),
    IDENTITY + "\nbridge:\n  epsilon_floor = 0.7\n  measurement_safe_ratio = 0.99\n",
])
def test_contract_export_rejects_invalid_inputs(tmp_path, source):
    spec = tmp_path / "reject.vibe"
    spec.write_text(source, encoding="utf-8")
    wire = tmp_path / "contract.txt"
    assert main(["native-contract", str(spec), "--out", str(wire)]) != 0
    assert not wire.exists()


def test_contract_export_deterministic_and_no_overwrite(tmp_path):
    spec = tmp_path / "valid.vibe"
    spec.write_text(BORROW, encoding="utf-8")
    a, b = tmp_path / "a", tmp_path / "b"
    assert main(["native-contract", str(spec), "--out", str(a)]) == 0
    assert main(["native-contract", str(spec), "--out", str(b)]) == 0
    assert a.read_bytes() == b.read_bytes()
    assert main(["native-contract", str(spec), "--out", str(a)]) != 0
    assert a.read_bytes() == b.read_bytes()
