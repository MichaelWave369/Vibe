#![forbid(unsafe_code)]
use std::{env, fs::{self, File}, io::{self, Read, Write}, path::Path, process::ExitCode};
use vibe_native_compiler::{emit_projection, emit_rust, parse_source, MAX_BYTES};

fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    // This standalone CLI assumes a trusted local filesystem, not adversarial
    // concurrent path replacement. Reject obvious non-regular inputs up front.
    if !fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("expected regular source file".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES { return Err("source too large".into()); }
    Ok(bytes)
}
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 2 || !matches!(args[0].to_str(), Some("projection" | "rust")) {
        return Err("usage: vibe-native-compiler projection|rust SOURCE.vibe".into());
    }
    let bytes = read_source(Path::new(&args[1]))?;
    let ir = parse_source(&bytes).map_err(|e| e.to_string())?;
    let output = if args[0].to_str() == Some("projection") { emit_projection(&ir) } else { emit_rust(&ir) };
    if output.len() > MAX_BYTES { return Err("output too large".into()); }
    io::stdout().lock().write_all(output.as_bytes()).map_err(|e| e.to_string())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("REJECT: {e}"); ExitCode::FAILURE }
    }
}
