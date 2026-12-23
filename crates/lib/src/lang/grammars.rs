//! Загружает грамматики tree-sitter: библиотеку `<имя>.so` с символом `tree_sitter_<имя>` и правила
//! подсветки `<имя>.scm`. У выпущенной версии они лежат в каталоге `grammars` рядом с программой, у
//! собранной из исходников - в `~/.local/share/pepe/grammars`, куда их ставит `tools/grammars.py`.
//! В тестах грамматики вкомпилированы.

use crate::text::Phrase;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Файл в каталоге грамматик: версии крейтов, из которых они собраны.
const VERSIONS_FILE: &str = "versions";

/// Версии крейтов грамматик, с которыми собран редактор.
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
    let has_grammars = entries
        .into_iter()
        .any(|entry| entry.path().extension().is_some_and(|it| it == "so"));
    let installed_versions = crate::infra::util::read_text(&directory.join(VERSIONS_FILE));

    has_grammars && installed_versions.unwrap_or_default().trim() != versions
}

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
    let grammar_load = {
        #[cfg(not(feature = "tests"))]
        {
            let directory = directory().ok_or(crate::text::t(crate::text::UiText::NoHome))?;
            installed(&directory, name)
        }
        #[cfg(feature = "tests")]
        Ok(bundled(name))
    };
    if grammar_load.is_ok() {
        loaded_grammars.insert(name.to_owned(), grammar_load.clone());
    }

    grammar_load
}

/// Файл грамматики `name`, если `load` её найдёт.
pub fn available(name: &str) -> Option<PathBuf> {
    let path = directory()?.join(format!("{name}.so"));
    #[cfg(not(feature = "tests"))]
    let is_available = path.is_file();
    #[cfg(feature = "tests")]
    let is_available = true;

    is_available.then_some(path)
}

/// Грамматика `name` из каталога `directory`. Принятая библиотека не выгружается: язык ссылается
/// на её данные.
#[cfg_attr(feature = "tests", allow(dead_code))]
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

#[cfg(feature = "tests")]
pub fn bundled(name: &str) -> (tree_sitter::Language, String) {
    let typescript = || {
        format!(
            "{}\n{}",
            tree_sitter_typescript::HIGHLIGHTS_QUERY,
            tree_sitter_javascript::HIGHLIGHT_QUERY
        )
    };
    let (language, rules): (tree_sitter::Language, String) = match name {
        "bash" => (
            tree_sitter_bash::LANGUAGE.into(),
            tree_sitter_bash::HIGHLIGHT_QUERY.into(),
        ),
        "c" => (
            tree_sitter_c::LANGUAGE.into(),
            tree_sitter_c::HIGHLIGHT_QUERY.into(),
        ),
        "cpp" => (
            tree_sitter_cpp::LANGUAGE.into(),
            format!(
                "{}\n{}",
                tree_sitter_c::HIGHLIGHT_QUERY,
                tree_sitter_cpp::HIGHLIGHT_QUERY
            ),
        ),
        "css" => (
            tree_sitter_css::LANGUAGE.into(),
            tree_sitter_css::HIGHLIGHTS_QUERY.into(),
        ),
        "diff" => (
            tree_sitter_diff::LANGUAGE.into(),
            tree_sitter_diff::HIGHLIGHTS_QUERY.into(),
        ),
        "go" => (
            tree_sitter_go::LANGUAGE.into(),
            tree_sitter_go::HIGHLIGHTS_QUERY.into(),
        ),
        "graphql" => (tree_sitter_graphql::LANGUAGE.into(), String::new()),
        "html" => (
            tree_sitter_html::LANGUAGE.into(),
            tree_sitter_html::HIGHLIGHTS_QUERY.into(),
        ),
        "ini" => (
            tree_sitter_ini::LANGUAGE.into(),
            tree_sitter_ini::HIGHLIGHTS_QUERY.into(),
        ),
        "java" => (
            tree_sitter_java::LANGUAGE.into(),
            tree_sitter_java::HIGHLIGHTS_QUERY.into(),
        ),
        "javascript" => (
            tree_sitter_javascript::LANGUAGE.into(),
            tree_sitter_javascript::HIGHLIGHT_QUERY.into(),
        ),
        "json" => (
            tree_sitter_json::LANGUAGE.into(),
            tree_sitter_json::HIGHLIGHTS_QUERY.into(),
        ),
        "lua" => (
            tree_sitter_lua::LANGUAGE.into(),
            tree_sitter_lua::HIGHLIGHTS_QUERY.into(),
        ),
        "make" => (
            tree_sitter_make::LANGUAGE.into(),
            tree_sitter_make::HIGHLIGHTS_QUERY.into(),
        ),
        "mysql_sql" => (
            zippa_db_tree_sitter::LANGUAGE_MYSQL.into(),
            zippa_db_tree_sitter::HIGHLIGHTS_QUERY_MYSQL.into(),
        ),
        "php" => (
            tree_sitter_php::LANGUAGE_PHP.into(),
            tree_sitter_php::HIGHLIGHTS_QUERY.into(),
        ),
        "python" => (
            tree_sitter_python::LANGUAGE.into(),
            tree_sitter_python::HIGHLIGHTS_QUERY.into(),
        ),
        "ruby" => (
            tree_sitter_ruby::LANGUAGE.into(),
            tree_sitter_ruby::HIGHLIGHTS_QUERY.into(),
        ),
        "rust" => (
            tree_sitter_rust::LANGUAGE.into(),
            tree_sitter_rust::HIGHLIGHTS_QUERY.into(),
        ),
        "toml" => (
            tree_sitter_toml_ng::LANGUAGE.into(),
            tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into(),
        ),
        "tsx" => (tree_sitter_typescript::LANGUAGE_TSX.into(), typescript()),
        "typescript" => (
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            typescript(),
        ),
        "xml" => (
            tree_sitter_xml::LANGUAGE_XML.into(),
            tree_sitter_xml::XML_HIGHLIGHT_QUERY.into(),
        ),
        "yaml" => (
            tree_sitter_yaml::LANGUAGE.into(),
            tree_sitter_yaml::HIGHLIGHTS_QUERY.into(),
        ),
        other => panic!("нет грамматики {other}"),
    };

    (language, rules)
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
