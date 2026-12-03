"""Typed ownership projection for Vibe Native R0.3.

A shared borrowed string returned by the identity contract must originate
from the corresponding input. Each borrowed input gets its own lifetime.
No mutable references, general expressions, or lifetime inference yet.
"""
from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING, Literal

if TYPE_CHECKING:
    from .ir import IR

BORROWED_STRING = "borrowed_string"
OWNERSHIP_TYPES = {
    "number": ("f64", "copy"),
    "boolean": ("bool", "copy"),
    "string": ("String", "move"),
    BORROWED_STRING: ("str", "shared_borrow"),
}


@dataclass(frozen=True, slots=True)
class RustOwnershipField:
    name: str
    declared_type: str
    ownership: Literal["copy", "move", "shared_borrow", "unsupported"]
    rust_type: str
    lifetime: str | None = None
    source_input: str | None = None


@dataclass(frozen=True, slots=True)
class RustOwnershipIR:
    inputs: tuple[RustOwnershipField, ...]
    outputs: tuple[RustOwnershipField, ...]
    lifetimes: tuple[str, ...]


def lower_rust_ownership(ir: IR) -> RustOwnershipIR:
    def field(name: str, kind: str, lifetime: str | None, origin: str | None) -> RustOwnershipField:
        rust_type, ownership = OWNERSHIP_TYPES.get(kind, ("", "unsupported"))
        if ownership == "shared_borrow":
            rust_type = f"&{lifetime} str" if lifetime else ""
        return RustOwnershipField(name, kind, ownership, rust_type, lifetime, origin)

    inputs = tuple(
        field(name, kind, f"'v{i}" if kind == BORROWED_STRING else None, None)
        for i, (name, kind) in enumerate(ir.inputs.items())
    )
    by_name = {f.name: f for f in inputs}
    outputs = []
    for name, kind in ir.outputs.items():
        source = by_name.get(name)
        matched = source is not None and source.declared_type == kind
        outputs.append(field(name, kind, source.lifetime if matched else None, name if matched else None))
    return RustOwnershipIR(inputs, tuple(outputs), tuple(f.lifetime for f in inputs if f.lifetime is not None))
