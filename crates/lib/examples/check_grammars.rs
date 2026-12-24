//! Проверяет каталог грамматик: каждая грамматика редактора загружается из него так же, как в
//! редакторе, и правила подсветки есть у каждого языка. Запуск: check_grammars <каталог>. Код
//! выхода 1 - какая-то не загрузилась.

use std::{path::Path, process::ExitCode};

use pepe_lib::lang::{grammars, syntax::Language};

fn main() -> ExitCode {
    let Some(directory) = std::env::args_os().nth(1) else {
        eprintln!("запуск: check_grammars <каталог>");
        return ExitCode::from(2);
    };
    let (mut loaded_count, mut failed_count) = (0, 0);
    for (name, languages) in Language::grammars() {
        // Языку без своих правил подсветки остаются правила рядом с грамматикой.
        let needs_rules = languages
            .iter()
            .any(|language| !language.has_own_highlights());
        match grammars::installed(Path::new(&directory), name) {
            Ok((_, rules)) if rules.trim().is_empty() && needs_rules => {
                eprintln!("{name}: нет правил подсветки {name}.scm");
                failed_count += 1;
            }
            Ok(_) => loaded_count += 1,
            Err(error) => {
                eprintln!("{name}: {error}");
                failed_count += 1;
            }
        }
    }
    println!("загружено {loaded_count}, не загружено {failed_count}");

    match failed_count {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
