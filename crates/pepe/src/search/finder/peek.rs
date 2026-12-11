//! Предпросмотр найденного по проекту (C16 шаги 5, 6, 9, 10): файл выбранной строки - своей
//! вкладкой или временной вкладкой предпросмотра у `Texts`, найденное выделено в трети области
//! предпросмотра сверху; уход из окошка; страница в предпросмотре.

use std::path::Path;

use pepe_core::{Command, Motion};
use pepe_ui::keys::Act;

use crate::app::{Cx, Fx};
use crate::editor::panes::msg::PanesMsg;
use crate::editor::texts::msg::{How, On, ScrollAfter, TextsMsg};
use crate::search::Search;

impl Search {
    /// Предпросмотр - на выбранной строке списка: прежняя временная вкладка другого файла без
    /// правок закрывается; открытый файл показывается своей вкладкой (клавиши остаются у
    /// окошка), иначе открывается временной вкладкой предпросмотра.
    pub(super) fn peek(&mut self, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some((path, start, end)) = self.picked_line() else {
            return;
        };
        let Some(peek) = self.grep.peek.as_mut() else {
            return;
        };
        if let Some(under) = peek.temporary.take_if(|temporary| *temporary != path) {
            fx.to(TextsMsg::DropClean { under });
        }
        self.peek_at = Some((path.clone(), start, end));
        match self.find.docs.contains_key(&path) {
            true => {
                fx.to(PanesMsg::Put {
                    path: path.clone(),
                    aside: false,
                    peek: true,
                    show: true,
                    record: false,
                    settled: false,
                });
                self.place_peek(&path, cx, fx);
            }
            false => {
                peek.temporary = Some(path.clone());
                let how = How {
                    peek: true,
                    ..How::quiet()
                };
                fx.to(TextsMsg::Open {
                    path,
                    at: None,
                    how,
                });
            }
        }
        fx.redraw();
    }

    /// Найденное, которое ждёт показа файла `path`, выделяется; его строка встаёт в треть
    /// области предпросмотра сверху.
    pub(super) fn place_peek(&mut self, path: &Path, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some((path, from, to)) = self.peek_at.take_if(|(at, ..)| at == path) else {
            return;
        };
        let Some(revision) = self.find.docs.get(&path).map(|held| held.revision) else {
            return;
        };
        let (rows, _) = cx.measure.peek_area();
        fx.to(TextsMsg::Select {
            path,
            revision,
            from,
            to: Some(to),
            center: false,
            record: false,
            row: Some(rows / 3),
        });
    }

    /// Окошко закрывается: показывается вкладка, бывшая до него; `keep` - временная вкладка
    /// остаётся обычной (метку снимает следующий `Open`), иначе без правок закрывается.
    pub(super) fn end_peek(&mut self, keep: bool, fx: &mut Fx<Self>) {
        self.peek_at = None;
        let Some(peek) = self.grep.peek.take() else {
            return;
        };
        if let Some(under) = peek.temporary.filter(|_| !keep) {
            fx.to(TextsMsg::DropClean { under });
        }
        if let Some(path) = peek.from {
            fx.to(PanesMsg::Put {
                path,
                aside: false,
                peek: false,
                show: true,
                record: false,
                settled: false,
            });
        }
    }

    /// Страница в предпросмотре: курсор и область вместе на высоту области предпросмотра.
    pub(super) fn page_peek(&self, act: Act, cx: &mut Cx, fx: &mut Fx<Self>) {
        let (rows, _) = cx.measure.peek_area();
        if rows == 0 {
            return;
        }
        let lines = match act {
            Act::CaretPageUp | Act::CaretPageUpSelect => -(rows as isize),
            _ => rows as isize,
        };
        let select = matches!(act, Act::CaretPageUpSelect | Act::CaretPageDownSelect);
        fx.to(TextsMsg::Apply {
            on: On::Peek,
            command: Command::Move {
                motion: Motion::Lines(lines),
                select,
            },
            scroll: ScrollAfter::Glide(lines as f64),
        });
    }
}
