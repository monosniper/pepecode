//! Окошко вопроса: вид по данным вопроса, клавиши, флажки, сдвиг за шапку.

use std::path::Path;

use pepe_lib::{
    infra::util::{folder, name},
    popup::{ModalAction, key, save_label},
};
use pepe_ui::{
    draw::{
        Fonts, PixelRect, UiStyle,
        parts::{ButtonKind, Focus, ModalLayout},
    },
    keys::KeyAction,
    text::Phrase,
};

use super::{
    msg::{DialogWidth, PopupQuestion, QuestionOption},
    view::DialogView,
};
use crate::exec::view::{FileQuestionView, Point};

/// Ширина при масштабе 1: по размеру, со строками-путями, у вопроса о файле.
const SMALL_WIDTH: f32 = 380.0;
const MEDIUM_WIDTH: f32 = 480.0;
const WIDE_WIDTH: f32 = 520.0;
const PATHS_WIDTH: f32 = 560.0;
const FILE_QUESTION_WIDTH: f32 = 540.0;

/// Что от окошка осталось решить его владельцу.
#[derive(Debug, PartialEq)]
pub(super) enum DialogOutcome {
    Nothing,
    Press(usize),
}

/// Выбранное клавишами, сдвиг от места посреди и перетаскивание за шапку.
#[derive(Debug)]
pub(super) struct DialogState {
    focus: Option<Focus>,
    shift: (f32, f32),
    /// Где указатель держит шапку.
    drag_point: Option<Point>,
}

impl DialogState {
    /// Без `focus` выбран основной вариант.
    pub(super) fn new(focus: Option<Focus>) -> Self {
        DialogState {
            focus,
            shift: (0.0, 0.0),
            drag_point: None,
        }
    }

    pub(super) fn focus(&self, primary: usize) -> Focus {
        self.focus.unwrap_or(Focus::Button(primary))
    }

    /// Клавиша окошка с видом `view` и вариантом отказа `cancel`; флажки - в `checks`.
    pub(super) fn act(
        &mut self,
        act: KeyAction,
        (view, cancel): (&DialogView, Option<usize>),
        checks: &mut [(String, bool)],
    ) -> DialogOutcome {
        match key(
            view.focus,
            Some(act),
            (checks.len(), view.buttons.len(), cancel),
        ) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => self.focus = Some(focus),
            ModalAction::Press(option) => return DialogOutcome::Press(option),
            ModalAction::Toggle(row) => checks[row].1 ^= true,
        }

        DialogOutcome::Nothing
    }

    /// Нажата шапка, `clicks`-й раз подряд: второе нажатие возвращает окошко посреди окна.
    pub(super) fn press_header(&mut self, at: Point, clicks: usize) {
        self.drag_point = Some(at);
        if clicks > 1 {
            (self.drag_point, self.shift) = (None, (0.0, 0.0));
        }
    }

    /// Шапку тянут в точку `at`: окошко движется за ней и упирается в границы `window`.
    pub(super) fn drag_to(
        &mut self,
        at: Point,
        view: &DialogView,
        (style, fonts): (&UiStyle, &Fonts),
        window: PixelRect,
    ) {
        let Some(from) = self.drag_point.replace(at) else {
            return;
        };
        let shift = (
            self.shift.0 + (at.x - from.x) as f32,
            self.shift.1 + (at.y - from.y) as f32,
        );
        let moved = DialogView {
            shift,
            ..view.clone()
        };
        self.shift = moved.layout((style, fonts), window).shift;
    }

    /// Ответ отдан.
    pub(super) fn reset_focus(&mut self) {
        self.focus = None;
    }

    pub(super) fn release(&mut self) {
        self.drag_point = None;
    }
}

/// Вид кнопок: теряющая данные, основная, прочие - `rest`. Выбранный сначала отказ - не основная.
fn buttons(question: &PopupQuestion, rest: ButtonKind) -> Vec<(String, ButtonKind)> {
    let only = question.options.len() == 1;
    let role = |at: usize, danger: bool| match at == question.primary {
        _ if danger => ButtonKind::Danger,
        true if only || question.cancel != Some(at) => ButtonKind::Primary,
        _ => rest,
    };
    let options = question.options.iter().enumerate();

    options
        .map(|(at, option)| (option.label.clone(), role(at, option.danger)))
        .collect()
}

/// Вид окошка вопроса; строки-пути - от корня проекта `root`.
pub(super) fn question_view(
    question: &PopupQuestion,
    of: &DialogState,
    (root, style): (&Path, &UiStyle),
) -> DialogView {
    let check = |(row, on): &(String, bool)| match question.paths {
        true => (name(Path::new(row)), folder(Path::new(row), root), *on),
        false => (row.clone(), String::new(), *on),
    };
    let mut buttons = buttons(question, ButtonKind::Secondary);
    if let Some((at, exit)) = question.save
        && let Some((label, _)) = buttons.get_mut(at)
    {
        *label = save_label(exit, &question.checks);
    }
    let focus = of.focus(question.primary);
    let note = match focus {
        Focus::Row(_) => Phrase::RowNotButton {
            enter: &style.keys.get(KeyAction::ListAccept),
            tab: &style.keys.get(KeyAction::FocusNext),
        }
        .to_string(),
        Focus::Button(_) => String::new(),
    };
    let width = match question.size {
        _ if question.paths => PATHS_WIDTH,
        DialogWidth::Small => SMALL_WIDTH,
        DialogWidth::Medium => MEDIUM_WIDTH,
        DialogWidth::Wide => WIDE_WIDTH,
    };

    DialogView {
        width,
        warning: question.warning,
        title: question.title.clone(),
        close: true,
        name: question.name.clone(),
        text: question.text.clone(),
        checks: question.checks.iter().map(check).collect(),
        note,
        buttons,
        focus,
        shift: of.shift,
    }
}

/// Вид окошка вопроса о файле: кнопки "закрыть" нет, на вопрос отвечают.
pub(super) fn file_question_view(asked: &FileQuestionView, of: &DialogState) -> DialogView {
    let question = PopupQuestion {
        options: asked.options.iter().map(QuestionOption::new).collect(),
        primary: asked.primary,
        cancel: asked.cancel,
        ..PopupQuestion::default()
    };

    DialogView {
        width: FILE_QUESTION_WIDTH,
        warning: true,
        title: asked.title.clone(),
        close: false,
        name: asked.name.clone(),
        text: asked.text.clone(),
        checks: Vec::new(),
        note: String::new(),
        buttons: buttons(&question, ButtonKind::Quiet),
        focus: of.focus(asked.primary),
        shift: of.shift,
    }
}

impl DialogView {
    /// Место частей окошка в окне `window`.
    pub(super) fn layout(&self, by: (&UiStyle, &Fonts), window: PixelRect) -> ModalLayout {
        self.with(|dialog| ModalLayout::new(by, dialog, window))
    }
}
