//! Команды тексту, курсор с клавишами, переходы.

use std::path::PathBuf;

use pepe_core::{Command, Motion, TextPosition};
use pepe_lib::keymap::edit;
use pepe_ui::text::UiText;

use super::{
    Texts,
    msg::{CommandKind, JumpCause, JumpTarget, TextsEvent},
    open::ScrollMode,
    view::search_preview_text,
};
use crate::{
    exec::{
        Cx, ViewReader,
        input::{HitSpot, KeyAction},
        view::{Area, AreaId, AreaKey, AreaKind, EDITOR, Stack},
    },
    hints::view::InlayHints,
    panes::view::{ShownFiles, text_area},
};

/// Место текста, в котором рисуется курсор: предпросмотр поверх вкладок, если клавиши в нём, без
/// предпросмотра - вкладка активной панели; под затемнением его нет.
#[derive(PartialEq)]
pub(super) struct CaretTarget<'a> {
    pub(super) path: &'a PathBuf,
    pub(super) in_preview: bool,
}

pub(super) fn caret_target<'a>(views: &ViewReader<'a>) -> Option<CaretTarget<'a>> {
    if let Some(path) = search_preview_text(views) {
        let typed = views.read::<Stack>(&())?.focused_area == text_area(path.clone());

        return typed.then_some(CaretTarget {
            path,
            in_preview: true,
        });
    }
    // Затемнение окошка поиска по проекту; экран настроек текст под собой не прячет.
    let veils = |area: &AreaKey| {
        let view = views.read::<Area>(area);

        area.area == AreaId::Backdrop && view.is_some_and(|view| view.kind == AreaKind::Backdrop)
    };
    if views.read::<Stack>(&())?.order.iter().any(veils) {
        return None;
    }
    let path = views.read::<ShownFiles>(&())?.active()?;

    Some(CaretTarget {
        path,
        in_preview: false,
    })
}

/// Рисуется ли курсор в тексте `typed`: клавиши у него или у строки ввода, взявшей их у редактора.
pub(super) fn shows_caret(typed: &CaretTarget, views: &ViewReader) -> bool {
    let stack = views.read::<Stack>(&());

    typed.in_preview || stack.is_none_or(|stack| *stack.focus_without_input() == EDITOR)
}

/// Команда текста по действию и как за ней идёт область; `page` - рядов на странице.
pub(super) fn command(act: KeyAction, page: f64) -> Option<(Command, ScrollMode)> {
    let turn = |lines: f64, select| {
        let motion = Motion::Lines(lines as isize);

        Some((Command::Move { motion, select }, ScrollMode::Page(lines)))
    };
    match act {
        KeyAction::CommonCancel => Some((Command::SingleCaret, ScrollMode::Reveal)),
        KeyAction::CaretPageUp => turn(-page, false),
        KeyAction::CaretPageDown => turn(page, false),
        KeyAction::CaretPageUpSelect => turn(-page, true),
        KeyAction::CaretPageDownSelect => turn(page, true),
        KeyAction::EditSelectAll => Some((Command::SelectAll, ScrollMode::Stay)),
        _ => Some((edit(act, false)?, ScrollMode::Reveal)),
    }
}

impl Texts {
    /// Текст дописан в конец: показанный, у которого был виден конец, идёт за ним.
    pub(super) fn append(&mut self, path: &PathBuf, text: String, cx: &mut Cx<Self>) {
        let shown = cx.read::<ShownFiles>(&()).and_then(|it| it.active()) == Some(path);
        let room = self.visible_size(path, cx).filter(|_| shown);
        if let Some(open) = self.open.get_mut(path, cx) {
            open.append(text, room, cx.now);
        }
    }

    /// Команда тексту, плавная прокрутка прервана. Текст под вопросом о диске не правится.
    pub(super) fn run(
        &mut self,
        path: &PathBuf,
        command: Command,
        follow: ScrollMode,
        cx: &mut Cx<Self>,
    ) {
        self.run_command(path, command, (follow, false), cx);
    }

    /// Команда тексту; `aimed` - она ставит курсор на место перехода.
    fn run_command(
        &mut self,
        path: &PathBuf,
        command: Command,
        (follow, aimed): (ScrollMode, bool),
        cx: &mut Cx<Self>,
    ) {
        if command.changes_text() && Self::is_read_only(path, cx) {
            return cx.refuse(UiText::EditNotEditable);
        }
        let (place, did) = (Self::text_rect(path, cx), CommandKind::from(&command));
        if let Some(open) = self.open.get_mut(path, cx) {
            let before = open.editor().buffer().revision();
            open.stop_animations(cx.now);
            open.apply(command);
            // Ширина колонки номеров - от числа строк.
            let room = place.map(|place| open.visible_size(place, &cx.views()));
            if let Some(room) = room.filter(|room| room.wrap != open.editor().wrap_width()) {
                open.apply(Command::Wrap(room.wrap));
            }
            open.follow(follow, room, cx.now);
            open.temporary &= open.editor().buffer().revision() == before;
            // Предпросмотр ставит место сам: команды пользователя не было.
            if !matches!(follow, ScrollMode::UpperThird) {
                let path = path.clone();
                cx.emit(TextsEvent::CommandDone {
                    path,
                    command_kind: did,
                    is_jump: aimed,
                });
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

    /// Команда от клавиши: курсор ушёл из-под указателя, выделение мышью прервано.
    pub(super) fn run_key_command(
        &mut self,
        path: &PathBuf,
        command: Command,
        follow: ScrollMode,
        cx: &mut Cx<Self>,
    ) {
        if cx.views().captured_source(&text_area(path.clone())) == Some(HitSpot::Text) {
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
            let caret_position = TextPosition { line, column };
            self.run(
                path,
                Command::SetCaret {
                    caret_position,
                    select,
                },
                ScrollMode::Stay,
                cx,
            );
        }
    }

    /// Перенос строк текста с клавишами - противоположный нынешнему.
    pub(super) fn wrap(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = caret_target(&cx.views()).map(|typed| typed.path.clone()) else {
            return;
        };
        if let Some(open) = self.open.get_mut(&path, cx) {
            open.wraps = Some(!open.wrapped(&cx.views()));
            self.update_layout(&path, cx);
        }
    }

    /// Показанное место: файл с клавишами и курсор в нём.
    fn current_location(&self, cx: &Cx<Self>) -> Option<(PathBuf, TextPosition)> {
        let path = cx.read::<ShownFiles>(&())?.active()?;

        Some((path.clone(), self.open.get(path)?.editor().caret_position()))
    }

    /// Переход к файлу `path`, а с `aim` - к месту в нём; предпросмотр (`peek`) ставит его в
    /// треть области.
    pub(super) fn jump(
        &mut self,
        path: &PathBuf,
        (aim, peek): (Option<JumpTarget>, bool),
        cause: JumpCause,
        cx: &mut Cx<Self>,
    ) {
        let from = self.current_location(cx);
        let to = aim.and_then(|aim| {
            let center = aim.center;
            let follow = match peek {
                true => ScrollMode::UpperThird,
                false => ScrollMode::JumpTo { center },
            };

            self.go_to(path, aim, follow, cx)
        });
        cx.emit(TextsEvent::Jumped {
            path: path.clone(),
            from,
            to,
            cause,
        });
    }

    /// Курсор - на место `aim`; место в самом тексте - итогом.
    fn go_to(
        &mut self,
        path: &PathBuf,
        aim: JumpTarget,
        follow: ScrollMode,
        cx: &mut Cx<Self>,
    ) -> Option<TextPosition> {
        let buffer = self.open.get(path)?.editor().buffer();
        let within = |at: TextPosition| match aim.utf16 {
            true => pepe_lib::lsp::position_in_buffer(buffer, at.line, at.column),
            false => at,
        };
        let (position, end) = (within(aim.at), aim.end.map(within));
        let place = |caret_position, select| Command::SetCaret {
            caret_position,
            select,
        };
        match end {
            Some(end) => {
                let start = match follow {
                    ScrollMode::UpperThird => follow,
                    _ => ScrollMode::Stay,
                };
                self.run_command(path, place(position, false), (start, true), cx);
                self.run_command(path, place(end, true), (follow, true), cx);
            }
            None => self.run_command(path, place(position, false), (follow, true), cx),
        }

        Some(position)
    }
}
