//! Подготовленные грамматики: разбору текста - свой набор, освободившийся берёт следующий.

use std::sync::{Mutex, MutexGuard, PoisonError};

use pepe_lib::lang::syntax::{Grammars, colors};

use super::{ParseResult, Request};

#[derive(Default)]
pub struct Highlighting(Mutex<Ready>);

#[derive(Default)]
struct Ready {
    /// Номер установки грамматик, с которой наборы готовились.
    installed: u64,
    free: Vec<Grammars>,
    /// Сколько наборов приготовлено с нуля.
    #[cfg(test)]
    made: usize,
}

impl Highlighting {
    fn ready(&self) -> MutexGuard<'_, Ready> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Разбор текста грамматиками не старше установки `installed`.
    pub fn parse(&self, request: &Request, installed: u64) -> Result<ParseResult, String> {
        let (mut grammars, installed) = {
            let mut ready = self.ready();
            if ready.installed < installed {
                *ready = Ready {
                    installed,
                    ..Ready::default()
                };
            }
            #[cfg(test)]
            {
                ready.made += usize::from(ready.free.is_empty());
            }

            (ready.free.pop().unwrap_or_default(), ready.installed)
        };
        let text = request.text.text();
        let parsed = colors(&mut grammars, request.language, text.as_bytes());
        let mut ready = self.ready();
        if ready.installed == installed {
            ready.free.push(grammars);
        }

        parsed
    }

    /// Сколько наборов приготовлено с нуля с последней установки.
    #[cfg(test)]
    pub fn made(&self) -> usize {
        self.ready().made
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use pepe_core::Buffer;

    use super::*;
    use crate::world::Language;

    #[test]
    fn missing_grammar_is_tried_again_after_an_installation() {
        let highlighting = Highlighting::default();
        let missing = Grammars::from([(Language::Rust, Err("нет".into()))]);
        highlighting.ready().free.push(missing);
        let text = Buffer::opaque(Path::new("a.rs")).snapshot();
        let request = Request {
            language: Language::Rust,
            text,
        };
        for (installed, good) in [(0, false), (1, true), (0, true)] {
            highlighting.parse(&request, installed).unwrap();
            let ready = highlighting.ready();
            let [grammars] = &ready.free[..] else {
                panic!("наборов {}", ready.free.len());
            };
            assert_eq!(grammars[&Language::Rust].is_ok(), good, "{installed}");
        }
    }
}
