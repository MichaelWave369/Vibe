#![forbid(unsafe_code)]
//! Independent standalone source frontend for the canonical identity subset.
//! Does not implement packages, Python bridge scoring or general Vibe semantics.

pub const MAX_BYTES: usize = 64 * 1024;
const MAX_FIELDS: usize = 64;
const GOAL: &str = "Return inputs unchanged.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number,
    Boolean,
    OwnedString,
    BorrowedString,
}
impl Kind {
    fn parse(text: &str) -> Result<Self, &'static str> {
        match text {
            "number" => Ok(Self::Number),
            "boolean" => Ok(Self::Boolean),
            "string" => Ok(Self::OwnedString),
            "borrowed_string" => Ok(Self::BorrowedString),
            _ => Err("unsupported field type"),
        }
    }
    fn declared(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::OwnedString => "string",
            Self::BorrowedString => "borrowed_string",
        }
    }
    fn rust(self, origin: usize) -> String {
        match self {
            Self::Number => "f64".to_owned(),
            Self::Boolean => "bool".to_owned(),
            Self::OwnedString => "String".to_owned(),
            Self::BorrowedString => format!("&'v{origin} str"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
}
/// Only the parser may construct a checked model. Each output records the
/// exact input index from which its value and borrow lifetime originate.
#[derive(Debug, PartialEq, Eq)]
pub struct Identity {
    name: String,
    inputs: Vec<Field>,
    output_origins: Vec<usize>,
}
impl Identity {
    pub fn name(&self) -> &str { &self.name }
    pub fn inputs(&self) -> &[Field] { &self.inputs }
    pub fn output_origins(&self) -> &[usize] { &self.output_origins }
}

fn identifier(text: &str) -> bool {
    const RESERVED: &str = "as break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while async await dyn abstract become box do final macro override priv typeof unsized virtual yield try gen union";
    let mut bytes = text.bytes();
    text.len() <= 128
        && matches!(bytes.next(), Some(b'a'..=b'z'))
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !RESERVED.split_whitespace().any(|word| word == text)
}

fn intent_name(text: &str) -> Result<String, &'static str> {
    // Narrower than the Python grammar: a single ASCII alphanumeric word.
    let mut bytes = text.bytes();
    if text.len() > 128 || !matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z'))
        || !bytes.all(|b| b.is_ascii_alphanumeric()) {
        return Err("unsupported intent name");
    }
    let mut name = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i != 0 && ch.is_ascii_uppercase() { name.push('_'); }
        name.push(ch.to_ascii_lowercase());
    }
    if !identifier(&name) { return Err("invalid Rust function name"); }
    Ok(name)
}

fn field(line: &str) -> Result<Field, &'static str> {
    let (name, ty) = line.strip_prefix("    ").ok_or("field indentation")?
        .split_once(": ").ok_or("field syntax")?;
    if !identifier(name) { return Err("unsupported field identifier"); }
    Ok(Field { name: name.to_owned(), kind: Kind::parse(ty)? })
}

/// Strict whole-source grammar: no ignored suffix, directives, comments,
/// package defaults, bridge overrides, constraints or unknown sections.
pub fn parse_source(raw: &[u8]) -> Result<Identity, &'static str> {
    if raw.is_empty() || raw.len() > MAX_BYTES || !raw.is_ascii()
        || raw.contains(&b'\r') || !raw.ends_with(b"\n") {
        return Err("expected bounded ASCII LF source with final newline");
    }
    let source = std::str::from_utf8(raw).map_err(|_| "invalid source encoding")?;
    let mut lines = source.strip_suffix('\n').ok_or("missing final newline")?.split('\n');
    let name = intent_name(lines.next().and_then(|s| s.strip_prefix("intent "))
        .and_then(|s| s.strip_suffix(':')).ok_or("intent header")?)?;
    if lines.next() != Some("  goal: \"Return inputs unchanged.\"")
        || lines.next() != Some("  inputs:") {
        return Err("unsupported goal or input section");
    }
    let mut inputs: Vec<Field> = Vec::new();
    loop {
        let line = lines.next().ok_or("missing output section")?;
        if line == "  outputs:" { break; }
        let f = field(line)?;
        if inputs.len() >= MAX_FIELDS || inputs.iter().any(|v| v.name == f.name) {
            return Err("duplicate or excess input");
        }
        inputs.push(f);
    }
    let mut output_origins = Vec::new();
    loop {
        let line = lines.next().ok_or("missing emit rust")?;
        if line.is_empty() {
            if lines.next() != Some("emit rust") { return Err("unsupported emit section"); }
            break;
        }
        if line == "emit rust" { break; }
        let f = field(line)?;
        let origin = inputs.iter().position(|v| v == &f).ok_or("output has no matching typed input")?;
        if output_origins.contains(&origin) { return Err("duplicate output"); }
        output_origins.push(origin);
    }
    if lines.next().is_some() { return Err("unsupported trailing source"); }
    if inputs.is_empty() || inputs.len() != output_origins.len() {
        return Err("identity requires identical nonempty typed interfaces");
    }
    Ok(Identity { name, inputs, output_origins })
}

pub fn emit_projection(model: &Identity) -> String {
    let mut out = format!("vibe-native-contract-v1\nfunction\t{}\ngoal\tidentity\n", model.name);
    for f in &model.inputs {
        out.push_str(&format!("input\t{}\t{}\n", f.name, f.kind.declared()));
    }
    for &i in &model.output_origins {
        let f = &model.inputs[i];
        out.push_str(&format!("output\t{}\t{}\n", f.name, f.kind.declared()));
    }
    out
}

fn tuple(items: &[String]) -> String {
    if items.len() == 1 { items[0].clone() } else { format!("({})", items.join(", ")) }
}
pub fn emit_rust(model: &Identity) -> String {
    let mut lifetimes = Vec::new();
    let params: Vec<String> = model.inputs.iter().enumerate().map(|(i, f)| {
        if f.kind == Kind::BorrowedString { lifetimes.push(format!("'v{i}")); }
        format!("{}: {}", f.name, f.kind.rust(i))
    }).collect();
    let returns: Vec<String> = model.output_origins.iter().map(|&i| model.inputs[i].kind.rust(i)).collect();
    let expression: Vec<String> = model.output_origins.iter().map(|&i| model.inputs[i].name.clone()).collect();
    let (banner, generics) = if lifetimes.is_empty() {
        ("// Generated by Vibe Native R0.1 (identity contract only).", String::new())
    } else {
        ("// Generated by Vibe Native R0.3 (shared borrowing identity contract).",
         format!("<{}>", lifetimes.join(", ")))
    };
    format!("{banner}\n// {GOAL}\n#![forbid(unsafe_code)]\npub fn {}{}({}) -> {} {{\n    {}\n}}\n",
        model.name, generics, params.join(", "), tuple(&returns), tuple(&expression))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "intent NativeBorrow:\n  goal: \"Return inputs unchanged.\"\n  inputs:\n    left: borrowed_string\n    owned: string\n    right: borrowed_string\n  outputs:\n    right: borrowed_string\n    left: borrowed_string\n    owned: string\n\nemit rust\n";
    #[test]
    fn typed_origin_and_canonical_outputs() {
        let ir = parse_source(SOURCE.as_bytes()).unwrap();
        assert_eq!(ir.name(), "native_borrow");
        assert_eq!(ir.output_origins(), &[2, 0, 1]);
        assert_eq!(ir.inputs()[0].kind, Kind::BorrowedString);
        assert_eq!(emit_rust(&ir), "// Generated by Vibe Native R0.3 (shared borrowing identity contract).\n// Return inputs unchanged.\n#![forbid(unsafe_code)]\npub fn native_borrow<'v0, 'v2>(left: &'v0 str, owned: String, right: &'v2 str) -> (&'v2 str, &'v0 str, String) {\n    (right, left, owned)\n}\n");
        assert_eq!(emit_projection(&ir), "vibe-native-contract-v1\nfunction\tnative_borrow\ngoal\tidentity\ninput\tleft\tborrowed_string\ninput\towned\tstring\ninput\tright\tborrowed_string\noutput\tright\tborrowed_string\noutput\tleft\tborrowed_string\noutput\towned\tstring\n");
    }
    #[test]
    fn rejects_unknown_or_malformed_whole_source() {
        for bad in [
            SOURCE.replace("Return inputs unchanged.", "Do anything."),
            SOURCE.replace("emit rust", "emit python"),
            SOURCE.replace("  outputs:\n    right: borrowed_string", "  outputs:\n    right: string"),
            SOURCE.replace("    owned: string\n    right", "    left: borrowed_string\n    right"),
            SOURCE.replace("    left: borrowed_string\n    owned: string\n\n", "    right: borrowed_string\n    owned: string\n\n"),
            SOURCE.replace("NativeBorrow", "Unsafe"),
            SOURCE.replace("left", "match"),
            SOURCE.replace("left", "Left"),
            SOURCE.replace("borrowed_string", "mutable_string"),
            SOURCE.replace('\n', "\r\n"),
            format!("{SOURCE}bridge:\n  epsilon_floor = 0.99\n"),
            format!("domain hardware\n{SOURCE}"),
            SOURCE.trim_end().to_owned(),
            "x".repeat(MAX_BYTES + 1),
        ] {
            assert!(parse_source(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert!(parse_source(&[0xff]).is_err());
    }
    #[test]
    fn bounds_and_empty_interfaces() {
        let source = |n: usize| {
            let fields: String = (0..n).map(|i| format!("    item{i}: number\n")).collect();
            format!("intent Many:\n  goal: \"{GOAL}\"\n  inputs:\n{fields}  outputs:\n{fields}emit rust\n")
        };
        assert!(parse_source(source(0).as_bytes()).is_err());
        assert!(parse_source(source(64).as_bytes()).is_ok());
        assert!(parse_source(source(65).as_bytes()).is_err());
        assert!(parse_source(SOURCE.replace("left", &"a".repeat(129)).as_bytes()).is_err());
    }
}
