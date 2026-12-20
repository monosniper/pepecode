//! `pepe-arch [каталог] [-v]` - границы `crates/pepe`, `-v` - граф сообщений и чтений.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = args.iter().find(|a| !a.starts_with('-'));
    let root = root.map_or_else(|| PathBuf::from("."), PathBuf::from);
    match pepe_arch::check(&root) {
        Ok(report) => {
            if args.iter().any(|a| a == "-v") {
                print!("{}", report.graph);
            }
            report.errors.iter().for_each(|e| println!("{e}"));
            match report.errors.is_empty() {
                true => ExitCode::SUCCESS,
                false => ExitCode::FAILURE,
            }
        }
        Err(e) => {
            eprintln!("pepe-arch: {e}");
            ExitCode::FAILURE
        }
    }
}
