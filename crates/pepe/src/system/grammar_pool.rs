//! Подготовленные грамматики. Каждый идущий разбор занимает свой набор, а потом возвращает его для
//! следующих.

use std::sync::{Mutex, MutexGuard, PoisonError};

use pepe_lib::lang::syntax::{Grammars, parse};

use super::{HighlightRequest, ParseResult};

#[derive(Default)]
pub struct GrammarPool(Mutex<PoolState>);

#[derive(Default)]
struct PoolState {
    /// Номер установки грамматик, после которой готовились наборы.
    install_number: u64,
    free: Vec<Grammars>,
    /// Сколько наборов приготовлено с нуля.
    #[cfg(test)]
    created_count: usize,
}

impl GrammarPool {
    fn lock_state(&self) -> MutexGuard<'_, PoolState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Разбирает текст. Наборы, подготовленные до установки `install_number`, выбрасывает.
    pub fn parse(
        &self,
        request: &HighlightRequest,
        install_number: u64,
    ) -> Result<ParseResult, String> {
        let (mut grammars, install_number) = {
            let mut state = self.lock_state();
            if state.install_number < install_number {
                *state = PoolState {
                    install_number,
                    ..PoolState::default()
                };
            }
            #[cfg(test)]
            {
                state.created_count += usize::from(state.free.is_empty());
            }

            (state.free.pop().unwrap_or_default(), state.install_number)
        };
        let text = request.text.text();
        let parsed = parse(&mut grammars, request.language, text.as_bytes());
        let mut state = self.lock_state();
        if state.install_number == install_number {
            state.free.push(grammars);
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
        let grammar_pool = GrammarPool::default();
        let grammars = Grammars::from([(Language::Rust, Err("нет".into()))]);
        grammar_pool.lock_state().free.push(grammars);
        let text = Buffer::without_text(Path::new("a.rs")).snapshot();
        let request = HighlightRequest {
            language: Language::Rust,
            text,
        };
        for (install_number, is_ready) in [(0, false), (1, true), (0, true)] {
            grammar_pool.parse(&request, install_number).unwrap();
            let state = grammar_pool.lock_state();
            let [grammars] = &state.free[..] else {
                panic!("наборов {}", state.free.len());
            };
            assert_eq!(
                grammars[&Language::Rust].is_ok(),
                is_ready,
                "{install_number}"
            );
        }
    }
}
