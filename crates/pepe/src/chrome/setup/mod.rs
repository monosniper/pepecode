//! Экран настроек и вкладка "Клавиши" (`Setup`): разделы и строки, протяжка шапки, поле узла
//! GitLab по вопросу `Prompt`, отчёт о подключениях своим потоком, вкладка "Клавиши" (C22) с
//! буфером обмена и окошком сброса.

mod commands;
mod connections;
pub(crate) mod keys_commands;
pub(crate) mod msg;
mod setting_change;
pub(crate) mod settings_dialog;
mod setup_commands;
pub(crate) mod toggle_buttons;
pub(crate) mod view;

use std::time::Instant;

use pepe_ui::keys::Mods;

use crate::app::ask::{Pending, Ticket};
use crate::app::{Answer, Cx, Fx};
use crate::chrome::{
    notice::msg::NoticeMsg,
    popup::{modal::RESET_KEYS, msg::PopupAnswer},
    setup::settings_dialog::Dialog,
};
use crate::config::msg::ConfigMsg;
use crate::editor::board::msg::BoardAnswer;
use crate::editor::pointer::Clicks;
use crate::text::{Text, t};

/// Вопрос вкладки "Клавиши": `Board` о поле поиска или `Popup` о сбросе всех сочетаний.
#[derive(Debug)]
enum Asked {
    /// Выделенное - в буфер; `cut` - вырезание: стирается после записи.
    Copy {
        cut: bool,
    },
    Paste,
    ResetKeys,
}

#[derive(Debug)]
pub(crate) struct Setup {
    /// Экран настроек.
    dialog: Dialog,
    /// Прошлая точка указателя в окне, пока экран настроек тянут за шапку.
    moving: Option<(f64, f64)>,
    /// Нажатия по шапке экрана настроек: двойное возвращает его на место.
    head_clicks: Clicks<()>,
    /// Срок следующего шага доезда колонки раздела.
    glide: Option<Instant>,
    /// Вопросы вкладки "Клавиши": буфер обмена и окошко сброса.
    asked: Pending<Asked>,
    /// Зажатые модификаторы по `Fact::Modifiers`: подпись записи сочетания.
    mods: Mods,
    /// Вопрос `Prompt` о поле узла GitLab и набранное в нём по последнему `Typing`.
    editing: Pending<String>,
    /// Идёт поток отчёта о подключениях.
    connecting: bool,
}

impl Setup {
    pub(crate) fn new() -> Self {
        Self {
            dialog: Dialog::default(),
            moving: None,
            head_clicks: Clicks::default(),
            glide: None,
            asked: Pending::default(),
            mods: Mods::NONE,
            editing: Pending::default(),
            connecting: false,
        }
    }
}

impl Setup {
    /// Ответ на вопрос вкладки "Клавиши" (C22 шаги 5, 7): отказ вставке - "буфер занят" (копии -
    /// молча); вырезанное стирается после записи; прочитанное встаёт в поле, если вкладка
    /// показана; "Сбросить" в окошке удаляет строки `key.*`.
    fn keys_answered(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(asked) = self.asked.take(ticket) else {
            return;
        };
        match (answer, asked) {
            (Answer::Board(answer), asked) => match (*answer, asked) {
                (BoardAnswer::Refused, Asked::Paste) => {
                    fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into()));
                }
                (BoardAnswer::Copied, Asked::Copy { cut: true }) => {
                    self.keys_cut();
                    fx.redraw();
                }
                (
                    BoardAnswer::Pasted {
                        text: Some(text), ..
                    },
                    Asked::Paste,
                ) if self.keys_paste(&text) => {
                    fx.redraw();
                }
                _ => {}
            },
            (Answer::Popup(answer), Asked::ResetKeys) => {
                if let PopupAnswer::Pressed {
                    button: RESET_KEYS, ..
                } = *answer
                {
                    fx.to(ConfigMsg::Store(self.keys_reset_all(&cx.settings)));
                }
            }
            _ => {}
        }
    }
}
