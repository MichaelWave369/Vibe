#![forbid(unsafe_code)]
use std::{env, fs::File, io::Read, path::Path, process::ExitCode};
use vibe_native_verifier::{verify_artifact, MAX_BYTES};

fn bounded_read(path: &Path) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("expected regular file".into());
    }
    let mut data = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() > MAX_BYTES {
        return Err("file too large".into());
    }
    Ok(data)
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: vibe-native-verifier CONTRACT ARTIFACT.rs".into());
    }
    let bytes = bounded_read(Path::new(&args[0]))?;
    let contract = std::str::from_utf8(&bytes).map_err(|_| "contract is not UTF-8")?;
    let artifact = bounded_read(Path::new(&args[1]))?;
    verify_artifact(contract, &artifact).map_err(str::to_owned)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("PASS: canonical bounded identity artifact (projection only; no execution attestation)");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("REJECT: {e}");
            ExitCode::FAILURE
        }
    }
}
