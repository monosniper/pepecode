//! Окошко вопроса: как оно выглядит, как отвечает на клавиши и как его двигают за шапку.

use std::path::{Path, PathBuf};

use pepe_lib::{
    editor::scroll::WheelInput,
    files::untitled::is_untitled,
    infra::util::{folder, name},
    popup::{ModalAction, key, save_label},
};
use pepe_ui::{
    draw::{
        Fonts, PixelRect, Scale, UiStyle,
        parts::{ButtonKind, Focus, ModalLayout},
    },
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

use super::{
    msg::{CheckLabel, DialogWidth, PopupQuestion, QuestionAside, QuestionOption, QuestionRow},
    view::DialogView,
};
use crate::{
    exec::{
        input::PointerCapture,
        view::{FileQuestionView, Point},
    },
    widget::{
        floating::{Bounds, FloatingWindow},
        scroll::BodyScroll,
    },
};

/// Предел ширины окошка при масштабе 1: три ширины по выбору вопроса, для строк-путей и для вопроса
/// о файле.
const SMALL_WIDTH: f32 = 380.0;
const MEDIUM_WIDTH: f32 = 480.0;
const WIDE_WIDTH: f32 = 520.0;
const PATHS_WIDTH: f32 = 560.0;
const FILE_QUESTION_WIDTH: f32 = 540.0;
/// На сколько стрелка прокручивает тело окошка при масштабе 1.
const SCROLL_STEP: f32 = 24.0;

/// Что должен сделать владелец окошка после клавиши.
#[derive(Debug, PartialEq)]
pub(super) enum DialogOutcome {
    Nothing,
    Press(usize),
}

/// Состояние окошка: что выбрано клавишами, куда оно сдвинуто и на сколько прокручено. Содержимое
/// растягиваться не умеет, поэтому размер у окошка один.
#[derive(Debug)]
pub(super) struct DialogState {
    focus: Option<Focus>,
    window: FloatingWindow,
    scroll: BodyScroll,
}

impl DialogState {
    /// Если `focus` нет, выбран основной вариант.
    pub(super) fn new(focus: Option<Focus>) -> Self {
        DialogState {
            focus,
            window: FloatingWindow::default(),
            scroll: BodyScroll::default(),
        }
    }

    pub(super) fn focus(&self, primary: usize) -> Focus {
        self.focus.unwrap_or(Focus::Button(primary))
    }

    /// Выполняет действие клавиши в окошке с видом `view` и раскладкой `layout`. `cancel` - вариант
    /// отказа, `checks` - строки с флажками, которые можно переключить. Стрелки, PageUp и PageDown
    /// ходят по строкам с флажками, а когда выбрана кнопка - прокручивают тело.
    pub(super) fn act(
        &mut self,
        action: KeyAction,
        (view, cancel): (&DialogView, Option<usize>),
        checks: &mut [(CheckLabel, bool)],
        (layout, scale): (&ModalLayout, Scale),
    ) -> DialogOutcome {
        let (body, step) = (&layout.body, SCROLL_STEP * scale.ui);
        let distance = match action {
            KeyAction::ListUp => -step,
            KeyAction::ListDown => step,
            KeyAction::ListPageUp => -body.page(),
            KeyAction::ListPageDown => body.page(),
            KeyAction::ListFirst => f32::MIN,
            KeyAction::ListLast => f32::MAX,
            _ => 0.0,
        };
        if distance != 0.0 && matches!(view.focus, Focus::Button(_)) {
            self.scroll.scroll_by(distance, body);
            return DialogOutcome::Nothing;
        }
        let page = layout.page_rows(scale);
        match key(
            view.focus,
            Some(action),
            ((checks.len(), page), view.buttons.len(), cancel),
        ) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => {
                self.focus = Some(focus);
                if let Focus::Row(row) = focus {
                    self.scroll.reveal(layout.check_span(scale, row), body);
                }
            }
            ModalAction::Press(option) => return DialogOutcome::Press(option),
            ModalAction::Toggle(row) => checks[row].1 ^= true,
        }

        DialogOutcome::Nothing
    }

    /// Прокручивает тело окошка с раскладкой `layout` колесом.
    pub(super) fn wheel(&mut self, wheel: WheelInput, layout: &ModalLayout, scale: Scale) {
        self.scroll
            .wheel(wheel, SCROLL_STEP * scale.ui, &layout.body);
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
    let to_row = |(label, is_checked): &(CheckLabel, bool)| {
        let (name, folder) = match label {
            CheckLabel::Text(text) => (text.clone(), String::new()),
            CheckLabel::File(path) if is_untitled(path) => {
                (name(path), t(UiText::NoFileYet).to_owned())
            }
            CheckLabel::File(path) => (name(path), folder(path, root)),
        };

        (name, folder, *is_checked)
    };
    let mut buttons = buttons(question, ButtonKind::Secondary);
    if let Some((option, exit)) = question.save
        && let Some((label, kind)) = buttons.get_mut(option)
    {
        let files: Vec<(PathBuf, bool)> = (question.checks.iter())
            .filter_map(|(label, is_checked)| Some((label.file()?.clone(), *is_checked)))
            .collect();
        *label = save_label(exit, &files);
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
        _ if question
            .checks
            .iter()
            .any(|(label, _)| label.file().is_some())
            || !question.files.is_empty()
            || !question.rows.is_empty() =>
        {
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
            .map(|((label, _), aside)| {
                let is_untitled = label.file().is_some_and(|path| is_untitled(path));

                (aside.clone(), is_untitled)
            })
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
        scroll_top: state.scroll.top(),
        note,
        buttons,
        focus,
        shift: state.window.view().offset,
    }
}

/// Вид окошка вопроса о файле. Крестика у него нет: ответ, который ничего не меняет, есть среди
/// кнопок.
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
        scroll_top: state.scroll.top(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unsaved_changes::question_about;

    /// Невидимые знаки в пути проекта показаны записью, а директория файла всё равно считается от
    /// его корня.
    #[test]
    fn folder_is_shown_from_a_root_with_invisible_signs() {
        let root = Path::new("/p/my\u{200b}project");
        let rows = vec![(root.join("src/a\u{200b}.rs"), "1 правка".to_owned())];
        let question = question_about(false, rows);
        let style = &pepe_ui::draw::DEFAULT_STYLE;
        let view = question_view(&question, &DialogState::new(None), (root, style));
        let expected = (
            "a\\u{200B}.rs".to_owned(),
            folder(&root.join("src/a"), root),
            true,
        );
        assert_eq!(view.checks, [expected]);
        assert!(!view.checks[0].1.contains("project"), "{:?}", view.checks);
    }
}
