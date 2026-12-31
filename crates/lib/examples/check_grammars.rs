//! Проверяет каталог грамматик: каждая грамматика редактора загружается из него так же, как в
//! редакторе, и у каждого языка есть правила подсветки, которые к ней подходят. О своих правилах
//! языка, которые к ней не подошли, только предупреждает: редактор обходится без них.
//! Запуск: check_grammars <каталог>. Код выхода 1 - какая-то не загрузилась.

use std::{path::Path, process::ExitCode};

use pepe_lib::lang::{
    grammars,
    syntax::{Language, RulesKind, check_highlights, refused_rules},
};

fn main() -> ExitCode {
    let Some(directory) = std::env::args_os().nth(1) else {
        eprintln!("запуск: check_grammars <каталог>");
        return ExitCode::from(2);
    };
    let (mut loaded_count, mut failed_count) = (0, 0);
    if grammars::is_outdated(Path::new(&directory)) {
        eprintln!("грамматики собраны не из тех версий, что ждёт редактор");
        failed_count += 1;
    }
    for (name, languages) in Language::grammars() {
        match grammars::installed(Path::new(&directory), name) {
            Ok((grammar, rules))
                if rules.trim().is_empty()
                    && languages
                        .iter()
                        .any(|it| it.needs_grammar_highlights(&grammar)) =>
            {
                eprintln!("{name}: нет правил подсветки {name}.scm");
                failed_count += 1;
            }
            Ok((grammar, rules)) => {
                let failures: Vec<_> = (languages.iter())
                    .filter_map(|&it| Some((it, check_highlights(it, &grammar, &rules).err()?)))
                    .collect();
                for &language in languages.iter() {
                    for (kind, error) in refused_rules(language, &grammar, &rules) {
                        let kind = match kind {
                            RulesKind::Highlights => "подсветки",
                            RulesKind::Injections => "вставок",
                        };
                        eprintln!("{name}: свои правила {kind} {language:?} не взяты: {error}");
                    }
                }
                for (language, error) in &failures {
                    eprintln!("{name}: правила подсветки {language:?}: {error}");
                }
                match failures.is_empty() {
                    true => loaded_count += 1,
                    false => failed_count += 1,
                }
            }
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
