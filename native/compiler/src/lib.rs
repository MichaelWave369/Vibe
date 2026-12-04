#![forbid(unsafe_code)]
//! Independent standalone source frontend for the bounded identity subset.
//! Does not implement packages, Python bridge scoring or general Vibe semantics.

mod lexer;
pub use lexer::Diagnostic;
use lexer::{lex, Token};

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
        && matches!(bytes.next(), Some(b'a'..=b'z' | b'_'))
        && text != "_"
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !RESERVED.split_whitespace().any(|word| word == text)
}

fn intent_name(text: &str) -> Result<String, &'static str> {
    let mut bytes = text.bytes();
    if text.len() > 128 || !matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z'))
        || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err("unsupported intent name");
    }
    // Match Python's collapse of non-alphanumeric runs, then uppercase split.
    let mut collapsed = String::new();
    for ch in text.trim_end_matches('_').chars() {
        if ch != '_' || !collapsed.ends_with('_') { collapsed.push(ch); }
    }
    let mut name = String::new();
    for (i, ch) in collapsed.chars().enumerate() {
        if i != 0 && ch.is_ascii_uppercase() { name.push('_'); }
        name.push(ch.to_ascii_lowercase());
    }
    if !identifier(&name) { return Err("invalid Rust function name"); }
    Ok(name)
}

fn field(token: &Token<'_>) -> Result<Field, Diagnostic> {
    let (name, ty) = token.text.split_once(':').ok_or_else(|| token.error("field syntax"))?;
    let (name, ty) = (name.trim_matches(' '), ty.trim_matches(' '));
    if !identifier(name) { return Err(token.error("unsupported field identifier")); }
    Ok(Field { name: name.to_owned(), kind: Kind::parse(ty).map_err(|e| token.error(e))? })
}

/// Whole-source grammar. Formatting and nonsemantic comments are allowed,
/// but every significant token must be consumed by a supported declaration.
pub fn parse_source(raw: &[u8]) -> Result<Identity, Diagnostic> {
    let tokens = lex(raw)?;
    let mut lines = tokens.iter().peekable();
    let eof = || Diagnostic::new(raw.iter().filter(|&&b| b == b'\n').count()+1, 1, "unexpected end of source");
    let head = lines.next().ok_or_else(eof)?;
    let name = head.text.strip_prefix("intent ").and_then(|s| s.strip_suffix(':'))
        .filter(|_| head.indent == 0).ok_or_else(|| head.error("expected intent header"))?;
    let name = intent_name(name.trim_matches(' ')).map_err(|e| head.error(e))?;
    let mut inputs: Option<Vec<Field>> = None;
    let mut outputs: Option<Vec<(Field, usize)>> = None;
    let mut goal = false;
    while let Some(token) = lines.peek() {
        if token.indent == 0 { break; }
        let token = lines.next().unwrap();
        if token.indent != 2 { return Err(token.error("expected intent item indentation")); }
        if let Some(value) = token.text.strip_prefix("goal:") {
            if goal { return Err(token.error("duplicate goal")); }
            if value.trim_matches(' ') != "\"Return inputs unchanged.\"" {
                return Err(token.error("unsupported goal"));
            }
            goal = true;
            continue;
        }
        let is_input = match token.text {
            "inputs:" => true,
            "outputs:" => false,
            _ => return Err(token.error("unsupported intent item")),
        };
        if (is_input && inputs.is_some()) || (!is_input && outputs.is_some()) {
            return Err(token.error("duplicate interface section"));
        }
        let mut fields: Vec<(Field, usize)> = Vec::new();
        while let Some(next) = lines.peek() {
            if next.indent <= 2 { break; }
            let next = lines.next().unwrap();
            if next.indent != 4 { return Err(next.error("expected field indentation")); }
            let f = field(next)?;
            if fields.len() >= MAX_FIELDS || fields.iter().any(|(v, _)| v.name == f.name) {
                return Err(next.error("duplicate or excess field"));
            }
            fields.push((f, next.line));
        }
        if fields.is_empty() { return Err(token.error("empty interface section")); }
        if is_input { inputs = Some(fields.into_iter().map(|(f, _)| f).collect()); }
        else { outputs = Some(fields); }
    }
    if !goal { return Err(head.error("missing goal")); }
    let inputs = inputs.ok_or_else(|| head.error("missing inputs"))?;
    let outputs = outputs.ok_or_else(|| head.error("missing outputs"))?;
    let emit = lines.next().ok_or_else(eof)?;
    let mut words = emit.text.split(' ').filter(|word| !word.is_empty());
    if emit.indent != 0 || words.next() != Some("emit") || words.next() != Some("rust")
        || words.next().is_some() {
        return Err(emit.error("expected emit rust"));
    }
    if let Some(extra) = lines.next() { return Err(extra.error("unsupported trailing declaration")); }
    let mut output_origins = Vec::new();
    for (f, line) in outputs {
        let origin = inputs.iter().position(|v| v == &f)
            .ok_or_else(|| Diagnostic::new(line, 5, "output has no matching typed input"))?;
        output_origins.push(origin);
    }
    if inputs.len() != output_origins.len() {
        return Err(head.error("identity requires identical nonempty typed interfaces"));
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
            format!("{SOURCE}bridge:\n  epsilon_floor = 0.99\n"),
            format!("domain hardware\n{SOURCE}"),
            "x".repeat(MAX_BYTES + 1),
        ] {
            assert!(parse_source(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert!(parse_source(&[0xff]).is_err());
    }
    #[test]
    fn formatting_is_semantically_inert() {
        let original = parse_source(SOURCE.as_bytes()).unwrap();
        let decorated = format!("# ordinary comment\n\n{}", SOURCE.replace("  inputs:", "  inputs:   \n    # local note")
            .replace(": borrowed_string", ":borrowed_string").replace('\n', "\r\n"));
        assert_eq!(parse_source(decorated.as_bytes()).unwrap(), original);
        assert_eq!(parse_source(SOURCE.trim_end().as_bytes()).unwrap(), original);
        let reversed = "intent NativeBorrow:\n  outputs:\n    right: borrowed_string\n    left: borrowed_string\n    owned: string\n  inputs:\n    left: borrowed_string\n    owned: string\n    right: borrowed_string\n  goal:\"Return inputs unchanged.\"\nemit   rust";
        assert_eq!(parse_source(reversed.as_bytes()).unwrap(), original);
    }
    #[test]
    fn diagnostics_preserve_original_positions_and_reject_ambiguous_comments() {
        let malformed = SOURCE.replace("    left: borrowed_string", "     left: borrowed_string");
        let error = parse_source(malformed.as_bytes()).unwrap_err();
        assert_eq!((error.line, error.column), (4, 6));
        assert!(parse_source(format!("# agentora {{ hidden }}\n{SOURCE}").as_bytes()).is_err());
        assert!(parse_source(SOURCE.replace("  outputs:", "  inputs:\n  outputs:").as_bytes()).is_err());
        assert!(parse_source(SOURCE.replace("  inputs:", "  goal: \"Return inputs unchanged.\"\n  inputs:").as_bytes()).is_err());
        assert!(parse_source(SOURCE.replace("    left: borrowed_string", "\tleft: borrowed_string").as_bytes()).is_err());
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
