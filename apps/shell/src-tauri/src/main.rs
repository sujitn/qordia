//! The Qordia desktop shell. It is a composition root only: it builds adapters, injects them
//! into the runtime and registers commands. It holds no logic.
#![forbid(unsafe_code)]
// Release builds are GUI apps on Windows: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    match tauri::Builder::default().run(tauri::generate_context!()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("qordia-shell failed to start: {error}");
            ExitCode::FAILURE
        }
    }
}
