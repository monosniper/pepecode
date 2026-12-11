//! Маршрутизация к предпросмотру поиска по проекту.

use std::{path::Path, time::Instant};

use pepe_core::{Command, Cursor};

use crate::{
    app::App,
    app::screen,
    editor::{
        panes::msg::PanesMsg,
        texts::msg::ScrollAfter,
        texts::msg::{How, TextsMsg},
    },
    frame::derive,
    paint::{Target, Zone},
    search::msg::SearchMsg,
    search::prompt::msg::PromptMsg,
};

impl App {
    /// Нажатие при открытом окошке поиска по проекту мимо его кнопок: строка списка,
    /// предпросмотр, поле (клавиши - ему); мимо окошка - оно закрыто, нажатие идёт дальше.
    /// `true` - нажатие взято.
    pub(crate) fn grep_press(&mut self) -> bool {
        match self.parts.mouse.hovered_target() {
            Target::Peek => return self.peek_click(),
            Target::Line(row) => {
                let shift = self.parts.mouse.modifiers().shift_key();
                self.send(PromptMsg::KeysTo { field: true });
                self.send(SearchMsg::LinePress { row, shift });
            }
            _ if self.parts.mouse.zone() == Zone::Float => {
                self.send(PromptMsg::KeysTo { field: true });
            }
            _ => {
                self.send(PromptMsg::Dismiss);
                return false;
            }
        }

        true
    }

    /// Окошко закрывается, показывается вкладка, бывшая до него: переход к выбранному месту,
    /// если он есть, пойдёт уже от неё и попадёт в историю. `keep` - выбранный файл открыт
    /// насовсем: временная вкладка остаётся обычной. Иначе временная вкладка без правок
    /// закрывается.
    pub(crate) fn end_peek(&mut self, keep: bool) {
        let Some(peek) = self.parts.search.end_peek(keep) else {
            return;
        };
        if let Some(under) = peek.temporary.filter(|_| !keep) {
            self.send(TextsMsg::DropClean { under });
        }
        if let Some(path) = peek.from {
            self.send(PanesMsg::Put {
                path,
                aside: false,
                peek: false,
                show: true,
                record: false,
                settled: false,
            });
        }
    }

    /// Показывает в предпросмотре файл выбранной строки: открытый - его вкладкой, иначе
    /// временной вкладкой предпросмотра, прежняя временная без правок закрывается.
    pub(crate) fn peek_line(&mut self) {
        let Some((path, start, end)) = self.parts.search.picked_line() else {
            return;
        };
        let Some(stale) = self.parts.search.peek_at(&path, start, end) else {
            return;
        };
        if let Some(under) = stale {
            self.send(TextsMsg::DropClean { under });
        }
        match self.parts.panes.index_of(&path) {
            Some(_) => {
                self.send(PanesMsg::Put {
                    path,
                    aside: false,
                    peek: true,
                    show: true,
                    record: false,
                    settled: false,
                });
                self.place_peek();
            }
            None => {
                // Предпросмотр только читает файл: не переход, клавиши остаются у окошка.
                let how = How {
                    peek: true,
                    ..How::quiet()
                };
                self.send(TextsMsg::Open {
                    path: path.clone(),
                    at: None,
                    how,
                });
                self.parts.search.peek_load(path);
            }
        }
        self.redraw();
    }

    /// Ставит предпросмотр на найденное: оно выделено, строка - в трети области сверху.
    pub(crate) fn place_peek(&mut self) {
        let shown = self.parts.panes.shown().map(Path::to_owned);
        let Some((_, start, end)) = self.parts.search.take_peek_at(shown.as_deref()) else {
            return;
        };
        self.edit_shown(
            Command::Place {
                cursor: start,
                select: false,
            },
            ScrollAfter::Stay,
        );
        self.edit_shown(
            Command::Place {
                cursor: end,
                select: true,
            },
            ScrollAfter::Stay,
        );
        let rows = self.peek_rows() as f64;
        if let Some(editor) = self.parts.texts.shown() {
            let row = editor.row_at(start) as f64;
            let (top, left) = (editor.top(), editor.left());
            let scroll = Command::Scroll(row - (rows / 3.0).floor() - top);
            for command in [scroll, Command::Shift(-left)] {
                let run = |texts: &mut crate::editor::Texts, fx: &mut _| {
                    texts.run(None, command, ScrollAfter::Stay, None, fx);
                };
                self.within(|parts| &mut parts.texts, run);
            }
        }
        self.redraw();
    }

    /// Стоит ли указатель над предпросмотром.
    pub(crate) fn over_peek(&self) -> bool {
        self.parts.prompt.grepping() && self.parts.mouse.hovered_target() == Target::Peek
    }

    /// Сколько строк видно в предпросмотре и ширина его области, пока окошко открыто.
    pub(crate) fn peek_view(&mut self) -> Option<(usize, usize)> {
        if !self.parts.prompt.grepping() {
            return None;
        }
        let (area, scale) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        )?;
        let crate::paint::Area { width, height, .. } = self.painter.peek_area(scale, area)?;

        Some(((height / crate::paint::line_height(scale)).max(1), width))
    }

    /// Сколько строк текста видно в предпросмотре.
    pub(crate) fn peek_rows(&mut self) -> usize {
        let Some((area, scale)) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        ) else {
            return 1;
        };

        let line = crate::paint::line_height(scale);

        (self.painter.peek_area(scale, area)).map_or(1, |peek| (peek.height / line).max(1))
    }

    /// Место в тексте предпросмотра под указателем (граница символов) и символ под ним.
    pub(crate) fn peek_spot(&mut self) -> (Option<Cursor>, Option<Cursor>) {
        let mut found = || {
            let scale = derive::sheet(
                &self.parts,
                screen(&self.surface),
                self.parts.panes.active(),
            )?
            .1;
            let peek = self.painter.hits().find(Target::Peek)?.rect;
            let editor = self.parts.texts.shown()?;
            let (x, y) = (
                self.parts.mouse.window().x - f64::from(peek.left),
                self.parts.mouse.window().y - f64::from(peek.top),
            );

            Some(self.painter.peek_locate((x, y), peek.height, scale, editor))
        };

        found().unwrap_or((None, None))
    }

    /// Нажатие в предпросмотре - как в редакторе: курсор встаёт под указатель (с Shift -
    /// выделение до него) и начинается протяжка; второе нажатие подряд в то же место выделяет
    /// слово, третье - строку. Клавиши переходят к предпросмотру.
    pub(crate) fn peek_click(&mut self) -> bool {
        let (Some(cursor), letter) = self.peek_spot() else {
            return true;
        };
        let now = Instant::now();
        let Some(clicks) = self.parts.search.peek_press(cursor, now) else {
            return true;
        };
        self.send(PromptMsg::KeysTo { field: false });
        let dragging = self.click_text(cursor, letter, clicks);
        self.parts.search.peek_dragging(dragging);
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в предпросмотре: выделение тянется за ним.
    pub(crate) fn peek_drag(&mut self) {
        if !self.parts.search.peek_dragged() {
            return;
        }
        if let (Some(cursor), _) = self.peek_spot() {
            self.edit_shown(
                Command::Place {
                    cursor,
                    select: true,
                },
                ScrollAfter::Stay,
            );
        }
    }
}
