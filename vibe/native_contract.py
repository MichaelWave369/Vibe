"""Export a bounded identity projection for the independent native verifier."""
from pathlib import Path

from .emitter import emit_code
from .generator_rust import rust_function_name, rust_support_error
from .verification_flow import prepare_verification_input
from .verifier import verify


def export_native_contract(path: Path) -> str:
    ir = prepare_verification_input(path=path).ir
    if ir.emit_target != "rust":
        raise ValueError("native contract requires emit rust")
    error = rust_support_error(ir)
    if error:
        raise ValueError(error)
    name = rust_function_name(ir.intent_name)
    if len(ir.inputs) > 64 or any(len(n) > 128 for n in (name, *ir.inputs)):
        raise ValueError("native verifier limits: 64 fields, 128 characters per identifier")
    code, _ = emit_code(ir)
    if not verify(ir, code, use_calibration=False).passed:
        raise ValueError("native contract blocked: bridge preservation gate failed")
    rows = ["vibe-native-contract-v1", f"function\t{name}", "goal\tidentity"]
    rows.extend(f"input\t{n}\t{t}" for n, t in ir.inputs.items())
    rows.extend(f"output\t{n}\t{t}" for n, t in ir.outputs.items())
    return "\n".join(rows) + "\n"
