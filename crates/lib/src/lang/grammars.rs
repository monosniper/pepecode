//! Загружает грамматики tree-sitter: динамическую библиотеку `<имя>` с символом `tree_sitter_<имя>` и правила
//! подсветки `<имя>.scm`. У выпущенной версии они лежат в каталоге `grammars` рядом с программой, у
//! собранной из исходников - в `grammars` каталога данных, куда их ставит `tools/grammars.py`.
//! Для тестов они собраны туда же, где сам крейт (`build.rs`).

use crate::platform::LIBRARY_EXTENSION;
use crate::text::Phrase;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

/// Файл в каталоге грамматик: версии крейтов, из которых они собраны.
const VERSIONS_FILE: &str = "versions";

/// Версии крейтов грамматик из описаний языков, с которыми собран редактор.
const VERSIONS: &str = env!("PEPE_GRAMMAR_VERSIONS");

/// Каталог грамматик программы `executable`: рядом с ней, если он там есть, иначе общий, в каталоге
/// данных `data`.
fn directory_of(executable: Option<&Path>, data: Option<PathBuf>) -> Option<PathBuf> {
    let own_directory = executable.and_then(|path| Some(path.parent()?.join("grammars")));

    own_directory
        .filter(|directory| directory.is_dir())
        .or_else(|| Some(data?.join("grammars")))
}

/// Каталог, откуда берутся грамматики.
fn directory() -> Option<PathBuf> {
    if cfg!(feature = "tests") {
        return Some(PathBuf::from(concat!(env!("OUT_DIR"), "/grammars")));
    }
    let executable = std::env::current_exe().ok();

    directory_of(executable.as_deref(), crate::platform::data())
}

/// Собраны ли установленные грамматики из других версий крейтов, чем те, с которыми собран
/// редактор. Пустой каталог не устарел: грамматик в нём ещё нет.
pub fn are_outdated() -> bool {
    directory().is_some_and(|directory| is_outdated(&directory, VERSIONS))
}

fn is_outdated(directory: &Path, versions: &str) -> bool {
    let entries = std::fs::read_dir(directory).into_iter().flatten().flatten();
    let has_grammars = entries.into_iter().any(|entry| {
        entry
            .path()
            .extension()
            .is_some_and(|it| it == LIBRARY_EXTENSION)
    });
    let installed_versions = crate::infra::util::read_text(&directory.join(VERSIONS_FILE));

    has_grammars && installed_versions.unwrap_or_default().trim() != versions
}

type GrammarLoad = Result<(tree_sitter::Language, String), String>;

/// Грамматика `name` и её собственные правила подсветки. Загруженная хранится до конца запуска, а
/// отказ - нет, чтобы грамматику можно было поставить и загрузить без перезапуска.
pub fn load(name: &str) -> GrammarLoad {
    static LOADED: LazyLock<Mutex<HashMap<String, GrammarLoad>>> = LazyLock::new(Default::default);
    let loaded_grammars = || LOADED.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some(grammar_load) = loaded_grammars().get(name) {
        return grammar_load.clone();
    }
    // Загрузка идёт без замка: остальные потоки берут уже загруженное, не дожидаясь её. Два потока
    // могут загрузить одну грамматику, но библиотеку система откроет одну.
    let directory = directory().ok_or(crate::text::t(crate::text::UiText::NoHome))?;
    let grammar_load = installed(&directory, name);
    if grammar_load.is_ok() {
        loaded_grammars().insert(name.to_owned(), grammar_load.clone());
    }

    grammar_load
}

/// Имя файла грамматики `name`.
pub fn file_name(name: &str) -> String {
    format!("{name}.{LIBRARY_EXTENSION}")
}

/// Файл грамматики `name`, если `load` её найдёт.
pub fn available(name: &str) -> Option<PathBuf> {
    let path = directory()?.join(file_name(name));

    path.is_file().then_some(path)
}

/// Грамматика `name` из каталога `directory`. Принятая библиотека не выгружается: язык ссылается
/// на её данные.
pub fn installed(directory: &Path, name: &str) -> GrammarLoad {
    let path = directory.join(file_name(name));
    let shown_path = crate::platform::home().map_or_else(
        || path.display().to_string(),
        |home| crate::infra::dirs::shorten_home(&path, &home),
    );
    if !path.is_file() {
        return Err(Phrase::NoGrammarFile(&shown_path).to_string());
    }
    // SAFETY: библиотека - грамматика tree-sitter, её код при загрузке ничего не делает.
    let library = unsafe { libloading::Library::new(&path) }.map_err(|error| {
        Phrase::GrammarFailed {
            name: &shown_path,
            error: &error,
        }
        .to_string()
    })?;
    let symbol = format!("tree_sitter_{name}");
    // SAFETY: символ грамматики - функция без аргументов, возвращающая `TSLanguage`.
    let language_function =
        unsafe { library.get::<unsafe extern "C" fn() -> *const ()>(symbol.as_bytes()) }.map_err(
            |error| {
                Phrase::GrammarFailed {
                    name: &shown_path,
                    error: &error,
                }
                .to_string()
            },
        )?;
    // SAFETY: указатель на статические данные библиотеки: отвергнутая грамматика не переживает её, а
    // принятая не выгружается.
    let language = unsafe { tree_sitter::Language::from_raw(language_function().cast()) };
    let abi = language.abi_version();
    let supported_versions =
        tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION..=tree_sitter::LANGUAGE_VERSION;
    if !supported_versions.contains(&abi) {
        return Err(Phrase::GrammarAbi {
            name: &shown_path,
            abi,
            min: *supported_versions.start(),
            max: *supported_versions.end(),
        }
        .to_string());
    }
    let rules = match crate::infra::util::read_text(&directory.join(format!("{name}.scm"))) {
        Ok(rules) => rules,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(Phrase::GrammarFailed {
                name: &shown_path,
                error: &error,
            }
            .to_string());
        }
    };
    // Язык ссылается на данные библиотеки. Отвергнутая библиотека выгружается, и новая по тому же
    // пути загрузится без перезапуска.
    std::mem::forget(library);

    Ok((language, rules))
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use super::*;

    /// Собирает в `directory` грамматику `x` версии `abi`.
    fn build(directory: &Path, abi: u32) {
        let (source, library) = (directory.join("x.c"), directory.join("new.so"));
        let code = format!(
            "static const unsigned language[4096] = {{{abi}}};\n\
             const void *tree_sitter_x(void) {{ return language; }}\n"
        );
        fs::write(&source, code).unwrap();
        let mut compiler = Command::new("cc");
        compiler.args(["-shared", "-fPIC", "-o"]);
        assert!(
            compiler
                .args([&library, &source])
                .status()
                .unwrap()
                .success()
        );
        fs::rename(library, directory.join("x.so")).unwrap();
    }

    #[test]
    fn own_grammars_come_before_the_shared_ones() {
        let directory = crate::infra::util::TempDir::new("grammar-directory");
        let (executable, data) = (directory.join("pepe"), directory.join("data"));
        let directory_now = |data| directory_of(Some(&executable), data);
        assert_eq!(directory_now(None), None);
        assert_eq!(
            directory_now(Some(data.clone())),
            Some(data.join("grammars"))
        );
        fs::create_dir(directory.join("grammars")).unwrap();
        assert_eq!(directory_now(Some(data)), Some(directory.join("grammars")));
    }

    #[test]
    fn grammars_of_other_versions_are_outdated() {
        let directory = crate::infra::util::TempDir::new("grammar-versions");
        assert!(!is_outdated(&directory.join("missing"), "a@1"));
        assert!(!is_outdated(&directory, "a@1"));
        fs::write(directory.join("a.so"), "").unwrap();
        assert!(is_outdated(&directory, "a@1"));
        fs::write(directory.join(VERSIONS_FILE), "a@1\n").unwrap();
        assert!(!is_outdated(&directory, "a@1"));
        assert!(is_outdated(&directory, "a@2"));
    }

    /// Метку пишет скрипт, а сверяет её редактор: списки версий у них одинаковы.
    #[test]
    fn script_writes_the_versions_the_editor_expects() {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/grammars.py");
        let output = Command::new("python3")
            .args([script, "--versions"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), VERSIONS);
        assert!(VERSIONS.contains("tree-sitter-rust@"), "{VERSIONS}");
    }

    /// Каталог, который собрал скрипт, редактор принимает целиком.
    #[test]
    fn built_grammars_are_available_and_up_to_date() {
        assert!(!are_outdated());
        for (name, _) in crate::lang::syntax::Language::grammars() {
            assert!(available(name).is_some(), "{name}");
        }
        assert_eq!(available("missing"), None);
    }

    #[test]
    fn rejected_grammar_can_be_replaced_without_a_restart() {
        let directory = crate::infra::util::TempDir::new("grammar-replaced");
        for abi in [1, 2] {
            build(&directory, abi);
            let error = installed(&directory, "x").err().unwrap();
            assert!(error.contains(&format!(" {abi}")), "{abi}: {error}");
        }
    }

    #[test]
    fn unreadable_rules_are_not_taken_for_missing_ones() {
        let directory = crate::infra::util::TempDir::new("grammar-rules");
        build(&directory, tree_sitter::LANGUAGE_VERSION as u32);
        fs::create_dir(directory.join("x.scm")).unwrap();
        let error = installed(&directory, "x").err().unwrap();
        let reason = crate::text::t(crate::text::UiText::NotRegularFile);
        assert!(error.contains(reason), "{error}");
        fs::remove_dir(directory.join("x.scm")).unwrap();
        assert_eq!(installed(&directory, "x").unwrap().1, "");
    }
}
