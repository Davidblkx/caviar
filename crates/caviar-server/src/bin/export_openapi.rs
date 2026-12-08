//! Prints the OpenAPI document (`--out <path>` writes it to a file instead).
//!
//! `cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json`

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let out = match (args.next().as_deref(), args.next()) {
        (None, _) => None,
        (Some("--out"), Some(path)) => Some(path),
        _ => {
            eprintln!("usage: export_openapi [--out <path>]");
            return ExitCode::from(2);
        }
    };
    let json = match caviar_server::openapi::api_doc().to_pretty_json() {
        Ok(json) => json + "\n",
        Err(e) => {
            eprintln!("could not serialize the OpenAPI document: {e}");
            return ExitCode::FAILURE;
        }
    };
    match out {
        None => print!("{json}"),
        Some(path) => {
            if let Err(e) = std::fs::write(&path, json) {
                eprintln!("could not write {path}: {e}");
                return ExitCode::FAILURE;
            }
            eprintln!("wrote {path}");
        }
    }
    ExitCode::SUCCESS
}
