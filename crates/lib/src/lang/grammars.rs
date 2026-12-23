//! Загружает грамматики tree-sitter из каталога `~/.local/share/pepe/grammars`: библиотеку
//! `<имя>.so` с символом `tree_sitter_<имя>` и правила подсветки `<имя>.scm`. Их собирает и ставит
//! `tools/grammars.py`. Для тестов они собраны туда же, где сам крейт (`build.rs`).

use crate::text::Phrase;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

type GrammarLoad = Result<(tree_sitter::Language, String), String>;

/// Грамматика `name` и её собственные правила подсветки. Загруженная хранится до конца запуска, а
/// отказ - нет, чтобы грамматику можно было поставить и загрузить без перезапуска.
pub fn load(name: &str) -> GrammarLoad {
    static LOADED: Mutex<Option<HashMap<String, GrammarLoad>>> = Mutex::new(None);
    let mut loaded_grammars = LOADED.lock().unwrap_or_else(|poison| poison.into_inner());
    let loaded_grammars = loaded_grammars.get_or_insert_with(HashMap::new);
    if let Some(grammar_load) = loaded_grammars.get(name) {
        return grammar_load.clone();
    }
    #[cfg(not(feature = "tests"))]
    let directory = crate::platform::data()
        .ok_or(crate::text::t(crate::text::UiText::NoHome))?
        .join("grammars");
    #[cfg(feature = "tests")]
    let directory = PathBuf::from(concat!(env!("OUT_DIR"), "/grammars"));
    let grammar_load = installed(&directory, name);
    if grammar_load.is_ok() {
        loaded_grammars.insert(name.to_owned(), grammar_load.clone());
    }

    grammar_load
}

/// Файл грамматики `name`, если `load` её найдёт.
pub fn available(name: &str) -> Option<PathBuf> {
    let path = crate::platform::data()?
        .join("grammars")
        .join(format!("{name}.so"));
    #[cfg(not(feature = "tests"))]
    let is_available = path.is_file();
    #[cfg(feature = "tests")]
    let is_available = true;

    is_available.then_some(path)
}

/// Грамматика `name` из каталога `directory`. Принятая библиотека не выгружается: язык ссылается
/// на её данные.
pub fn installed(directory: &Path, name: &str) -> GrammarLoad {
    let path = directory.join(format!("{name}.so"));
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
    // Язык ссылается на данные библиотеки. Отвергнутая библиотека выгружается, и новая по тому же
    // пути загрузится без перезапуска.
    std::mem::forget(library);
    let rules = crate::infra::util::read_text(&directory.join(format!("{name}.scm")));
    let rules = rules.unwrap_or_default();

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
    fn rejected_grammar_can_be_replaced_without_a_restart() {
        let directory = crate::infra::util::TempDir::new("grammar-replaced");
        for abi in [1, 2] {
            build(&directory, abi);
            let error = installed(&directory, "x").err().unwrap();
            assert!(error.contains(&format!(" {abi}")), "{abi}: {error}");
        }
    }
}
