//! Подготовленные грамматики: разбору текста - свой набор, освободившийся берёт следующий.

use std::sync::{Mutex, MutexGuard, PoisonError};

use pepe_lib::lang::syntax::{Grammars, colors};

use super::{HighlightRequest, ParseResult};

#[derive(Default)]
pub struct GrammarPool(Mutex<PoolState>);

#[derive(Default)]
struct PoolState {
    /// Номер установки грамматик, с которой наборы готовились.
    installed: u64,
    free: Vec<Grammars>,
    /// Сколько наборов приготовлено с нуля.
    #[cfg(test)]
    created_count: usize,
}

impl GrammarPool {
    fn lock_state(&self) -> MutexGuard<'_, PoolState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Разбор текста грамматиками не старше установки `installed`.
    pub fn parse(&self, request: &HighlightRequest, installed: u64) -> Result<ParseResult, String> {
        let (mut grammars, installed) = {
            let mut ready = self.lock_state();
            if ready.installed < installed {
                *ready = PoolState {
                    installed,
                    ..PoolState::default()
                };
            }
            #[cfg(test)]
            {
                ready.created_count += usize::from(ready.free.is_empty());
            }

            (ready.free.pop().unwrap_or_default(), ready.installed)
        };
        let text = request.text.text();
        let parsed = colors(&mut grammars, request.language, text.as_bytes());
        let mut ready = self.lock_state();
        if ready.installed == installed {
            ready.free.push(grammars);
        }

        parsed
    }

    /// Сколько наборов приготовлено с нуля с последней установки.
    #[cfg(test)]
    pub fn created_count(&self) -> usize {
        self.lock_state().created_count
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use pepe_core::Buffer;

    use super::*;
    use crate::system::Language;

    #[test]
    fn missing_grammar_is_tried_again_after_an_installation() {
        let highlighting = GrammarPool::default();
        let missing = Grammars::from([(Language::Rust, Err("нет".into()))]);
        highlighting.lock_state().free.push(missing);
        let text = Buffer::without_text(Path::new("a.rs")).snapshot();
        let request = HighlightRequest {
            language: Language::Rust,
            text,
        };
        for (installed, good) in [(0, false), (1, true), (0, true)] {
            highlighting.parse(&request, installed).unwrap();
            let ready = highlighting.lock_state();
            let [grammars] = &ready.free[..] else {
                panic!("наборов {}", ready.free.len());
            };
            assert_eq!(grammars[&Language::Rust].is_ok(), good, "{installed}");
        }
    }
}
