//! Команды тексту, курсор с клавишами, переходы.

use std::path::PathBuf;

use pepe_core::{Command, Cursor, Motion};
use pepe_lib::keymap::edit;
use pepe_ui::text::Text as Label;

use super::{
    Texts,
    msg::{Aim, Cause, Did, TextsEvent},
    open::Follow,
    view::peeked,
};
use crate::{
    exec::{
        Cx, ViewReader,
        input::{InputSource, K},
        view::{Area, AreaId, AreaKind, AreaRef, EDITOR, Stack},
    },
    hints::view::InlayHints,
    panes::view::{ShownFiles, text_area},
};

/// Место текста, в котором рисуется курсор: предпросмотр поверх вкладок, если клавиши в нём, без
/// предпросмотра - вкладка активной панели; под затемнением его нет.
#[derive(PartialEq)]
pub(super) struct Typed<'a> {
    pub(super) path: &'a PathBuf,
    pub(super) over: bool,
}

pub(super) fn typed<'a>(seen: &ViewReader<'a>) -> Option<Typed<'a>> {
    if let Some(path) = peeked(seen) {
        let typed = seen.read::<Stack>(&())?.focused_area == text_area(path.clone());

        return typed.then_some(Typed { path, over: true });
    }
    // Затемнение окошка поиска по проекту; экран настроек текст под собой не прячет.
    let veils = |area: &AreaRef| {
        let view = seen.read::<Area>(area);

        area.area == AreaId::Backdrop && view.is_some_and(|view| view.kind == AreaKind::Backdrop)
    };
    if seen.read::<Stack>(&())?.order.iter().any(veils) {
        return None;
    }
    let path = seen.read::<ShownFiles>(&())?.active()?;

    Some(Typed { path, over: false })
}

/// Рисуется ли курсор в тексте `typed`: клавиши у него или у строки ввода, взявшей их у редактора.
pub(super) fn written(typed: &Typed, seen: &ViewReader) -> bool {
    let stack = seen.read::<Stack>(&());

    typed.over || stack.is_none_or(|stack| *stack.focus_without_input() == EDITOR)
}

/// Команда текста по действию и как за ней идёт область; `page` - рядов на странице.
pub(super) fn command(act: K, page: f64) -> Option<(Command, Follow)> {
    let turn = |lines: f64, select| {
        let motion = Motion::Lines(lines as isize);

        Some((Command::Move { motion, select }, Follow::Page(lines)))
    };
    match act {
        K::CommonCancel => Some((Command::SingleCaret, Follow::Reveal)),
        K::CaretPageUp => turn(-page, false),
        K::CaretPageDown => turn(page, false),
        K::CaretPageUpSelect => turn(-page, true),
        K::CaretPageDownSelect => turn(page, true),
        K::EditSelectAll => Some((Command::SelectAll, Follow::Stay)),
        _ => Some((edit(act, false)?, Follow::Reveal)),
    }
}

impl Texts {
    /// Текст дописан в конец: показанный, у которого был виден конец, идёт за ним.
    pub(super) fn append(&mut self, path: &PathBuf, text: String, cx: &mut Cx<Self>) {
        let shown = cx.read::<ShownFiles>(&()).and_then(|it| it.active()) == Some(path);
        let room = self.room(path, cx).filter(|_| shown);
        if let Some(open) = self.open.get_mut(path, cx) {
            open.append(text, room, cx.now);
        }
    }

    /// Команда тексту, доезд прерван. Текст под вопросом о диске не правится.
    pub(super) fn run(
        &mut self,
        path: &PathBuf,
        command: Command,
        follow: Follow,
        cx: &mut Cx<Self>,
    ) {
        self.run_as(path, command, (follow, false), cx);
    }

    /// Команда тексту; `aimed` - она ставит курсор на место перехода.
    fn run_as(
        &mut self,
        path: &PathBuf,
        command: Command,
        (follow, aimed): (Follow, bool),
        cx: &mut Cx<Self>,
    ) {
        if command.changes_text() && Self::held(path, cx) {
            return cx.refuse(Label::EditNotEditable);
        }
        let (place, did) = (Self::place(path, cx), Did::from(&command));
        if let Some(open) = self.open.get_mut(path, cx) {
            let before = open.editor().buffer().revision();
            open.stop(cx.now);
            open.apply(command);
            // Ширина колонки номеров - от числа строк.
            let room = place.map(|place| open.room(place, &cx.views()));
            if let Some(room) = room.filter(|room| room.wrap != open.editor().wrap_width()) {
                open.apply(Command::Wrap(room.wrap));
            }
            open.follow(follow, room, cx.now);
            open.temporary &= open.editor().buffer().revision() == before;
            // Предпросмотр ставит место сам: команды пользователя не было.
            if !matches!(follow, Follow::Third) {
                let path = path.clone();
                cx.emit(TextsEvent::Ran { path, did, aimed });
            }
        }
    }

    /// Подсказки в коде, опубликованные о нынешнем тексте; нет их - без подсказок.
    pub(super) fn inlays(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(revision) = self
            .open
            .get(path)
            .map(|it| it.editor().buffer().revision())
        else {
            return;
        };
        let list = match cx.read::<InlayHints>(path) {
            Some(inlaid) if inlaid.revision != revision => return,
            Some(inlaid) => inlaid.list.to_vec(),
            None => Vec::new(),
        };
        if let Some(open) = self.open.get_mut(path, cx) {
            open.apply(Command::Inlays(list));
        }
    }

    /// Команда от клавиши: курсор ушёл из-под указателя, протяжка выделения прервана.
    pub(super) fn typed(
        &mut self,
        path: &PathBuf,
        command: Command,
        follow: Follow,
        cx: &mut Cx<Self>,
    ) {
        if cx.views().captured_source(&text_area(path.clone())) == Some(InputSource::Text) {
            cx.release_pointer();
        }
        self.run(path, command, follow, cx);
    }

    /// Строка `line` выделена целиком, область стоит.
    pub(super) fn select_line(&mut self, path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let Some(open) = self.open.get(path) else {
            return;
        };
        let end = open.editor().buffer().line_len(line);
        for (column, select) in [(0, false), (end, true)] {
            let cursor = Cursor { line, column };
            self.run(path, Command::Place { cursor, select }, Follow::Stay, cx);
        }
    }

    /// Перенос строк текста с клавишами - противоположный нынешнему.
    pub(super) fn wrap(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = typed(&cx.views()).map(|typed| typed.path.clone()) else {
            return;
        };
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.wraps = Some(!open.wrapped(&cx.views()));
            self.lay(&path, cx);
        }
    }

    /// Показанное место: файл с клавишами и курсор в нём.
    fn here(&self, cx: &Cx<Self>) -> Option<(PathBuf, Cursor)> {
        let path = cx.read::<ShownFiles>(&())?.active()?;

        Some((path.clone(), self.open.get(path)?.editor().cursor()))
    }

    /// Переход к файлу `path`, а с `aim` - к месту в нём; предпросмотр (`peek`) ставит его в
    /// треть области.
    pub(super) fn jump(
        &mut self,
        path: &PathBuf,
        (aim, peek): (Option<Aim>, bool),
        cause: Cause,
        cx: &mut Cx<Self>,
    ) {
        let from = self.here(cx);
        let to = aim.and_then(|aim| {
            let center = aim.center;
            let follow = match peek {
                true => Follow::Third,
                false => Follow::Land { center },
            };

            self.aim(path, aim, follow, cx)
        });
        cx.emit(TextsEvent::Jumped {
            path: path.clone(),
            from,
            to,
            cause,
        });
    }

    /// Курсор - на место `aim`; место в самом тексте - итогом.
    fn aim(
        &mut self,
        path: &PathBuf,
        aim: Aim,
        follow: Follow,
        cx: &mut Cx<Self>,
    ) -> Option<Cursor> {
        let buffer = self.open.get(path)?.editor().buffer();
        let within = |at: Cursor| match aim.utf16 {
            true => pepe_lib::lsp::cursor(buffer, at.line, at.column),
            false => at,
        };
        let (cursor, end) = (within(aim.at), aim.end.map(within));
        let place = |cursor, select| Command::Place { cursor, select };
        match end {
            Some(end) => {
                let start = match follow {
                    Follow::Third => follow,
                    _ => Follow::Stay,
                };
                self.run_as(path, place(cursor, false), (start, true), cx);
                self.run_as(path, place(end, true), (follow, true), cx);
            }
            None => self.run_as(path, place(cursor, false), (follow, true), cx),
        }

        Some(cursor)
    }
}
