//! Отрицательные образцы `pepe-arch`: каждый `fixtures/<К>-<имя>/` - дерево поверх `fixtures/ok/` с одним
//! нарушением (и, если нужно, `frozen.rs` поверх `fixtures/frozen.rs`); проверка обязана выдать ровно
//! строки `expect.txt` (`Кn файл:строка`). `ok/` проходит чисто; у каждого К1-К19 есть образец.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use pepe_arch::{KS, check};

fn here() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn errors(roots: &[PathBuf], extra: Option<PathBuf>) -> BTreeSet<String> {
    let fixtures = here().join("tests/fixtures");
    let mut frozen = vec![here().join("src/frozen.rs"), fixtures.join("frozen.rs")];
    frozen.extend(extra);
    let report = check(roots, &frozen)
        .unwrap_or_else(|e| panic!("{}: {e}", roots[roots.len() - 1].display()));
    report
        .errors
        .iter()
        .map(|e| format!("{} {}:{}", e.k, e.file, e.line))
        .collect()
}

#[test]
fn ok_is_clean() {
    let got = errors(&[here().join("tests/fixtures/ok")], None);
    assert!(
        got.is_empty(),
        "ok/ с ошибками:\n{}",
        got.into_iter().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn each_fixture_gives_its_error() {
    let fixtures = here().join("tests/fixtures");
    let ok = fixtures.join("ok");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&fixtures)
        .expect("fixtures")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "ok"))
        .collect();
    dirs.sort();
    let mut failures = Vec::new();
    let mut covered = BTreeSet::new();
    for dir in &dirs {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        covered.insert(name.split('-').next().unwrap_or("").to_string());
        let frozen = dir.join("frozen.rs");
        let got = errors(
            &[ok.clone(), dir.clone()],
            frozen.exists().then_some(frozen),
        );
        let want: BTreeSet<String> = std::fs::read_to_string(dir.join("expect.txt"))
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect();
        if want.is_empty() || got != want {
            failures.push(format!(
                "{name}:\n  ждали: {}\n  вышло: {}",
                want.into_iter().collect::<Vec<_>>().join("; "),
                got.into_iter().collect::<Vec<_>>().join("; ")
            ));
        }
    }
    let missing: Vec<&str> = KS
        .iter()
        .copied()
        .filter(|k| !covered.contains(*k))
        .collect();
    assert!(missing.is_empty(), "нет образца у {missing:?}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
