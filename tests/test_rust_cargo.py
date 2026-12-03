"""Cargo export contract and native build/execution witnesses."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess

import pytest

from vibe.cli import main
from vibe.proof import load_proof_artifact

SOURCE = Path("vibe/examples/native_identity_rust.vibe").read_text(encoding="utf-8")


def _export(tmp_path, source=SOURCE, name="project"):
    spec = tmp_path / "spec.vibe"
    spec.write_text(source, encoding="utf-8")
    dest = tmp_path / name
    assert main(["cargo-export", str(spec), "--out", str(dest)]) == 0
    return dest


def test_cargo_deterministic_proof_and_hashes(tmp_path):
    a = _export(tmp_path, name="a")
    b = _export(tmp_path, name="b")
    files = {p.relative_to(a).as_posix(): p.read_bytes() for p in a.rglob("*") if p.is_file()}
    assert files == {p.relative_to(b).as_posix(): p.read_bytes() for p in b.rglob("*") if p.is_file()}
    assert set(files) == {"Cargo.toml", "Cargo.lock", "src/lib.rs", "tests/identity.rs", "intent.vibe", "intent.vibe.proof.json", ".gitignore", "vibe-export.json"}
    proof = load_proof_artifact(a / "intent.vibe.proof.json")
    assert proof["source_hash"] == hashlib.sha256(files["intent.vibe"]).hexdigest()
    receipt = json.loads(files["vibe-export.json"])
    assert receipt["native_execution_attested"] is False
    assert receipt["sha256"] == {name: hashlib.sha256(data).hexdigest() for name, data in files.items() if name != "vibe-export.json"}


@pytest.mark.parametrize("source", [
    SOURCE.replace("emit rust", "emit python"),
    SOURCE.replace("Return inputs unchanged.", "Invent behavior."),
    SOURCE + "\nbridge:\n  epsilon_floor = 0.7\n  measurement_safe_ratio = 0.99\n",
])
def test_rejected_export_has_no_output(tmp_path, source):
    spec = tmp_path / "rejected.vibe"
    spec.write_text(source, encoding="utf-8")
    dest = tmp_path / "out"
    assert main(["cargo-export", str(spec), "--out", str(dest)]) != 0
    assert not dest.exists()


def test_existing_output_is_never_overwritten(tmp_path):
    dest = _export(tmp_path)
    before = (dest / "src/lib.rs").read_bytes()
    (dest / "keep.txt").write_text("keep", encoding="utf-8")
    assert main(["cargo-export", str(tmp_path / "spec.vibe"), "--out", str(dest)]) != 0
    assert (dest / "src/lib.rs").read_bytes() == before
    assert (dest / "keep.txt").read_text(encoding="utf-8") == "keep"


@pytest.mark.parametrize("source", [
    SOURCE,
    SOURCE.replace("  outputs:\n    amount: number\n    label: string\n    ready: boolean", "  outputs:\n    ready: boolean\n    label: string\n    amount: number"),
    SOURCE.replace("    label: string\n", "").replace("    ready: boolean\n", ""),
])
def test_offline_cargo_build_and_test(tmp_path, source):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.skip("Cargo unavailable; native CI requires it")
    dest = _export(tmp_path, source)
    receipt_before = (dest / "vibe-export.json").read_bytes()
    lock_before = (dest / "Cargo.lock").read_bytes()
    subprocess.run([cargo, "build", "--offline", "--locked"], cwd=dest, check=True, timeout=120)
    subprocess.run([cargo, "test", "--offline", "--locked"], cwd=dest, check=True, timeout=120)
    assert (dest / "Cargo.lock").read_bytes() == lock_before
    assert (dest / "vibe-export.json").read_bytes() == receipt_before
