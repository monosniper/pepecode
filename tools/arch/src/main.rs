//! `pepe-arch [каталог]` - критерии К1-К19 (plan.md, раздел 4): таблица, ошибки `файл:строка: Кn: что`,
//! код выхода 1 при любой ошибке. `--write-matrix` - матрицы К14/К19 в `ARCHITECTURE.md` (по заданию
//! мастера), `--ratchets` - нынешние храповики текстом для `frozen.rs`, `-v` - матрицы К14/К19.
//! Образцы: `pepe-arch <ok> <образец> --frozen <файл>` - несколько корней, поздний заменяет файлы.
//! `pepe-arch next [каталог] [-v]` - границы `crates/next`, `-v` - граф сообщений и чтений.
//! `pepe-arch protocols [каталог] [-v]` - сверка `docs/protocols/` (перенос `check_protocols.py`).

use std::path::PathBuf;
use std::process::ExitCode;

use pepe_arch::{BEGIN, END, check, frozen_paths, next, protocols, table};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    // Корни по порядку (поздний заменяет файлы раннего), `--frozen F` - дополнительные заморозки.
    let mut roots = Vec::new();
    let mut extra = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--frozen" => extra.extend(it.next().map(PathBuf::from)),
            "protocols" | "next" => {}
            other if !other.starts_with('-') => roots.push(PathBuf::from(other)),
            _ => {}
        }
    }
    if roots.is_empty() {
        roots.push(PathBuf::from("."));
    }
    let root = roots.last().cloned().unwrap_or_default();
    if flag("protocols") {
        return match protocols::check(&root) {
            Ok(out) => {
                if flag("-v") {
                    out.verbose.iter().for_each(|l| println!("{l}"));
                }
                out.errors.iter().for_each(|e| println!("{e}"));
                println!("{}", out.summary);
                if out.errors.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(e) => {
                eprintln!("pepe-arch protocols: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if flag("next") {
        return match next::check(&root) {
            Ok(report) => {
                if flag("-v") {
                    print!("{}", report.graph);
                }
                report.errors.iter().for_each(|e| println!("{e}"));
                match report.errors.is_empty() {
                    true => ExitCode::SUCCESS,
                    false => ExitCode::FAILURE,
                }
            }
            Err(e) => {
                eprintln!("pepe-arch next: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let report = match check(&roots, &frozen_paths(&roots[0], &extra)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("pepe-arch: {e}");
            return ExitCode::FAILURE;
        }
    };
    if flag("--ratchets") {
        print!("{}", report.ratchets);
        return ExitCode::SUCCESS;
    }
    if flag("--write-matrix") {
        let path = root.join("ARCHITECTURE.md");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let block = format!("{BEGIN}\n{}{END}", report.matrix);
        let text = match text
            .split_once(BEGIN)
            .and_then(|(head, rest)| rest.split_once(END).map(|(_, tail)| (head, tail)))
        {
            Some((head, tail)) => format!("{head}{block}{tail}"),
            None => format!("{}\n\n## Кто кому шлёт\n\n{block}\n", text.trim_end()),
        };
        if let Err(e) = std::fs::write(&path, text) {
            eprintln!("pepe-arch: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    print!("{}", table(&report));
    if flag("-v") {
        print!("\n{}", report.matrix);
    }
    for e in &report.errors {
        println!("{e}");
    }
    if report.errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        println!("ошибок {}", report.errors.len());
        ExitCode::FAILURE
    }
}
