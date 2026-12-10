//! Клавиши открытой строки ввода: переключатели поиска, строка замены, Enter и Esc, ход по
//! вхождениям, набор в поле.

use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{PromptKind, asked};
use crate::{editor::input_field::KeyOutcome, paint::SearchToggle, search::Finder};

/// Что делать после клавиши в строке ввода.
#[derive(Debug, PartialEq)]
pub(crate) enum PromptStep {
    /// Строки ввода нет или клавиша ей не нужна.
    Nothing,
    Redraw,
    /// Текст поля изменился: списки и поиск идут за ним.
    Refresh,
    Switch(SearchToggle),
    ToggleReplace,
    ReplaceOne,
    /// Набранное в поле настройки записывается.
    TypedSetting,
    Dismiss,
    SelectFound,
    /// Выполнить набранное; `true` - с Shift.
    Submit(bool),
    /// Шаг по вхождениям поиска в файле.
    Jump(isize),
    /// Ctrl+C или Ctrl+X (`true`) в поле: выделенное поля.
    Copy(bool, Option<String>),
    Paste(u64),
}

/// Клавиша строки ввода: нажатая `key`, её текст, буква по месту клавиши, автоповтор.
pub(crate) struct PromptKey<'a> {
    pub(crate) key: &'a Key,
    pub(crate) text: Option<&'a str>,
    pub(crate) letter: Option<char>,
    pub(crate) repeat: bool,
    pub(crate) modifiers: ModifiersState,
    /// Под строкой список: быстрое открытие и выбор ветки.
    pub(crate) listed: bool,
}

impl Finder {
    /// Клавиша при открытой строке ввода.
    pub(crate) fn prompt_key(&mut self, pressed: PromptKey) -> PromptStep {
        let PromptKey {
            key,
            text,
            letter,
            repeat,
            modifiers,
            listed,
        } = pressed;
        let Some(prompt) = self.prompt_mut() else {
            return PromptStep::Nothing;
        };
        let searching = matches!(prompt.ask, PromptKind::Find | PromptKind::Grep);
        let (ctrl, alt, shift) = (
            modifiers.control_key(),
            modifiers.alt_key(),
            modifiers.shift_key(),
        );
        // Переключатели поиска - Alt с буквой по месту клавиши.
        let switch = match letter {
            Some('c') => Some(SearchToggle::Case),
            Some('w') => Some(SearchToggle::Word),
            Some('r') => Some(SearchToggle::Regex),
            _ => None,
        };
        if let Some(switch) = switch.filter(|_| searching && alt && !ctrl) {
            return PromptStep::Switch(switch);
        }
        // Строку замены открывает и закрывает её сочетание: Ctrl+R в файле, Ctrl+Shift+R по
        // проекту.
        let replacer = if shift {
            PromptKind::Grep
        } else {
            PromptKind::Find
        };
        if ctrl && letter == Some('r') && prompt.ask == replacer {
            return PromptStep::ToggleReplace;
        }
        let find = prompt.ask == PromptKind::Find;
        match key {
            Key::Named(NamedKey::Tab) if prompt.replace.is_some() => {
                prompt.on_replace = !prompt.on_replace;
                return PromptStep::Redraw;
            }
            Key::Named(NamedKey::Enter) if find && prompt.on_replace => {
                return PromptStep::ReplaceOne;
            }
            // Набранное в поле настройки не теряется ни одним путём закрытия.
            Key::Named(NamedKey::Escape) if prompt.ask == PromptKind::Gitlab => {
                return PromptStep::TypedSetting;
            }
            Key::Named(NamedKey::Escape) => return PromptStep::Dismiss,
            Key::Named(NamedKey::Enter) if find && alt => return PromptStep::SelectFound,
            // Удержание Enter не запускает поиск по проекту раз за разом.
            Key::Named(NamedKey::Enter) if listed || !repeat || find => {
                return PromptStep::Submit(shift);
            }
            Key::Named(NamedKey::Enter) => return PromptStep::Nothing,
            // По вхождениям поиска в файле ходят и стрелки, и F3.
            Key::Named(NamedKey::ArrowDown) if find => return PromptStep::Jump(1),
            Key::Named(NamedKey::ArrowUp) if find => return PromptStep::Jump(-1),
            Key::Named(NamedKey::F3) if find => {
                return PromptStep::Jump(if shift { -1 } else { 1 });
            }
            // Сочетание, открывшее эту строку ввода, закрывает её.
            _ if ctrl
                && letter
                    .filter(|letter| !matches!(letter, 'a' | 'c' | 'x' | 'v'))
                    .and_then(|letter| asked(letter, shift))
                    == Some(prompt.ask) =>
            {
                return PromptStep::Dismiss;
            }
            _ => {}
        }
        match prompt.typing().key(key, text, letter, modifiers) {
            KeyOutcome::Passed => PromptStep::Nothing,
            KeyOutcome::Moved => PromptStep::Redraw,
            KeyOutcome::Edited => PromptStep::Refresh,
            KeyOutcome::Copy(cut) => PromptStep::Copy(cut, prompt.typing().selected_text()),
            KeyOutcome::Paste => PromptStep::Paste(prompt.id),
        }
    }

    /// Открытая строка поиска в файле снова берёт клавиши: искомое - `selected`, если есть, и
    /// поле поиска, а не замены. `false` - строка поиска в файле не открыта.
    pub(crate) fn refind(&mut self, selected: Option<String>) -> bool {
        let Some(prompt) = (self.prompt_mut()).filter(|prompt| prompt.ask == PromptKind::Find)
        else {
            return false;
        };
        if let Some(text) = selected {
            prompt.field.set(text);
        }
        prompt.on_replace = false;

        true
    }

    /// Нажатие в поле `id` строки ввода в символе `at`: `count` - какое нажатие подряд,
    /// `extend` - с Shift. Клавиши - у этого поля.
    pub(crate) fn press_field(&mut self, id: usize, at: usize, count: usize, extend: bool) {
        if let Some(prompt) = self.prompt_mut() {
            prompt.field_mut(id).press(at, count, extend);
            prompt.on_replace = id == 1 && prompt.replace.is_some();
        }
    }

    /// Выделение поля `id` тянется к символу `at`; `false` - строки ввода нет.
    pub(crate) fn pull_field(&mut self, id: usize, at: usize) -> bool {
        let Some(prompt) = self.prompt_mut() else {
            return false;
        };
        prompt.field_mut(id).place(at, true);

        true
    }

    /// Вставка из буфера обмена в строку ввода `id`, если она ещё открыта: первая строка
    /// текста. `false` - строка закрыта.
    pub(crate) fn paste_typed(&mut self, id: u64, text: &str) -> bool {
        let Some(prompt) = self.prompt_mut().filter(|prompt| prompt.id == id) else {
            return false;
        };
        prompt
            .typing()
            .insert(text.lines().next().unwrap_or_default().trim());

        true
    }

    /// Клавиши строки поиска в файле - у текста (`text`) или у её поля; `true` - сменились.
    pub(crate) fn keys_in_text(&mut self, text: bool) -> bool {
        let Some(prompt) = (self.prompt_mut()).filter(|prompt| prompt.ask == PromptKind::Find)
        else {
            return false;
        };

        std::mem::replace(&mut prompt.in_text, text) != text
    }

    /// Строка замены поиска открывается (клавиши - ей) или закрывается; `false` - открыта не
    /// строка поиска.
    pub(crate) fn toggle_replace(&mut self) -> bool {
        let Some(prompt) = (self.prompt_mut())
            .filter(|prompt| matches!(prompt.ask, PromptKind::Find | PromptKind::Grep))
        else {
            return false;
        };
        prompt.replace = match prompt.replace.take() {
            Some(_) => None,
            None => Some(crate::editor::input_field::Field::new(String::new())),
        };
        prompt.on_replace = prompt.replace.is_some();

        true
    }

    #[cfg(test)]
    pub(crate) fn type_in(&mut self, text: &str) {
        self.prompt_mut().unwrap().field.set(text.into());
    }

    #[cfg(test)]
    pub(crate) fn type_replacement(&mut self, text: &str) {
        self.prompt_mut()
            .unwrap()
            .replace
            .as_mut()
            .unwrap()
            .set(text.into());
    }

    /// Вырезанное из поля строки ввода ушло в буфер обмена: выделенное стирается.
    pub(crate) fn cut_typed(&mut self) {
        if let Some(prompt) = self.prompt_mut() {
            prompt.typing().erase(true, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::prompt::Prompt;

    fn press(finder: &mut Finder, key: Key, modifiers: ModifiersState) -> PromptStep {
        finder.prompt_key(PromptKey {
            key: &key,
            text: None,
            letter: None,
            repeat: false,
            modifiers,
            listed: false,
        })
    }

    #[test]
    fn find_prompt_keys_walk_found_close_and_reopen_on_the_search_field() {
        let mut finder = Finder::default();
        let none = ModifiersState::empty();
        assert_eq!(
            press(&mut finder, Key::Named(NamedKey::Escape), none),
            PromptStep::Nothing
        );
        finder.replace_prompt(Prompt::new(PromptKind::Find, "a".into()));
        let down = press(&mut finder, Key::Named(NamedKey::ArrowDown), none);
        assert_eq!(down, PromptStep::Jump(1));
        let shift = ModifiersState::SHIFT;
        assert_eq!(
            press(&mut finder, Key::Named(NamedKey::F3), shift),
            PromptStep::Jump(-1)
        );
        assert_eq!(
            press(&mut finder, Key::Named(NamedKey::Enter), shift),
            PromptStep::Submit(true)
        );
        assert_eq!(
            press(&mut finder, Key::Named(NamedKey::Escape), none),
            PromptStep::Dismiss
        );
        assert!(finder.refind(Some("b".into())));
        assert_eq!(finder.prompt().unwrap().field.text, "b");
    }
}
