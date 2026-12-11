//! Клавиши открытой строки ввода (`PromptMsg::Key`): набор в поле, Enter и Esc, поле замены,
//! ход по списку окошка поиска файла и веток, копия и вставка поля через `Board`.

use pepe_ui::keys::{Act, Mods};

use super::Prompt;
use super::msg::{PromptKey, PromptKind, RowTarget};
use crate::app::ask::Ticket;
use crate::app::{Answer, Cx, Fx};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::editor::input_field::KeyOutcome;
use crate::frame::derive::hits_page;
use crate::search::msg::SearchMsg;
use crate::text::{Text, t};

/// Что делать после клавиши в строке ввода.
#[derive(Debug, PartialEq)]
enum PromptStep {
    /// Клавиша строке не нужна.
    Nothing,
    Redraw,
    /// Текст поля изменился: спросившему - набранное.
    Refresh,
    ReplaceOne,
    SelectFound,
    Dismiss,
    /// Enter; `true` - с Shift.
    Submit(bool),
    /// Ctrl+C или Ctrl+X (`true`) в поле: выделенное - в буфер.
    Copy(bool),
    Paste,
}

/// Вопрос `Board` о поле строки ввода с номером `id`: копия (`cut` - вырезание) или вставка.
#[derive(Debug)]
pub(super) enum Clip {
    Copy { id: u64, cut: bool },
    Paste(u64),
}

impl Prompt {
    /// Нажатие у поля открытой строки: стрелки и страницы - списку окошка поиска файла и веток,
    /// остальное - полю и строке.
    pub(super) fn key(&mut self, key: PromptKey, cx: &Cx, fx: &mut Fx<Self>) {
        if self.hit_key(key.act, cx) {
            return fx.redraw();
        }
        match self.step(&key) {
            PromptStep::Nothing => return,
            PromptStep::Redraw => {}
            PromptStep::Refresh => self.retyped(fx),
            PromptStep::ReplaceOne => fx.to(SearchMsg::ReplaceOne),
            PromptStep::SelectFound => fx.to(SearchMsg::SelectFound),
            PromptStep::Dismiss => self.dismiss(fx),
            PromptStep::Submit(back) => self.typed(back, fx),
            PromptStep::Copy(cut) => self.copy_field(cut, fx),
            PromptStep::Paste => self.paste_field(fx),
        }
        fx.redraw();
    }

    /// Выделенное в поле открытой строки - в буфер (`cut` - стирается после записи); без
    /// выделения - ничего.
    fn copy_field(&mut self, cut: bool, fx: &mut Fx<Self>) {
        let Some((id, Some(text))) = self.selection() else {
            return;
        };
        let (ticket, asker) = fx.ask::<Board>();
        self.clips.wait(ticket, Clip::Copy { id, cut });
        let lines = false;
        fx.to(BoardMsg::Copy { text, lines, asker });
    }

    /// Чтение буфера в поле открытой строки.
    fn paste_field(&mut self, fx: &mut Fx<Self>) {
        let Some((id, _)) = self.selection() else {
            return;
        };
        let (ticket, asker) = fx.ask::<Board>();
        self.clips.wait(ticket, Clip::Paste(id));
        fx.to(BoardMsg::Paste { asker });
    }

    /// Ответ `Board`: отказ - "буфер занят"; вырезанное стирается после `Copied`, прочитанное
    /// встаёт в поле, если строка та же; набор сменился - спросившему, как от клавиши.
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
        if typed {
            self.retyped(fx);
            fx.redraw();
        }
    }

    /// Стрелка или страница в списке окошка поиска файла или веток: выбор встаёт на строку
    /// (заголовок группы пропускается) и список прокручивается за ним; `false` - клавиша не
    /// списку.
    fn hit_key(&mut self, act: Option<Act>, cx: &Cx) -> bool {
        if !self.asking(&[PromptKind::File, PromptKind::Branch, PromptKind::Checkout]) {
            return false;
        }
        let count = self.hits.len();
        let page = hits_page(&cx.geometry, cx.screen, self.branch_popup(), count);
        let title = |row: usize| matches!(self.hits[row].aim, RowTarget::Title);
        let Some(hit) = crate::editor::keys::pick(act, self.hit, (count, page), false, title)
        else {
            return false;
        };
        if self.hit != hit {
            self.hit = hit;
            self.hits_scroll.show(hit, page);
        }

        true
    }

    /// Шаг клавиши у поля открытой строки.
    fn step(&mut self, key: &PromptKey) -> PromptStep {
        let listed = self.asking(&[PromptKind::File, PromptKind::Branch, PromptKind::Checkout]);
        // Enter в пустом списке поиска файла ничего не открывает, строка остаётся.
        let nothing = self.asking(&[PromptKind::File]) && self.hits.is_empty();
        let Some(prompt) = self.line_mut() else {
            return PromptStep::Nothing;
        };
        let find = prompt.ask == PromptKind::Find;
        let accept = matches!(
            key.act,
            Some(Act::ListAccept | Act::ListOpenAside | Act::FindSelectFound)
        );
        match key.act {
            Some(Act::FocusNext | Act::FocusPrev) if prompt.replace.is_some() => {
                prompt.on_replace = !prompt.on_replace;
                return PromptStep::Redraw;
            }
            _ if accept && find && prompt.on_replace => return PromptStep::ReplaceOne,
            Some(Act::CommonCancel) => return PromptStep::Dismiss,
            Some(Act::FindSelectFound) if find => return PromptStep::SelectFound,
            // Удержание Enter не запускает поиск по проекту раз за разом.
            _ if accept && nothing => return PromptStep::Nothing,
            _ if accept && (listed || !key.repeat || find) => {
                return PromptStep::Submit(key.mods.has(Mods::SHIFT));
            }
            _ if accept => return PromptStep::Nothing,
            _ => {}
        }
        // Переключатели поиска с Alt - у `Search`, полю они не нужны.
        let act =
            (key.act).filter(|act| !matches!(act, Act::FindCase | Act::FindWord | Act::FindRegex));
        match prompt.typing().key(act, key.text.as_deref(), key.mods) {
            KeyOutcome::Passed => PromptStep::Nothing,
            KeyOutcome::Copy(cut) => PromptStep::Copy(cut),
            KeyOutcome::Paste => PromptStep::Paste,
            KeyOutcome::Moved => PromptStep::Redraw,
            KeyOutcome::Edited => PromptStep::Refresh,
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
    fn paste_typed(&mut self, id: u64, text: &str) -> bool {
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

    /// Номер открытой строки ввода и выделенное в её поле, у которого клавиши.
    fn selection(&self) -> Option<(u64, Option<String>)> {
        let line = self.line.as_ref()?;
        let field = match (line.on_replace, &line.replace) {
            (true, Some(replace)) => replace,
            _ => &line.field,
        };

        Some((line.id, field.selected_text()))
    }

    /// Вырезанное из поля строки ввода ушло в буфер обмена: выделенное стирается.
    fn cut_typed(&mut self) {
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
        let key = PromptKey {
            act: Some(act),
            text: None,
            repeat: false,
            mods,
        };
        finder.step(&key)
    }

    #[test]
    fn find_prompt_keys_submit_and_close() {
        let mut finder = Prompt::default();
        let none = Mods::NONE;
        assert_eq!(
            press(&mut finder, Act::CommonCancel, none),
            PromptStep::Nothing
        );
        finder.replace_line(Line::new(PromptKind::Find, "a".into()));
        let shift = Mods::SHIFT;
        assert_eq!(
            press(&mut finder, Act::ListOpenAside, shift),
            PromptStep::Submit(true)
        );
        assert_eq!(
            press(&mut finder, Act::FindSelectFound, none),
            PromptStep::SelectFound
        );
        assert_eq!(
            press(&mut finder, Act::CommonCancel, none),
            PromptStep::Dismiss
        );
    }
}
