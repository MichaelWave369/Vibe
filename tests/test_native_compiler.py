"""Independent source frontend: Python parity, Rust verifier and rustc witnesses."""
from pathlib import Path
import shutil
import subprocess

import pytest

from vibe.cli import main

ROOT = Path(__file__).resolve().parents[1]
IDENTITY = (ROOT / "vibe/examples/native_identity_rust.vibe").read_text(encoding="utf-8")
BORROW = (ROOT / "vibe/examples/native_borrow_rust.vibe").read_text(encoding="utf-8")


@pytest.fixture(scope="module")
def native_tools(tmp_path_factory):
    cargo = shutil.which("cargo")
    rustc = shutil.which("rustc")
    if cargo is None or rustc is None:
        pytest.skip("native CI requires Cargo and rustc")
    target = tmp_path_factory.mktemp("bootstrap-target")
    binaries = []
    for crate in ("compiler", "verifier"):
        subprocess.run(
            [cargo, "build", "--offline", "--locked", "--manifest-path",
             str(ROOT / f"native/{crate}/Cargo.toml"), "--target-dir", str(target)],
            check=True, timeout=120,
        )
        binary = target / f"debug/vibe-native-{crate}"
        binaries.append(binary if binary.exists() else binary.with_suffix(".exe"))
    return *binaries, rustc


def run(binary, mode, source):
    return subprocess.run([str(binary), mode, str(source)], capture_output=True, timeout=15)


@pytest.mark.parametrize("source", [
    IDENTITY,
    BORROW,
    IDENTITY.replace("    label: string\n", "").replace("    ready: boolean\n", ""),
    BORROW.replace("    right: borrowed_string\n    ready: boolean\n    left: borrowed_string\n    owned: string",
                   "    owned: string\n    left: borrowed_string\n    ready: boolean\n    right: borrowed_string"),
    BORROW.replace("NativeBorrow", "HTTPIdentity"),
    IDENTITY.replace("NativeIdentity", "value2"),
    "# ordinary comment\n\n" + BORROW.replace("  inputs:", "  inputs:  \n    # input note").replace(": borrowed_string", ":borrowed_string"),
    IDENTITY.replace("\n", "\r\n"),
    BORROW.rstrip(),
    IDENTITY.replace("NativeIdentity", "Native__Identity_"),
    IDENTITY.replace("amount", "_amount"),
    IDENTITY.replace("  goal: \"Return inputs unchanged.\"\n", "").replace("\nemit rust", "  goal:\"Return inputs unchanged.\"\n\nemit   rust"),
    "intent Reordered:\n  outputs:\n    x: number\n  inputs:\n    x: number\n  goal: \"Return inputs unchanged.\"\nemit rust\n",
])
def test_native_source_to_artifact_parity(tmp_path, native_tools, source):
    compiler, verifier, rustc = native_tools
    spec = tmp_path / "input.vibe"
    spec.write_bytes(source.encode("ascii"))
    wire = tmp_path / "python.txt"
    project = tmp_path / "python-project"
    assert main(["native-contract", str(spec), "--out", str(wire)]) == 0
    assert main(["cargo-export", str(spec), "--out", str(project)]) == 0
    outputs = {}
    for mode, expected in (("projection", wire), ("rust", project / "src/lib.rs")):
        result = run(compiler, mode, spec)
        assert result.returncode == 0, result.stderr
        assert result.stdout == expected.read_bytes()
        assert result.stdout == run(compiler, mode, spec).stdout
        outputs[mode] = result.stdout
    projection = tmp_path / "native.txt"
    artifact = tmp_path / "native.rs"
    projection.write_bytes(outputs["projection"])
    artifact.write_bytes(outputs["rust"])
    subprocess.run([str(verifier), str(projection), str(artifact)], check=True, timeout=15)
    subprocess.run([rustc, "--edition=2021", "--crate-type=lib", str(artifact),
                    "-o", str(tmp_path / "native.rlib")], check=True, timeout=30)
    artifact.write_bytes(outputs["rust"] + b"// altered\n")
    assert subprocess.run([str(verifier), str(projection), str(artifact)],
                          capture_output=True, timeout=15).returncode != 0


@pytest.mark.parametrize("source", [
    IDENTITY.replace("emit rust", "emit python"),
    IDENTITY.replace("Return inputs unchanged.", "Arbitrary behavior."),
    IDENTITY + "bridge:\n  epsilon_floor = 0.7\n  measurement_safe_ratio = 0.99\n",
    "domain hardware\n" + IDENTITY,
    "# agentora { hidden }\n" + IDENTITY,
    IDENTITY.replace("  inputs:", "  inputs:\n  inputs:"),
    IDENTITY.replace("  inputs:", "  goal: \"Return inputs unchanged.\"\n  inputs:"),
    IDENTITY.replace("    amount", "\tamount"),
    IDENTITY.replace("    amount", "     amount"),
    IDENTITY + "emit rust\n",
    IDENTITY + "preserve:\n  stable_time_step\n",
    IDENTITY.replace("emit rust", "emit rust # inline"),
    IDENTITY.replace("amount", "Amount"),
    IDENTITY.rstrip() + "\r",
    BORROW.replace("  outputs:\n    right: borrowed_string", "  outputs:\n    right: string"),
    BORROW.replace("    ready: boolean\n    left:", "    right: borrowed_string\n    left:"),
    BORROW.replace("borrowed_string", "mutable_string"),
    IDENTITY.replace("NativeIdentity", "Unsafe"),
    "x" * 65537,
])
def test_native_rejection_has_no_output(tmp_path, native_tools, source):
    compiler, _, _ = native_tools
    spec = tmp_path / "reject.vibe"
    spec.write_bytes(source.encode("ascii"))
    for mode in ("projection", "rust"):
        result = run(compiler, mode, spec)
        assert result.returncode != 0
        assert result.stdout == b""
        assert b"REJECT:" in result.stderr


def test_source_position_in_diagnostic(tmp_path, native_tools):
    compiler, _, _ = native_tools
    spec = tmp_path / "invalid.vibe"
    spec.write_bytes(("# comment\n" + IDENTITY.replace("    amount:", "     amount:")).encode("ascii"))
    result = run(compiler, "rust", spec)
    assert result.returncode != 0
    assert result.stdout == b""
    assert b"Line 5, Col 6:" in result.stderr
