//! `frame-diff <эталон> <проверяемый> [frames-allowed.txt]`: сравнивает итоги двух редакторов и
//! рассказывает отличия словами; код выхода 1 - разошлись.

use std::{fs, path::Path, process::ExitCode};

use pepe_replay::{Allowed, compare};

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("frame-diff: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (ours, theirs, allowed) = match &words[..] {
        [ours, theirs] => (ours, theirs, None),
        [ours, theirs, allowed] => (ours, theirs, Some(allowed)),
        _ => return Err("надо: frame-diff <эталон> <проверяемый> [frames-allowed.txt]".into()),
    };
    let allowed = match allowed {
        Some(path) => {
            let text = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
            Allowed::parse(&text).map_err(|error| format!("{path}: {error}"))?
        }
        None => Vec::new(),
    };
    let verdict = compare(Path::new(ours), Path::new(theirs), &allowed)
        .map_err(|error| format!("итоги не прочитаны: {error}"))?;
    for line in &verdict.lines {
        println!("{line}");
    }

    Ok(verdict.same)
}
