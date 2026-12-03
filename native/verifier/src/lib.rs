#![forbid(unsafe_code)]
//! Independent checker of a bounded identity-contract projection and exact
//! artifact bytes. Does not parse Vibe source, assess bridge scores, or execute code.

use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 64 * 1024;
const MAX_FIELDS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Number,
    Boolean,
    Owned,
    Borrowed,
}

impl Kind {
    fn parse(value: &str) -> Result<Self, &'static str> {
        match value {
            "number" => Ok(Self::Number),
            "boolean" => Ok(Self::Boolean),
            "string" => Ok(Self::Owned),
            "borrowed_string" => Ok(Self::Borrowed),
            _ => Err("unsupported field type"),
        }
    }
    fn rust_type(self, index: usize) -> String {
        match self {
            Self::Number => "f64".into(),
            Self::Boolean => "bool".into(),
            Self::Owned => "String".into(),
            Self::Borrowed => format!("&'v{index} str"),
        }
    }
}

fn identifier(value: &str) -> bool {
    const RESERVED: &str = "as break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while async await dyn abstract become box do final macro override priv typeof unsized virtual yield try gen union";
    let mut bytes = value.bytes();
    value.len() <= 128
        && value != "_"
        && matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !RESERVED.split_whitespace().any(|word| word == value)
}

#[derive(Debug)]
struct Contract<'a> {
    name: &'a str,
    inputs: Vec<(&'a str, Kind)>,
    outputs: Vec<(&'a str, Kind)>,
}

fn parse(contract: &str) -> Result<Contract<'_>, &'static str> {
    if contract.len() > MAX_BYTES || !contract.is_ascii() || contract.contains('\r') || !contract.ends_with('\n') {
        return Err("invalid contract encoding or size");
    }
    let mut lines = contract.strip_suffix('\n').ok_or("missing terminator")?.split('\n');
    if lines.next() != Some("vibe-native-contract-v1") {
        return Err("unsupported contract version");
    }
    let name = lines.next().and_then(|l| l.strip_prefix("function\t")).ok_or("missing function")?;
    if !identifier(name) {
        return Err("invalid function identifier");
    }
    if lines.next() != Some("goal\tidentity") {
        return Err("unsupported goal");
    }
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut input_names = BTreeSet::new();
    let mut output_names = BTreeSet::new();
    let mut output_phase = false;
    for line in lines {
        let mut parts = line.split('\t');
        let role = parts.next().ok_or("missing role")?;
        let field = parts.next().ok_or("missing field")?;
        let kind = Kind::parse(parts.next().ok_or("missing type")?)?;
        if parts.next().is_some() || !identifier(field) {
            return Err("malformed field");
        }
        match role {
            "input" if !output_phase => {
                if inputs.len() >= MAX_FIELDS || !input_names.insert(field) {
                    return Err("too many or duplicate inputs");
                }
                inputs.push((field, kind));
            }
            "output" => {
                output_phase = true;
                if outputs.len() >= MAX_FIELDS || !output_names.insert(field) {
                    return Err("too many or duplicate outputs");
                }
                outputs.push((field, kind));
            }
            _ => return Err("unexpected field role or order"),
        }
    }
    if inputs.is_empty() || inputs.len() != outputs.len() {
        return Err("identity requires matching nonempty interfaces");
    }
    let input_types: BTreeMap<_, _> = inputs.iter().copied().collect();
    for (field, kind) in &outputs {
        if input_types.get(field) != Some(kind) {
            return Err("output has no matching typed input");
        }
    }
    Ok(Contract { name, inputs, outputs })
}

fn expected(contract: &Contract<'_>) -> Result<String, &'static str> {
    let mut parameters = Vec::new();
    let mut lifetimes = Vec::new();
    let mut types = BTreeMap::new();
    for (i, (name, kind)) in contract.inputs.iter().enumerate() {
        let ty = kind.rust_type(i);
        if *kind == Kind::Borrowed {
            lifetimes.push(format!("'v{i}"));
        }
        parameters.push(format!("{name}: {ty}"));
        types.insert(*name, ty);
    }
    let output_types: Vec<String> = contract.outputs.iter().map(|(name, _)| {
        types.get(name).cloned().ok_or("unmapped output")
    }).collect::<Result<_, _>>()?;
    let output_names: Vec<&str> = contract.outputs.iter().map(|(name, _)| *name).collect();
    let tuple = |items: &[&str]| if items.len() == 1 { items[0].to_owned() } else { format!("({})", items.join(", ")) };
    let output_type_refs: Vec<&str> = output_types.iter().map(String::as_str).collect();
    let generics = if lifetimes.is_empty() { String::new() } else { format!("<{}>", lifetimes.join(", ")) };
    let banner = if lifetimes.is_empty() {
        "// Generated by Vibe Native R0.1 (identity contract only)."
    } else {
        "// Generated by Vibe Native R0.3 (shared borrowing identity contract)."
    };
    Ok(format!("{banner}\n// Return inputs unchanged.\n#![forbid(unsafe_code)]\npub fn {}{}({}) -> {} {{\n    {}\n}}\n",
        contract.name, generics, parameters.join(", "), tuple(&output_type_refs), tuple(&output_names)))
}

/// Check that artifact bytes are exactly the allowed Rust implementation
/// of the supplied projection. The projection itself is not authenticated.
pub fn verify_artifact(contract: &str, artifact: &[u8]) -> Result<(), &'static str> {
    if artifact.len() > MAX_BYTES {
        return Err("artifact too large");
    }
    let model = parse(contract)?;
    if expected(&model)?.as_bytes() != artifact {
        return Err("artifact differs from canonical identity implementation");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTRACT: &str = "vibe-native-contract-v1\nfunction\tid\ngoal\tidentity\ninput\tx\tnumber\noutput\tx\tnumber\n";
    const CODE: &str = "// Generated by Vibe Native R0.1 (identity contract only).\n// Return inputs unchanged.\n#![forbid(unsafe_code)]\npub fn id(x: f64) -> f64 {\n    x\n}\n";

    #[test]
    fn accepts_canonical_and_rejects_tampering() {
        assert_eq!(verify_artifact(CONTRACT, CODE.as_bytes()), Ok(()));
        assert!(verify_artifact(CONTRACT, CODE.replace("    x\n", "    0.0\n").as_bytes()).is_err());
        assert!(verify_artifact(CONTRACT, &[0xff]).is_err());
    }

    #[test]
    fn rejects_malformed_contracts() {
        for bad in [
            CONTRACT.replace("v1", "v2"),
            CONTRACT.replace("goal\tidentity", "goal\tarbitrary"),
            CONTRACT.replace("output\tx\tnumber", "output\ty\tnumber"),
            CONTRACT.replace("output\tx\tnumber", "output\tx\tstring"),
            CONTRACT.replace("input\tx\tnumber", "input\tx\tnumber\ninput\tx\tnumber"),
            CONTRACT.replace("function\tid", "function\tunsafe"),
            CONTRACT.replace('\n', "\r\n"),
            format!("{CONTRACT}\n"),
            "x".repeat(MAX_BYTES + 1),
        ] {
            assert!(verify_artifact(&bad, CODE.as_bytes()).is_err(), "{bad:?}");
        }
    }
}
