//! Проверяет каталог грамматик: каждая грамматика редактора загружается из него так же, как в
//! редакторе. Запуск: check_grammars <каталог>. Код выхода 1 - какая-то не загрузилась.

use std::{path::Path, process::ExitCode};

use pepe_lib::lang::{grammars, syntax::Language};

fn main() -> ExitCode {
    let Some(directory) = std::env::args_os().nth(1) else {
        eprintln!("запуск: check_grammars <каталог>");
        return ExitCode::from(2);
    };
    let names = Language::grammars().into_iter().map(|(name, _)| name);
    let (mut loaded_count, mut failed_count) = (0, 0);
    for name in names {
        match grammars::installed(Path::new(&directory), name) {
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
