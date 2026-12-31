//! `pepe-arch` проверяет по исходникам, что `crates/pepe` не нарушает границ между модулями, а
//! системные программы и пути названы только в слое платформы, а каждая рисующая часть `pepe-ui`
//! проходит перебор длинными текстами. Ещё - что сообщения составлены из слов интерфейса, надписи
//! стоят в рамках, строка состояния не читает чужих видов, путь от git не теряет байтов, а в именах файлов видно каждый знак.
//! Исходники разбирает `syn`.

mod bounds;
mod git_paths;
mod labels;
mod shown_names;
mod surfaces;
mod system_names;

pub use bounds::{RULES, Report, check};
pub use surfaces::unused_elements;

/// Исключения из правил, которым в дереве `root` уже нечего разрешать.
pub fn unused_exceptions(root: &std::path::Path) -> Result<Vec<String>, String> {
    let mut unused = system_names::unused_exceptions(root)?;
    unused.extend(labels::unused_exceptions(root)?);

    Ok(unused)
}

/// Нарушение правила `rule` в строке `line` файла `file`.
#[derive(Clone, Debug)]
pub struct Finding {
    pub rule: &'static str,
    pub file: String,
    pub line: usize,
    pub text: String,
}

impl Finding {
    pub fn new(rule: &'static str, file: &str, line: usize, text: impl Into<String>) -> Finding {
        Finding {
            rule,
            file: file.to_string(),
            line,
            text: text.into(),
        }
    }
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}: {}: {}",
            self.file, self.line, self.rule, self.text
        )
    }
}
