//! Окошко вопроса: как оно выглядит, как отвечает на клавиши и как его двигают за шапку.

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

/// Ширина окошка при масштабе 1: три ширины по выбору вопроса, для строк-путей и для вопроса о
/// файле.
const SMALL_WIDTH: f32 = 380.0;
const MEDIUM_WIDTH: f32 = 480.0;
const WIDE_WIDTH: f32 = 520.0;
const PATHS_WIDTH: f32 = 560.0;
const FILE_QUESTION_WIDTH: f32 = 540.0;

/// Что должен сделать владелец окошка после клавиши.
#[derive(Debug, PartialEq)]
pub(super) enum DialogOutcome {
    Nothing,
    Press(usize),
}

/// Состояние окошка: что выбрано клавишами, куда оно сдвинуто и тянут ли его за шапку.
#[derive(Debug)]
pub(super) struct DialogState {
    focus: Option<Focus>,
    shift: (f32, f32),
    /// Точка, в которой указатель держит шапку.
    drag_point: Option<Point>,
}

impl DialogState {
    /// Если `focus` нет, выбран основной вариант.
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

    /// Выполняет действие клавиши в окошке с видом `view`. `cancel` - вариант отказа, `checks` -
    /// строки с флажками, которые можно переключить.
    pub(super) fn act(
        &mut self,
        action: KeyAction,
        (view, cancel): (&DialogView, Option<usize>),
        checks: &mut [(String, bool)],
    ) -> DialogOutcome {
        match key(
            view.focus,
            Some(action),
            (checks.len(), view.buttons.len(), cancel),
        ) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => self.focus = Some(focus),
            ModalAction::Press(option) => return DialogOutcome::Press(option),
            ModalAction::Toggle(row) => checks[row].1 ^= true,
        }

        DialogOutcome::Nothing
    }

    /// Нажали шапку, `clicks`-й раз подряд. Второе нажатие возвращает окошко на середину окна.
    pub(super) fn press_header(&mut self, at: Point, clicks: usize) {
        self.drag_point = Some(at);
        if clicks > 1 {
            (self.drag_point, self.shift) = (None, (0.0, 0.0));
        }
    }

    /// Шапку тянут в точку `at`: окошко движется за ней, но не выходит за границы `window`.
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
        let moved_view = DialogView {
            shift,
            ..view.clone()
        };
        self.shift = moved_view.layout((style, fonts), window).shift;
    }

    /// Возвращает выбор основному варианту: ответ уже отдан.
    pub(super) fn reset_focus(&mut self) {
        self.focus = None;
    }

    pub(super) fn release(&mut self) {
        self.drag_point = None;
    }
}

/// Кнопки вопроса и их вид: теряющая данные, основная или `other_kind`. Если сначала выбран отказ,
/// основной кнопки нет, кроме случая, когда кнопка одна.
fn buttons(question: &PopupQuestion, other_kind: ButtonKind) -> Vec<(String, ButtonKind)> {
    let is_single = question.options.len() == 1;
    let kind_of = |index: usize, danger: bool| match index == question.primary {
        _ if danger => ButtonKind::Danger,
        true if is_single || question.cancel != Some(index) => ButtonKind::Primary,
        _ => other_kind,
    };
    let options = question.options.iter().enumerate();

    options
        .map(|(index, option)| (option.label.clone(), kind_of(index, option.danger)))
        .collect()
}

/// Вид окошка вопроса. Папки в строках-путях показаны от корня проекта `root`.
pub(super) fn question_view(
    question: &PopupQuestion,
    state: &DialogState,
    (root, style): (&Path, &UiStyle),
) -> DialogView {
    let to_row = |(label, is_checked): &(String, bool)| match question.paths {
        true => (
            name(Path::new(label)),
            folder(Path::new(label), root),
            *is_checked,
        ),
        false => (label.clone(), String::new(), *is_checked),
    };
    let mut buttons = buttons(question, ButtonKind::Secondary);
    if let Some((option, exit)) = question.save
        && let Some((label, _)) = buttons.get_mut(option)
    {
        *label = save_label(exit, &question.checks);
    }
    let focus = state.focus(question.primary);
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
        checks: question.checks.iter().map(to_row).collect(),
        note,
        buttons,
        focus,
        shift: state.shift,
    }
}

/// Вид окошка вопроса о файле. Крестика у него нет: на вопрос нужно ответить.
pub(super) fn file_question_view(question: &FileQuestionView, state: &DialogState) -> DialogView {
    let popup_question = PopupQuestion {
        options: question.options.iter().map(QuestionOption::new).collect(),
        primary: question.primary,
        cancel: question.cancel,
        ..PopupQuestion::default()
    };

    DialogView {
        width: FILE_QUESTION_WIDTH,
        warning: true,
        title: question.title.clone(),
        close: false,
        name: question.name.clone(),
        text: question.text.clone(),
        checks: Vec::new(),
        note: String::new(),
        buttons: buttons(&popup_question, ButtonKind::Quiet),
        focus: state.focus(question.primary),
        shift: state.shift,
    }
}

impl DialogView {
    /// Раскладывает части окошка в окне `window`.
    pub(super) fn layout(
        &self,
        style_and_fonts: (&UiStyle, &Fonts),
        window: PixelRect,
    ) -> ModalLayout {
        self.with(|dialog| ModalLayout::new(style_and_fonts, dialog, window))
    }
}
