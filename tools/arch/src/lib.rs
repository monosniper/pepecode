//! `pepe-arch`: границы `crates/pepe` по исходникам, разбор `syn`.

mod bounds;

pub use bounds::{RULES, Report, check};

/// Нарушение: правило, файл и строка, что не так.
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
