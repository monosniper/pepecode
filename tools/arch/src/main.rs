//! Команда `pepe-arch [каталог] [-v]`: печатает нарушения границ `crates/pepe`, а с `-v` - ещё и
//! граф сообщений и чтений.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let root = arguments.iter().find(|argument| !argument.starts_with('-'));
    let root = root.map_or_else(|| PathBuf::from("."), PathBuf::from);
    match pepe_arch::check(&root) {
        Ok(report) => {
            if arguments.iter().any(|argument| argument == "-v") {
                print!("{}", report.graph);
            }
            report
                .errors
                .iter()
                .for_each(|finding| println!("{finding}"));
            match report.errors.is_empty() {
                true => ExitCode::SUCCESS,
                false => ExitCode::FAILURE,
            }
        }
        Err(error) => {
            eprintln!("pepe-arch: {error}");
            ExitCode::FAILURE
        }
    }
}
