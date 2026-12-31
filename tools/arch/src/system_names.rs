//! Правило 7: системные программы, пути и библиотеки названы только в слое платформы. Проверяются
//! исходники всех крейтов, кроме тестов: строки и имена в коде. Комментарии не проверяются.

use std::collections::HashSet;
use std::path::Path;

use quote::ToTokens;
use syn::{Attribute, Item};

use crate::Finding;
use crate::bounds::{flatten_tokens, read_sources, strip_tests, token_positions};

const RULE: &str = "Н7";

/// Слой платформы: файлы и каталоги, где системное на месте. Общие части слоя (проверка окружения,
/// установка) сюда не входят: систему они знают только через её реализацию.
const PLATFORM_LAYER: &[&str] = &[
    "crates/lib/src/platform/mod.rs",
    "crates/lib/src/platform/desktop.rs",
    "crates/lib/src/platform/linux.rs",
    "crates/lib/src/platform/linux/",
    "crates/lib/src/platform/other.rs",
    "crates/pepe/src/system/",
];

/// Слова, которых нет ни в одной строке: программы, пакеты и названия систем.
const WORDS: &[&str] = &[
    "apt",
    "apt-get",
    "dpkg",
    "sudo",
    "pkexec",
    "secret-tool",
    "libsecret-tools",
    "xdg-desktop-portal",
    "xdg-open",
    "sha256sum",
    "systemctl",
    "gsettings",
    "Linux",
    "Ubuntu",
    "Debian",
    "Wayland",
    "X11",
];

/// Программы с именами из обычных слов: нарушение - строка из одного такого имени.
const PROGRAMS: &[&str] = &[
    "sh", "bash", "env", "date", "nice", "ionice", "kill", "ps", "uname", "setsid",
];

/// Начала системных путей и переменных: перед ними в строке не стоит буква, цифра или точка.
const PATHS: &[&str] = &[
    "/bin/", "/dev/", "/etc/", "/proc/", "/run/", "/sys/", "/tmp/", "/usr/", "/var/", ".cache/",
    ".config/", ".local/", "XDG_",
];

/// Последовательности лексем: модули, библиотеки и условия сборки одной системы.
const CODE: &[&[&str]] = &[
    &["os", ":", ":"],
    &["platform", ":", ":", "wayland"],
    &["ashpd"],
    &["inotify"],
    &["rustix"],
    &["smithay_clipboard"],
    &["target_os"],
    &["target_family"],
    &["cfg", "(", "unix"],
    &["cfg", "(", "windows"],
    &["cfg", "!", "(", "unix"],
    &["cfg", "!", "(", "windows"],
];

/// Разрешённое вне слоя: файл, имя, причина.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "crates/ui/src/text/ru/mod.rs",
        "/bin/",
        "образец проверки на sh: его выбирает слой (`shell::CHECK_SAMPLE`)",
    ),
    (
        "crates/ui/src/text/en/mod.rs",
        "/bin/",
        "то же на английском",
    ),
    (
        "crates/lib/src/updates/description.rs",
        "date",
        "поле описания выпуска, а не программа",
    ),
];

/// Проверяет исходники всех крейтов в `crates/` дерева репозитория `root`.
pub fn check(root: &Path, errors: &mut Vec<Finding>) -> Result<(), String> {
    check_with(root, ALLOWED, errors)
}

/// Разрешения, которым в исходниках уже нечего разрешать: файл и имя.
pub fn unused_exceptions(root: &Path) -> Result<Vec<String>, String> {
    let mut errors = Vec::new();
    check_with(root, &[], &mut errors)?;
    let is_used = |file: &str, name: &str| {
        (errors.iter()).any(|it| it.file == file && it.text.ends_with(&format!(": {name}")))
    };
    let unused = ALLOWED
        .iter()
        .filter(|(file, name, _)| !is_used(file, name));

    Ok(unused
        .map(|(file, name, _)| format!("{file}: {name}"))
        .collect())
}

fn check_with(
    root: &Path,
    allowed: &[(&str, &str, &str)],
    errors: &mut Vec<Finding>,
) -> Result<(), String> {
    let mut sources = Vec::new();
    read_sources(&root.join("crates"), "crates/", &mut sources)?;
    sources.retain(|(path, _)| path.split('/').nth(2) == Some("src"));
    let test_modules: HashSet<String> = (sources.iter())
        .flat_map(|(path, syntax)| test_modules(path, syntax))
        .collect();
    for (path, mut syntax) in sources {
        let is_test = test_modules.iter().any(|module| {
            let rest = path.strip_prefix(module.as_str());

            rest.is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
        });
        if is_test || PLATFORM_LAYER.iter().any(|layer| path.starts_with(layer)) {
            continue;
        }
        strip_tests(&mut syntax.items, is_test_only);
        let mut tokens = Vec::new();
        flatten_tokens(syntax.to_token_stream(), &mut tokens);
        check_tokens(&path, &tokens, allowed, errors);
    }

    Ok(())
}

/// Нужен ли элемент только тестам: `#[test]` или `#[cfg(..)]` с `test` или возможностью `tests`.
fn is_test_only(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let text = attribute.to_token_stream().to_string().replace(' ', "");
        let condition = text.strip_prefix("#[cfg(");

        text == "#[test]" || condition.is_some_and(|it| !it.contains("not(") && it.contains("test"))
    })
}

/// Пути без расширения у модулей файла `path`, которые нужны только тестам.
fn test_modules(path: &str, syntax: &syn::File) -> Vec<String> {
    let stem = path.trim_end_matches(".rs");
    let directory = match stem.rsplit_once('/') {
        Some((directory, "mod" | "lib" | "main")) => directory,
        _ => stem,
    };

    (syntax.items.iter())
        .filter_map(|item| match item {
            Item::Mod(module) if module.content.is_none() && is_test_only(&module.attrs) => {
                Some(format!("{directory}/{}", module.ident))
            }
            _ => None,
        })
        .collect()
}

fn check_tokens(
    path: &str,
    tokens: &[(String, usize)],
    allowed: &[(&str, &str, &str)],
    errors: &mut Vec<Finding>,
) {
    let mut report = |line: usize, name: &str| {
        let is_allowed =
            (allowed.iter()).any(|(file, allowed, _)| *file == path && *allowed == name);
        if !is_allowed {
            let text = format!("системное вне слоя платформы: {name}");
            errors.push(Finding::new(RULE, path, line, text));
        }
    };
    for pattern in CODE {
        for index in token_positions(tokens, pattern) {
            report(tokens[index].1, &pattern.concat());
        }
    }
    for (index, (token, line)) in tokens.iter().enumerate() {
        // Комментарий документации - атрибут `doc = "..."`.
        let is_comment = index >= 2 && tokens[index - 2].0 == "doc" && tokens[index - 1].0 == "=";
        if is_comment || !token.contains('"') {
            continue;
        }
        for (name, start) in system_names(token) {
            report(line + token[..start].matches('\n').count(), name);
        }
    }
}

/// Системные имена в записи строки `literal` и их места.
fn system_names(literal: &str) -> Vec<(&'static str, usize)> {
    let text = literal.trim_start_matches(['b', 'c', 'r', '#']);
    let text = text.trim_end_matches('#').trim_matches('"');
    let is_part = |char: char| char.is_alphanumeric() || "_-".contains(char);
    let ends_before = |start: usize| !literal[..start].ends_with(is_part);
    let ends_after = |end: usize| !literal[end..].starts_with(is_part);
    let mut names: Vec<(&str, usize)> = (PROGRAMS.iter())
        .filter(|program| **program == text)
        .map(|program| (*program, 0))
        .collect();
    for word in WORDS {
        let places = literal.match_indices(word).map(|(start, _)| start);
        let places = places.filter(|&start| ends_before(start) && ends_after(start + word.len()));
        names.extend(places.map(|start| (*word, start)));
    }
    for path in PATHS {
        // Каталог бывает назван и без косой черты в конце.
        let stem = path.strip_suffix('/').unwrap_or(path);
        let places = literal.match_indices(stem).map(|(start, _)| start);
        let places = places.filter(|&start| ends_before(start) && !literal[..start].ends_with('.'));
        let places = places.filter(|&start| stem == *path || ends_after(start + stem.len()));
        names.extend(places.map(|start| (*path, start)));
    }

    names
}
