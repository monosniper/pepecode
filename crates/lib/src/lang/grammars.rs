//! Загружает грамматики tree-sitter: динамическую библиотеку `<имя>` с символом `tree_sitter_<имя>` и
//! правила подсветки `<имя>.scm`. Они лежат в каталоге `grammars` рядом с программой: их кладёт туда
//! сборка (`build.rs`, `tools/grammars.py`). Если каталога нет, берутся из `grammars` каталога данных.
//! Грамматика не той версии или размера, чем в её метке `<имя>.version`, не загружается, а
//! повреждённый набор собирается заново (`restore`), если рядом исходники.

use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};

use super::languages::GrammarRules;
use crate::{
    infra::{failure::Failure, process},
    lang::syntax::Language,
    platform::{
        LIBRARY_EXTENSION,
        requirements::{PACKAGE_INSTALL_TIMEOUT, installer_result},
    },
    text::{Phrase, UiText, shown},
};

/// Каталог грамматик в каталоге программы `executable`.
fn own_directory(executable: &Path) -> Option<PathBuf> {
    Some(executable.parent()?.join("grammars"))
}

/// Каталог грамматик программы `executable`: рядом с ней, если он там есть, иначе общий, в каталоге
/// данных `data`.
fn directory_of(executable: Option<&Path>, data: Option<PathBuf>) -> Option<PathBuf> {
    executable
        .and_then(own_directory)
        .filter(|directory| directory.is_dir())
        .or_else(|| Some(data?.join("grammars")))
}

/// Каталог, откуда берутся грамматики. Тестам его вшивает сборка: они лежат не рядом с программой.
fn directory() -> Option<PathBuf> {
    if let Some(directory) = option_env!("PEPE_GRAMMARS") {
        return Some(directory.into());
    }
    let executable = std::env::current_exe().ok();

    directory_of(executable.as_deref(), crate::platform::data())
}

/// Грамматика, которую редактор не возьмёт: языки, которые остались без подсветки, и почему.
#[derive(Clone, Debug, PartialEq)]
pub struct GrammarFault {
    pub languages: Vec<Language>,
    pub failure: Failure,
}

/// Грамматики языков редактора, которых нет в каталоге грамматик или которые ему не подходят.
pub fn faults() -> Vec<GrammarFault> {
    let directory = directory();

    (Language::grammars().into_iter())
        .filter_map(|(rules, languages)| {
            let opened = match &directory {
                Some(directory) => open(directory, rules).map(drop),
                None => Err(UiText::NoHome.into()),
            };

            opened
                .err()
                .map(|failure| GrammarFault { languages, failure })
        })
        .collect()
}

/// Собирает набор рядом с программой заново из исходников, из которых собрана она сама; целое не
/// трогает. У выпущенной версии исходников нет, и она говорит, что её нужно переустановить.
/// Вызывать только из фонового потока.
pub fn restore() -> Result<(), Failure> {
    let executable = std::env::current_exe()?;
    let home = crate::platform::home().unwrap_or_default();
    let places = script_above(&executable).zip(own_directory(&executable));
    let Some((script, directory)) = places else {
        return Err(UiText::ReinstallEditor.into());
    };
    let Some(python) = process::tool("python3", &home) else {
        return Err(Phrase::InstallProgram("python3".into()).into());
    };
    let arguments: [OsString; 2] = [script.into(), directory.into()];
    let outcome = process::run(
        python.as_os_str(),
        &arguments,
        None,
        None,
        PACKAGE_INSTALL_TIMEOUT,
    );

    installer_result(outcome)
}

/// Скрипт грамматик исходников, внутри которых собрана программа `binary`: каталог сборки бывает
/// вложен в `target` глубже обычного.
fn script_above(binary: &Path) -> Option<PathBuf> {
    let is_source = |directory: &&Path| directory.join("languages/rust/language.toml").is_file();
    let script = (binary.ancestors().find(is_source))?.join("tools/grammars.py");

    script.is_file().then_some(script)
}

type GrammarLoad = Result<(tree_sitter::Language, String), Failure>;

/// Грамматика `rules` и её собственные правила подсветки. Загруженная хранится до конца запуска, а
/// отказ - нет, чтобы восстановленную можно было загрузить без перезапуска.
pub fn load(rules: &GrammarRules) -> GrammarLoad {
    static LOADED: LazyLock<Mutex<HashMap<&'static str, GrammarLoad>>> =
        LazyLock::new(Default::default);
    let loaded_grammars = || LOADED.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some(grammar_load) = loaded_grammars().get(rules.name) {
        return grammar_load.clone();
    }
    // Загрузка идёт без замка: остальные потоки берут уже загруженное, не дожидаясь её. Два потока
    // могут загрузить одну грамматику, но библиотеку система откроет одну.
    let directory = directory().ok_or(UiText::NoHome)?;
    let grammar_load = installed(&directory, rules);
    if grammar_load.is_ok() {
        loaded_grammars().insert(rules.name, grammar_load.clone());
    }

    grammar_load
}

/// Имя файла грамматики `name`.
pub fn file_name(name: &str) -> String {
    format!("{name}.{LIBRARY_EXTENSION}")
}

/// Файл грамматики `rules`, если он есть и по метке тот, которого ждёт редактор.
pub fn available(rules: &GrammarRules) -> Option<PathBuf> {
    let directory = directory()?;

    is_expected(&directory, rules).then(|| directory.join(file_name(rules.name)))
}

/// Сходятся ли версия и размер библиотеки с первой строкой её метки. Размер отличает недописанный
/// файл: система открыла бы и его, а процесс упал бы на пропавших страницах.
fn is_expected(directory: &Path, rules: &GrammarRules) -> bool {
    let stamp = directory.join(format!("{}.version", rules.name));
    let stamp = crate::infra::util::read_text(&stamp).unwrap_or_default();
    let library = std::fs::metadata(directory.join(file_name(rules.name)));

    library.is_ok_and(|library| {
        let expected_label = format!("{} {}", rules.version, library.len());

        library.is_file() && stamp.lines().next() == Some(&expected_label)
    })
}

/// Открытая библиотека грамматики. Язык ссылается на её данные и читает их, даже когда исчезает,
/// поэтому стоит первым: поля исчезают по порядку.
struct OpenedGrammar {
    language: tree_sitter::Language,
    library: libloading::Library,
}

/// Грамматика `rules` из каталога `directory`, если она та, которую ждёт редактор.
fn open(directory: &Path, rules: &GrammarRules) -> Result<OpenedGrammar, Failure> {
    let path = directory.join(file_name(rules.name));
    let shown_path = shown_path(&path);
    let not_loaded = || Phrase::GrammarFailed(Arc::clone(&shown_path));
    if !path.is_file() {
        return Err(Phrase::NoGrammarFile(shown_path).into());
    }
    if !is_expected(directory, rules) {
        return Err(Phrase::GrammarMismatch(shown_path).into());
    }
    // SAFETY: библиотека - грамматика tree-sitter, её код при загрузке ничего не делает.
    let library = unsafe { libloading::Library::new(&path) }
        .map_err(|error| Failure::new(not_loaded(), error))?;
    let symbol = format!("tree_sitter_{}", rules.name);
    // SAFETY: символ грамматики - функция без аргументов, возвращающая `TSLanguage`.
    let language_function =
        unsafe { library.get::<unsafe extern "C" fn() -> *const ()>(symbol.as_bytes()) }
            .map_err(|error| Failure::new(not_loaded(), error))?;
    // SAFETY: указатель на статические данные библиотеки, а она переживает язык (`OpenedGrammar`).
    let language = unsafe { tree_sitter::Language::from_raw(language_function().cast()) };
    let abi = language.abi_version();
    let supported_versions =
        tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION..=tree_sitter::LANGUAGE_VERSION;
    if !supported_versions.contains(&abi) {
        return Err(Phrase::GrammarAbi {
            name: shown_path,
            abi,
            min: *supported_versions.start(),
            max: *supported_versions.end(),
        }
        .into());
    }

    Ok(OpenedGrammar { language, library })
}

fn shown_path(path: &Path) -> Arc<str> {
    shown(crate::platform::home().map_or_else(
        || path.display().to_string(),
        |home| crate::infra::dirs::shorten_home(path, &home),
    ))
}

/// Грамматика `rules` из каталога `directory`. Принятая библиотека не выгружается: язык ссылается
/// на её данные.
pub fn installed(directory: &Path, rules: &GrammarRules) -> GrammarLoad {
    let grammar = open(directory, rules)?;
    let highlights = directory.join(format!("{}.scm", rules.name));
    let highlights = match crate::infra::util::read_text(&highlights) {
        Ok(highlights) => highlights,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            let path = shown_path(&directory.join(file_name(rules.name)));

            return Err(Failure::from(error).of(Phrase::GrammarFailed(path)));
        }
    };
    // Отвергнутая библиотека выгружается, и новая по тому же пути загрузится без перезапуска.
    let OpenedGrammar { language, library } = grammar;
    std::mem::forget(library);

    Ok((language, highlights))
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use super::*;

    const X: GrammarRules = GrammarRules {
        name: "x",
        version: "x@1",
        highlights: "",
        extra_highlights: "",
        injections: "",
        nested: &[],
    };

    /// Пишет метку грамматики `x`, собранной из `version`.
    fn stamp(directory: &Path, version: &str) {
        let size = fs::metadata(directory.join("x.so")).unwrap().len();
        fs::write(
            directory.join("x.version"),
            format!("{version} {size}\nx\n"),
        )
        .unwrap();
    }

    /// Собирает в `directory` грамматику `x`, у которой версия ABI - `abi`.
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
        stamp(directory, X.version);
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

    /// Чужая версия, недописанный файл и файл без метки не загружаются.
    #[test]
    fn grammar_that_differs_from_its_stamp_is_refused() {
        let directory = crate::infra::util::TempDir::new("grammar-stamp");
        let refusal = || installed(&directory, &X).err().map(|it| it.text);
        let path = shown_path(&directory.join("x.so"));
        assert_eq!(
            refusal(),
            Some(Phrase::NoGrammarFile(path.clone()).into()),
            "файла нет"
        );
        let mismatch = Some(Phrase::GrammarMismatch(path).into());
        build(&directory, tree_sitter::LANGUAGE_VERSION as u32);
        assert_eq!(refusal(), None);
        stamp(&directory, "x@2");
        assert_eq!(refusal(), mismatch, "другая версия");
        stamp(&directory, X.version);
        let library = fs::read(directory.join("x.so")).unwrap();
        // Принятая библиотека отображена в память: файл заменяется, а не пишется поверх.
        let replace = |contents: &[u8]| {
            fs::remove_file(directory.join("x.so")).unwrap();
            fs::write(directory.join("x.so"), contents).unwrap();
        };
        replace(&library[..library.len() / 2]);
        assert_eq!(refusal(), mismatch, "файл недописан");
        replace(&library);
        assert_eq!(refusal(), None);
        fs::remove_file(directory.join("x.version")).unwrap();
        assert_eq!(refusal(), mismatch, "метки нет");
    }

    /// Набор, который собрала сборка, редактор принимает целиком.
    #[test]
    fn built_grammars_have_no_faults() {
        assert_eq!(faults(), []);
        for (rules, _) in Language::grammars() {
            assert!(available(rules).is_some(), "{}", rules.name);
        }
        assert_eq!(available(&X), None);
    }

    /// Скрипт собирает заново только повреждённое и убирает то, чего нет в описаниях.
    #[test]
    fn script_repairs_only_what_is_broken() {
        let built = PathBuf::from(env!("PEPE_GRAMMARS"));
        let directory = crate::infra::util::TempDir::new("grammar-repair");
        for entry in fs::read_dir(&built).unwrap() {
            let path = entry.unwrap().path();
            fs::copy(&path, directory.join(path.file_name().unwrap())).unwrap();
        }
        let contents = |directory: &Path, name: &str| fs::read(directory.join(name)).ok();
        fs::write(directory.join("json.so"), "").unwrap();
        fs::write(directory.join("diff.scm"), "").unwrap();
        fs::remove_file(directory.join("toml.version")).unwrap();
        for name in ["gone.so", "gone.scm", "gone.version"] {
            fs::write(directory.join(name), "").unwrap();
        }
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/grammars.py");
        let run = || {
            let mut python = Command::new("python3");
            let output = python.arg(script).arg(&*directory).output().unwrap();
            assert!(output.status.success(), "{output:?}");

            String::from_utf8(output.stdout).unwrap()
        };
        let report = run();
        assert!(report.contains("собрано: 3,"), "{report}");
        let names = ["json.so", "diff.scm", "toml.version"];
        for name in names {
            assert_eq!(contents(&directory, name), contents(&built, name), "{name}");
        }
        let count = |directory: &Path| fs::read_dir(directory).unwrap().count();
        assert_eq!(count(&directory), count(&built));
        assert!(run().contains("собрано: 0,"));
    }

    /// `target/release/pepe` и `target/<система>/release/pepe` собраны из одних исходников.
    #[test]
    fn script_of_grammars_is_found_from_any_depth() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let script = Some(source.join("tools/grammars.py"));
        for binary in [
            "target/release/pepe",
            "target/x86_64-unknown-linux-gnu/release/pepe",
        ] {
            assert_eq!(script_above(&source.join(binary)), script, "{binary}");
        }
        assert_eq!(script_above(Path::new("/usr/bin/pepe")), None);
    }

    #[test]
    fn rejected_grammar_can_be_replaced_without_a_restart() {
        let directory = crate::infra::util::TempDir::new("grammar-replaced");
        for abi in [1, 2] {
            build(&directory, abi);
            let error = installed(&directory, &X).err().unwrap();
            assert!(
                error.full_text().contains(&format!(" {abi}")),
                "{abi}: {error}"
            );
        }
    }

    #[test]
    fn unreadable_rules_are_not_taken_for_missing_ones() {
        let directory = crate::infra::util::TempDir::new("grammar-rules");
        build(&directory, tree_sitter::LANGUAGE_VERSION as u32);
        fs::create_dir(directory.join("x.scm")).unwrap();
        let error = installed(&directory, &X).err().unwrap();
        let reason = crate::text::t(UiText::NotRegularFile);
        assert!(error.full_text().contains(reason), "{error}");
        fs::remove_dir(directory.join("x.scm")).unwrap();
        assert_eq!(installed(&directory, &X).unwrap().1, "");
    }
}
