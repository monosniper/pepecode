//! Подготовленные грамматики. Каждый идущий разбор занимает свой набор, а потом возвращает его для
//! следующих.

use std::sync::{Mutex, MutexGuard, PoisonError};

use pepe_lib::{
    infra::failure::Failure,
    lang::syntax::{Grammars, parse_snapshot},
};

use super::{HighlightRequest, Language, ParseResult};

#[derive(Default)]
pub struct GrammarPool(Mutex<PoolState>);

#[derive(Default)]
struct PoolState {
    /// Номер установки грамматик, после которой готовились наборы.
    install_number: u64,
    free: Vec<Grammars>,
    /// Ошибки грамматик, которые достались разборам в фоне: о них ещё не сказано.
    unreported_failures: Vec<(Language, Failure)>,
    /// Сколько наборов приготовлено с нуля.
    #[cfg(test)]
    created_count: usize,
}

impl PoolState {
    /// Запоминает ошибку, доставшуюся разбору в фоне, и отдаёт её первому обычному разбору `parsed`
    /// языка.
    fn pass_failure<T>(
        &mut self,
        language: Language,
        parsed: Result<T, Failure>,
        is_background: bool,
    ) -> Result<T, Failure> {
        let failures = &mut self.unreported_failures;
        let failure_index = failures.iter().position(|(failed, _)| *failed == language);
        match (&parsed, failure_index) {
            (Err(error), None) if is_background => {
                log!("{}: {error}", language.id());
                failures.push((language, error.clone()));
            }
            (_, Some(index)) if !is_background => return Err(failures.remove(index).1),
            _ => {}
        }

        parsed
    }
}

impl GrammarPool {
    fn lock_state(&self) -> MutexGuard<'_, PoolState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Разбирает текст, правленый - по изменённому. Наборы, подготовленные до установки
    /// `install_number`, выбрасывает. Набор сообщает об ошибке грамматики один раз; если она
    /// досталась разбору `is_background`, её вернёт и следующий обычный разбор языка.
    pub fn parse(
        &self,
        request: &HighlightRequest,
        install_number: u64,
        is_background: bool,
    ) -> Result<ParseResult, Failure> {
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
        let previous = request.previous.as_ref();
        let parsed = parse_snapshot(&mut grammars, &request.languages, &request.text, previous);
        let mut state = self.lock_state();
        if state.install_number != install_number {
            return parsed;
        }
        state.free.push(grammars);

        state.pass_failure(request.languages.main(), parsed, is_background)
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
    use pepe_ui::text::UiText;

    /// Ошибка грамматики досталась разбору в фоне: первый обычный разбор языка сообщает о ней, а
    /// следующие молчат.
    #[test]
    fn failure_of_a_background_parse_is_reported_by_the_next_one() {
        let mut state = PoolState::default();
        let failed = Err::<(), Failure>(UiText::NoGrammar.into());
        let mut pass =
            |language, parsed, is_background| state.pass_failure(language, parsed, is_background);
        assert_eq!(pass(Language::Rust, failed.clone(), true), failed);
        assert_eq!(pass(Language::Rust, Ok(()), true), Ok(()));
        assert_eq!(pass(Language::Python, Ok(()), false), Ok(()));
        assert_eq!(pass(Language::Rust, Ok(()), false), failed);
        assert_eq!(pass(Language::Rust, Ok(()), false), Ok(()));
        assert_eq!(pass(Language::Python, failed.clone(), false), failed);
        assert_eq!(pass(Language::Python, Ok(()), false), Ok(()));
    }

    #[test]
    fn missing_grammar_is_tried_again_after_an_installation() {
        let grammar_pool = GrammarPool::default();
        let grammars = Grammars::from([(Language::Rust, Err(UiText::NoGrammar.into()))]);
        grammar_pool.lock_state().free.push(grammars);
        let text = Buffer::without_text(Path::new("a.rs")).snapshot();
        let request = HighlightRequest {
            languages: Language::Rust.into(),
            text,
            previous: None,
        };
        for (install_number, is_ready) in [(0, false), (1, true), (0, true)] {
            grammar_pool.parse(&request, install_number, false).unwrap();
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
