//! Окошко вопроса: как оно выглядит, как отвечает на клавиши и как его двигают за шапку.

use std::path::Path;

use pepe_lib::{
    editor::scroll::WheelInput,
    files::untitled::is_untitled,
    infra::util::{folder, name},
    popup::{ModalAction, key, save_label},
};
use pepe_ui::{
    draw::{
        Fonts, PixelRect, UiStyle,
        parts::{ButtonKind, Focus, ModalLayout},
    },
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

use super::{
    msg::{DialogWidth, PopupQuestion, QuestionAside, QuestionOption, QuestionRow},
    view::DialogView,
};
use crate::{
    exec::{
        input::PointerCapture,
        view::{FileQuestionView, Point},
    },
    widget::{
        floating::{Bounds, FloatingWindow},
        scroll::RowScroll,
    },
};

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

/// Состояние окошка: что выбрано клавишами и куда оно сдвинуто. Содержимое растягиваться не умеет,
/// поэтому размер у окошка один.
#[derive(Debug)]
pub(super) struct DialogState {
    focus: Option<Focus>,
    window: FloatingWindow,
    /// Верхняя видимая строка списка.
    first_row: usize,
    wheel: RowScroll,
}

impl DialogState {
    /// Если `focus` нет, выбран основной вариант.
    pub(super) fn new(focus: Option<Focus>) -> Self {
        DialogState {
            focus,
            window: FloatingWindow::default(),
            first_row: 0,
            wheel: RowScroll::default(),
        }
    }

    pub(super) fn focus(&self, primary: usize) -> Focus {
        self.focus.unwrap_or(Focus::Button(primary))
    }

    /// Выполняет действие клавиши в окошке с видом `view`. `cancel` - вариант отказа, `checks` -
    /// строки с флажками, которые можно переключить, `page` - сколько строк списка видно.
    pub(super) fn act(
        &mut self,
        action: KeyAction,
        (view, cancel): (&DialogView, Option<usize>),
        checks: &mut [(String, bool)],
        page: usize,
    ) -> DialogOutcome {
        let file_shift = match action {
            KeyAction::ListUp => -1,
            KeyAction::ListDown => 1,
            KeyAction::ListPageUp => -(page as isize),
            KeyAction::ListPageDown => page as isize,
            KeyAction::ListFirst => isize::MIN,
            KeyAction::ListLast => isize::MAX,
            _ => 0,
        };
        if file_shift != 0 && !view.files.is_empty() {
            self.scroll_rows(file_shift, view.files.len(), page);
            return DialogOutcome::Nothing;
        }
        match key(
            view.focus,
            Some(action),
            ((checks.len(), page), view.buttons.len(), cancel),
        ) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => {
                self.focus = Some(focus);
                if let Focus::Row(row) = focus {
                    let first_visible = (row + 1).saturating_sub(page);
                    self.first_row = self.first_row.clamp(first_visible, row);
                }
            }
            ModalAction::Press(option) => return DialogOutcome::Press(option),
            ModalAction::Toggle(row) => checks[row].1 ^= true,
        }

        DialogOutcome::Nothing
    }

    /// Листает список из `count` строк, из которых видно `page`, на `shift` строк.
    fn scroll_rows(&mut self, shift: isize, count: usize, page: usize) {
        let last = count.saturating_sub(page);
        self.first_row = self.first_row.saturating_add_signed(shift).min(last);
    }

    /// Листает список из `count` строк, из которых видно `page`, колесом.
    pub(super) fn wheel(&mut self, wheel: WheelInput, count: usize, page: usize) {
        let rows = self.wheel.wheel(wheel);
        self.scroll_rows(rows, count, page);
    }

    /// Нажали шапку, `clicks`-й раз подряд.
    pub(super) fn press_header(&mut self, at: Point, clicks: usize) -> Option<PointerCapture> {
        self.window.press_header(at, clicks)
    }

    /// Шапку тянут в точку `at`: окошко движется за ней, но не выходит за границы `window`.
    pub(super) fn drag_to(
        &mut self,
        at: Point,
        view: &DialogView,
        (style, fonts): (&UiStyle, &Fonts),
        window: PixelRect,
    ) {
        let home_view = DialogView {
            shift: (0.0, 0.0),
            ..view.clone()
        };
        let home = home_view.layout((style, fonts), window).rect;
        let bounds = Bounds {
            window,
            home,
            min_size: (home.width, home.height as f32),
            scale: style.scale.ui,
        };
        self.window.drag(at, &bounds);
    }

    /// Возвращает выбор основному варианту: ответ уже отдан.
    pub(super) fn reset_focus(&mut self) {
        self.focus = None;
    }

    pub(super) fn release(&mut self) {
        self.window.release();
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

/// Вид окошка вопроса. Директории в строках-путях показаны от корня проекта `root`.
pub(super) fn question_view(
    question: &PopupQuestion,
    state: &DialogState,
    (root, style): (&Path, &UiStyle),
) -> DialogView {
    let to_row = |(label, is_checked): &(String, bool)| match question.paths {
        true => (
            name(Path::new(label)),
            match is_untitled(Path::new(label)) {
                true => t(UiText::NoFileYet).to_owned(),
                false => folder(Path::new(label), root),
            },
            *is_checked,
        ),
        false => (label.clone(), String::new(), *is_checked),
    };
    let mut buttons = buttons(question, ButtonKind::Secondary);
    if let Some((option, exit)) = question.save
        && let Some((label, kind)) = buttons.get_mut(option)
    {
        *label = save_label(exit, &question.checks);
        // Без отмеченных файлов кнопка ничего не сохраняет, и основной её не показывают.
        if question.checks.iter().all(|(_, is_checked)| !is_checked) {
            *kind = ButtonKind::Secondary;
        }
    }
    let focus = state.focus(question.primary);
    let note = match focus {
        Focus::Row(_) => Phrase::RowNotButton {
            enter: shown(style.keys.get(KeyAction::ListAccept)),
            tab: shown(style.keys.get(KeyAction::FocusNext)),
        }
        .to_string(),
        Focus::Button(_) => String::new(),
    };
    let width = match question.size {
        _ if question.paths || !question.files.is_empty() || !question.rows.is_empty() => {
            PATHS_WIDTH
        }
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
        check_asides: (question.checks.iter().zip(&question.check_asides))
            .map(|((label, _), aside)| (aside.clone(), is_untitled(Path::new(label))))
            .collect(),
        files: (question.files.iter())
            .map(|(path, count)| QuestionRow {
                icon: None,
                name: name(path),
                detail: folder(path, root),
                aside: QuestionAside::Count(*count),
            })
            .chain(question.rows.iter().cloned())
            .collect(),
        first_row: state.first_row,
        note,
        buttons,
        focus,
        shift: state.window.view().offset,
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
        check_asides: Vec::new(),
        files: Vec::new(),
        first_row: 0,
        note: String::new(),
        buttons: buttons(&popup_question, ButtonKind::Quiet),
        focus: state.focus(question.primary),
        shift: state.window.view().offset,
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
