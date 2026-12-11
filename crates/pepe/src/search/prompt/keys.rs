//! Клавиши открытой строки ввода: переключатели поиска, строка замены, Enter и Esc, ход по
//! вхождениям, набор в поле.

use pepe_ui::keys::{Act, Mods};

use super::msg::PromptKind;
use super::{Prompt, asked};
use crate::app::ask::Ticket;
use crate::app::{Answer, Fx};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::text::{Text, t};
use crate::{editor::input_field::KeyOutcome, paint::SearchToggle};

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
    /// Ctrl+C или Ctrl+X (`true`) в поле: выделенное поля - в буфер (`Board` спрашивает сама
    /// строка, наружу шаг не выходит).
    Copy(bool, Option<String>),
    /// Ctrl+V в поле строки с номером: чтение буфера (так же).
    Paste(u64),
}

/// Вопрос `Board` о поле строки ввода с номером `id`.
#[derive(Debug)]
pub(super) enum Clip {
    Copy { id: u64, cut: bool },
    Paste(u64),
}

/// Клавиша строки ввода: действие раскладки, набранный текст, автоповтор, модификаторы.
pub(crate) struct PromptKey<'a> {
    pub(crate) act: Option<Act>,
    /// Сочетание окна на это нажатие.
    pub(crate) global: Option<Act>,
    pub(crate) text: Option<&'a str>,
    pub(crate) repeat: bool,
    pub(crate) mods: Mods,
    /// Под строкой список: быстрое открытие и выбор ветки.
    pub(crate) listed: bool,
}

impl Prompt {
    /// Клавиша при открытой строке ввода; у строки по вопросу набор, Enter, поле замены и
    /// закрытие - ответом спросившему.
    pub(crate) fn prompt_key(&mut self, pressed: PromptKey, fx: &mut Fx<Self>) -> PromptStep {
        let step = match self.step(pressed) {
            PromptStep::Copy(cut, Some(text)) => self.copy_field(cut, text, fx),
            PromptStep::Copy(_, None) => PromptStep::Redraw,
            PromptStep::Paste(id) => self.paste_field(id, fx),
            step => step,
        };

        self.answer_step(step, fx)
    }

    /// Выделенное `text` поля открытой строки - в буфер (`cut` - стирается после записи).
    fn copy_field(&mut self, cut: bool, text: String, fx: &mut Fx<Self>) -> PromptStep {
        let Some(id) = self.line.as_ref().map(|line| line.id) else {
            return PromptStep::Nothing;
        };
        let (ticket, asker) = fx.ask::<Board>();
        self.clips.wait(ticket, Clip::Copy { id, cut });
        let lines = false;
        fx.to(BoardMsg::Copy { text, lines, asker });

        PromptStep::Redraw
    }

    /// Ctrl+V в поле строки `id`: чтение буфера.
    fn paste_field(&mut self, id: u64, fx: &mut Fx<Self>) -> PromptStep {
        let (ticket, asker) = fx.ask::<Board>();
        self.clips.wait(ticket, Clip::Paste(id));
        fx.to(BoardMsg::Paste { asker });

        PromptStep::Redraw
    }

    /// Ответ `Board`: отказ - "буфер занят"; вырезанное стирается после `Copied`, прочитанное
    /// встаёт в поле, если строка та же; набор сменился - как от клавиши.
    pub(super) fn clipped(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let (Answer::Board(answer), Some(clip)) = (answer, self.clips.take(ticket)) else {
            return;
        };
        let same = |prompt: &Prompt, id| prompt.line.as_ref().is_some_and(|line| line.id == id);
        let typed = match (*answer, clip) {
            (BoardAnswer::Refused, _) => {
                return fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into()));
            }
            (BoardAnswer::Copied, Clip::Copy { id, cut: true }) if same(self, id) => {
                self.cut_typed();
                true
            }
            (
                BoardAnswer::Pasted {
                    text: Some(text), ..
                },
                Clip::Paste(id),
            ) => self.paste_typed(id, &text),
            _ => false,
        };
        if !typed {
            return;
        }
        if self.answer_step(PromptStep::Refresh, fx) == PromptStep::Refresh {
            // мост: Т12а
            fx.legacy("набор строки старого пути", |app| {
                app.refresh()
            });
        }
        fx.redraw();
    }

    /// Шаг клавиши при открытой строке ввода.
    fn step(&mut self, pressed: PromptKey) -> PromptStep {
        let PromptKey {
            act,
            global,
            text,
            repeat,
            mods,
            listed,
        } = pressed;
        let Some(prompt) = self.line_mut() else {
            return PromptStep::Nothing;
        };
        let searching = matches!(prompt.ask, PromptKind::Find | PromptKind::Grep);
        let ctrl = mods.has(Mods::CTRL);
        // Переключатели поиска - Alt с буквой.
        let switch = match act {
            Some(Act::FindCase) => Some(SearchToggle::Case),
            Some(Act::FindWord) => Some(SearchToggle::Word),
            Some(Act::FindRegex) => Some(SearchToggle::Regex),
            _ => None,
        };
        if let Some(switch) = switch.filter(|_| searching && !ctrl) {
            return PromptStep::Switch(switch);
        }
        // Строку замены открывает и закрывает её сочетание: Ctrl+R в файле, Ctrl+Shift+R по
        // проекту.
        let replacer = match global {
            Some(Act::ReplaceInFile) => Some(PromptKind::Find),
            Some(Act::ReplaceProject) => Some(PromptKind::Grep),
            _ => None,
        };
        if replacer == Some(prompt.ask) {
            return PromptStep::ToggleReplace;
        }
        let find = prompt.ask == PromptKind::Find;
        match act {
            Some(Act::FocusNext | Act::FocusPrev) if prompt.replace.is_some() => {
                prompt.on_replace = !prompt.on_replace;
                return PromptStep::Redraw;
            }
            Some(Act::ListAccept | Act::ListOpenAside | Act::FindSelectFound)
                if find && prompt.on_replace =>
            {
                return PromptStep::ReplaceOne;
            }
            // Набранное в поле настройки не теряется ни одним путём закрытия.
            Some(Act::CommonCancel) if prompt.ask == PromptKind::Gitlab => {
                return PromptStep::TypedSetting;
            }
            Some(Act::CommonCancel) => return PromptStep::Dismiss,
            Some(Act::FindSelectFound) if find => return PromptStep::SelectFound,
            // Удержание Enter не запускает поиск по проекту раз за разом.
            Some(Act::ListAccept | Act::ListOpenAside | Act::FindSelectFound)
                if listed || !repeat || find =>
            {
                return PromptStep::Submit(mods.has(Mods::SHIFT));
            }
            Some(Act::ListAccept | Act::ListOpenAside | Act::FindSelectFound) => {
                return PromptStep::Nothing;
            }
            // По вхождениям поиска в файле ходят и стрелки, и F3.
            Some(Act::ListDown | Act::FindNext) if find => return PromptStep::Jump(1),
            Some(Act::ListUp | Act::FindPrev) if find => return PromptStep::Jump(-1),
            _ => {}
        }
        // Сочетание, открывшее эту строку ввода, закрывает её.
        if global.and_then(asked) == Some(prompt.ask) {
            return PromptStep::Dismiss;
        }
        // Переключатель с Ctrl полю не нужен.
        let act = act.filter(|_| switch.is_none());
        match prompt.typing().key(act, text, mods) {
            KeyOutcome::Passed => PromptStep::Nothing,
            KeyOutcome::Moved => PromptStep::Redraw,
            KeyOutcome::Edited => PromptStep::Refresh,
            KeyOutcome::Copy(cut) => PromptStep::Copy(cut, prompt.typing().selected_text()),
            KeyOutcome::Paste => PromptStep::Paste(prompt.id),
        }
    }

    /// Нажатие в поле `id` строки ввода в символе `at`: `count` - какое нажатие подряд,
    /// `extend` - с Shift. Клавиши - у этого поля.
    pub(crate) fn press_field(&mut self, id: usize, at: usize, count: usize, extend: bool) {
        if let Some(prompt) = self.line_mut() {
            prompt.field_mut(id).press(at, count, extend);
            prompt.on_replace = id == 1 && prompt.replace.is_some();
        }
    }

    /// Выделение поля `id` тянется к символу `at`; `false` - строки ввода нет.
    pub(crate) fn pull_field(&mut self, id: usize, at: usize) -> bool {
        let Some(prompt) = self.line_mut() else {
            return false;
        };
        prompt.field_mut(id).place(at, true);

        true
    }

    /// Вставка из буфера обмена в строку ввода `id`, если она ещё открыта: первая строка
    /// текста. `false` - строка закрыта.
    pub(crate) fn paste_typed(&mut self, id: u64, text: &str) -> bool {
        let Some(prompt) = self.line_mut().filter(|prompt| prompt.id == id) else {
            return false;
        };
        prompt
            .typing()
            .insert(text.lines().next().unwrap_or_default().trim());

        true
    }

    /// Клавиши строки поиска в файле или окошка поиска по проекту - у текста под ней или
    /// предпросмотра (`text`) или у её поля; `true` - сменились.
    pub(super) fn keys_in_text(&mut self, text: bool) -> bool {
        let Some(prompt) = (self.line_mut())
            .filter(|prompt| matches!(prompt.ask, PromptKind::Find | PromptKind::Grep))
        else {
            return false;
        };

        std::mem::replace(&mut prompt.in_text, text) != text
    }

    /// Строка замены поиска открывается (клавиши - ей) или закрывается; `false` - открыта не
    /// строка поиска.
    pub(super) fn toggle_replace(&mut self) -> bool {
        let Some(prompt) = (self.line_mut())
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
        self.line_mut().unwrap().field.set(text.into());
    }

    #[cfg(test)]
    pub(crate) fn type_replacement(&mut self, text: &str) {
        self.line_mut()
            .unwrap()
            .replace
            .as_mut()
            .unwrap()
            .set(text.into());
    }

    /// Вырезанное из поля строки ввода ушло в буфер обмена: выделенное стирается.
    pub(crate) fn cut_typed(&mut self) {
        if let Some(prompt) = self.line_mut() {
            prompt.typing().erase(true, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::prompt::Line;

    fn press(finder: &mut Prompt, act: Act, mods: Mods) -> PromptStep {
        finder.step(PromptKey {
            act: Some(act),
            global: None,
            text: None,
            repeat: false,
            mods,
            listed: false,
        })
    }

    #[test]
    fn find_prompt_keys_walk_found_and_close() {
        let mut finder = Prompt::default();
        let none = Mods::NONE;
        assert_eq!(
            press(&mut finder, Act::CommonCancel, none),
            PromptStep::Nothing
        );
        finder.replace_line(Line::new(PromptKind::Find, "a".into()));
        let down = press(&mut finder, Act::ListDown, none);
        assert_eq!(down, PromptStep::Jump(1));
        let shift = Mods::SHIFT;
        assert_eq!(
            press(&mut finder, Act::FindPrev, shift),
            PromptStep::Jump(-1)
        );
        assert_eq!(
            press(&mut finder, Act::ListOpenAside, shift),
            PromptStep::Submit(true)
        );
        assert_eq!(
            press(&mut finder, Act::CommonCancel, none),
            PromptStep::Dismiss
        );
    }
}
