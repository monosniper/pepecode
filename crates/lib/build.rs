//! Записывает в сборку версии крейтов грамматик из `Cargo.lock`: с ними сверяется метка
//! установленных грамматик (`lang::grammars`).

use std::{env, fs, path::Path};

fn main() {
    let root = env::var("CARGO_MANIFEST_DIR").unwrap();
    let lock_path = Path::new(&root).join("../../Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock_path.display());
    let lock = fs::read_to_string(lock_path).unwrap();
    println!(
        "cargo:rustc-env=PEPE_GRAMMAR_VERSIONS={}",
        grammar_versions(&lock)
    );
}

/// Крейты грамматик с версиями через пробел, по порядку имён. То же пишет `tools/grammars.py`.
fn grammar_versions(lock: &str) -> String {
    let mut versions: Vec<String> = (lock.split("[[package]]"))
        .filter_map(|package| {
            let value = |key: &str| {
                let line = package.lines().find_map(|line| line.strip_prefix(key))?;

                Some(line.trim_matches(['=', ' ', '"']))
            };
            let (name, version) = (value("name")?, value("version")?);
            let is_grammar = name.contains("tree-sitter-") || name.ends_with("-tree-sitter");

            (is_grammar && name != "tree-sitter-language").then(|| format!("{name}@{version}"))
        })
        .collect();
    versions.sort();

    versions.join(" ")
}
