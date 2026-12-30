//! Указатель над текстом: что под точкой, нажатия, выделение мышью, перетаскивание ползунка и
//! размер кода.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Command;
use pepe_lib::{editor::caret_tracking::drag_speed, keymap::Gesture};
use pepe_ui::draw::{
    TextDecorations,
    code::{FOLD, FOLD_BADGE_PAD, GIT, MARK, TEXT_PAD, fold_badge_right, folded_span},
    docblock,
};

use super::{
    Texts, caret_target,
    edit::comment_marks,
    grid::RowLayout,
    msg::{JumpCause, OpenParams, TextsMsg},
    open::{OpenText, ScrollMode},
    view::{Row, Text, decorations, search_preview_text},
};
use crate::{
    changes::msg::ChangesMsg,
    config::msg::ConfigMsg,
    diag::msg::DiagMsg,
    exec::{
        Cx, ViewReader,
        input::{
            Action, CursorIcon, HitInfo, HitSpot, KeyAction, PointerCapture, TooltipContent,
            TooltipText,
        },
        view::{OpenCause, Point, Rect},
    },
    formatting::view::menu_label,
    hints::msg::HintsMsg,
    panes::view::text_area,
    popup::msg::{Anchor, PopupMsg},
    vcs::view::{ComparedCommit, is_in_request},
    widget::{
        scroll::{ScrollbarGeometry, max_top, page_rows},
        scrollbar,
    },
};

/// Левый и правый край значка или подписи от края области.
type HorizontalRange = (f32, f32);

/// Пункты меню, которые правят текст.
const EDIT_ACTIONS: [KeyAction; 7] = [
    KeyAction::EditCut,
    KeyAction::EditPaste,
    KeyAction::CodeFormat,
    KeyAction::EditComment,
    KeyAction::CodeRename,
    KeyAction::EditMoveLineUp,
    KeyAction::EditMoveLineDown,
];

/// Строки, которые свёрнуты или могут свернуться после строки `line`.
fn fold_at(
    layout: &RowLayout,
    decorations: &TextDecorations,
    line: usize,
) -> Option<(usize, usize)> {
    let foldable = &decorations.foldable;
    let find_index = || foldable.binary_search_by_key(&line, |fold| fold.0).ok();

    folded_span(layout.editor, line).or_else(|| find_index().map(|index| foldable[index]))
}

impl RowLayout<'_> {
    /// Края подписи свёрнутых строк `folded_label` в ряду `row`.
    pub(super) fn folded_label_edges(&self, row: &Row, folded_label: &str) -> HorizontalRange {
        let ui = self.style.scale.ui;
        let indent =
            (row.laid_line.text().chars()).take_while(|character| character.is_whitespace());
        let content = self.char_ranges(row, row.from + indent.count(), usize::MAX);
        let left = (content.first()).map_or(self.text_left(row), |range| range.0);

        (
            left - FOLD_BADGE_PAD * ui,
            fold_badge_right(self.text_right(row), self.grid.cell, folded_label, ui),
        )
    }

    /// Значок или подпись на фоне под точкой `at` области `rect`, их края и ряд.
    fn icon_at(
        &self,
        decorations: &TextDecorations,
        at: Point,
        rect: Rect,
    ) -> Option<(HitSpot, HorizontalRange, Row)> {
        let (x, y) = ((at.x - rect.x) as f32, at.y - rect.y);
        if let Some((head, _)) = self.unchanged_fold(decorations, y) {
            let row = self.row_at_height(y)?;

            return Some((HitSpot::UnchangedLines(head), (0.0, f32::INFINITY), row));
        }
        let row = self.row_at_height(y)?;
        // Ссылки оформленного докблока лежат поверх него.
        if let Some((index, _, edges)) = self.link(decorations, at, rect) {
            return Some((HitSpot::DocblockLink(row.line, index), edges, row));
        }
        let (ui, gutter, line) = (self.style.scale.ui, self.grid.gutter, row.line);
        let is_first_row = row.row_in_line == 0;
        let gutter_right = gutter - TEXT_PAD * ui;
        let icons_left = self.icons_left();
        let interfaces = &decorations.interface_names;
        let has_interface = || {
            interfaces
                .binary_search_by_key(&line, |mark| mark.line)
                .is_ok()
        };
        let has_implementation = || decorations.method_icon(line).is_some() || has_interface();
        let is_unchanged =
            (decorations.inline_diff.as_ref()).is_some_and(|diff| diff.is_folded_after(line));
        let has_fold_icon =
            is_first_row && !is_unchanged && fold_at(self, decorations, line).is_some();
        let fold_icon = has_fold_icon.then_some((
            HitSpot::Fold(line),
            (gutter_right - FOLD * ui, gutter_right),
        ));
        let has_docblock = || {
            (decorations
                .docs
                .binary_search_by_key(&line, |rendered_block| rendered_block.head))
            .is_ok()
        };
        let docblock_icon = (is_first_row && has_docblock()).then_some((
            HitSpot::Docblock(line),
            (icons_left, icons_left + MARK * ui),
        ));
        let implementation_icon = (is_first_row && has_implementation()).then_some((
            HitSpot::ImplementationIcon(line),
            (icons_left, icons_left + MARK * ui),
        ));
        let change_mark = (decorations.line_change(line, row.last)).map(|(index, _)| {
            let left = icons_left + MARK * ui;

            (HitSpot::LineChange(index), (left, left + GIT * ui))
        });
        let folded_label = super::paint::folded_label(self.editor, decorations, &row);
        let folded_badge = folded_label.map(|folded_label| {
            (
                HitSpot::FoldedLines(line),
                self.folded_label_edges(&row, &folded_label),
            )
        });
        // Оформленный докблок нажимается целиком.
        let is_rendered = has_docblock() && self.editor.is_tall(line);
        let rendered_block =
            is_rendered.then_some((HitSpot::Docblock(line), (gutter, f32::INFINITY)));
        let mut candidates = [
            fold_icon,
            docblock_icon,
            implementation_icon,
            change_mark,
            rendered_block,
            folded_badge,
        ]
        .into_iter()
        .flatten();
        let (spot, edges) =
            candidates.find(|(_, (left, gutter_right))| (*left..*gutter_right).contains(&x))?;

        Some((spot, edges, row))
    }

    /// Ссылка оформленного докблока под точкой `at` области `rect`: номер в блоке, адрес и края.
    pub(super) fn link(
        &self,
        decorations: &TextDecorations,
        at: Point,
        rect: Rect,
    ) -> Option<(usize, String, HorizontalRange)> {
        let (x, y) = ((at.x - rect.x) as f32, (at.y - rect.y) as i32);
        let row = self.row_at_height(at.y - rect.y)?;
        if !self.editor.is_tall(row.line) {
            return None;
        }
        let docs = &decorations.docs;
        let block = &docs[docs
            .binary_search_by_key(&row.line, |block| block.head)
            .ok()?];
        let top = row.top - (row.row_in_line * self.grid.line) as i32;
        let links = docblock::links(
            (self.style, self.fonts),
            (self.editor, block),
            (rect.area(), top),
            (self.grid.gutter, self.grid.shift),
        );

        links
            .into_iter()
            .enumerate()
            .find_map(|(index, (rect, url))| {
                let horizontal = rect.left..rect.left + rect.width;
                let vertical = rect.top..rect.top + rect.height as i32;
                let edges = (rect.left, rect.left + rect.width);
                (horizontal.contains(&x) && vertical.contains(&y)).then_some((index, url, edges))
            })
    }

    /// Всплывающая подсказка подписи после конца строки, если точка на этой подписи.
    fn note_tooltip_at(
        &self,
        decorations: &TextDecorations,
        at: Point,
        rect: Rect,
    ) -> Option<TooltipContent> {
        let (width, y) = (rect.area().width, at.y - rect.y);
        let (text, line, left, top) = match self.removed_line(decorations, y) {
            Some(removed_line) => {
                let (text, line, (left, _)) =
                    self.removed_note(decorations, removed_line, width)?;

                (text, line, left, removed_line.1)
            }
            None => {
                let row = self.row_at_height(y)?;
                let (line, (left, _)) = self.note(decorations, &row, width)?;
                let (_, text) = decorations.line_end_note.as_ref()?;

                (text.clone(), line, left, row.top)
            }
        };
        let note_rect = Rect::new(
            rect.x + f64::from(left),
            rect.y + f64::from(top),
            f64::from(line.width()),
            self.grid.line as f64,
        );

        note_rect.contains(at).then(|| TooltipContent {
            text: TooltipText::Text(text.into()),
            anchor: note_rect,
        })
    }
}

/// Точка, сдвинутая внутрь области: точка за краем встаёт у ближнего края.
fn clamp_to(at: Point, rect: Rect) -> Point {
    let clamp = |at: f64, from: f64, size: f64| at.clamp(from, (from + size - 1.0).max(from));

    Point {
        x: clamp(at.x, rect.x, rect.width),
        y: clamp(at.y, rect.y, rect.height),
    }
}

impl OpenText {
    /// Лежит ли точка вне текста: выше или ниже области, правее начала полосы прокрутки или левее
    /// первой колонки.
    fn is_outside_text(&self, at: Point, rect: Rect, now: Instant, views: &ViewReader) -> bool {
        let (x, y) = (at.x - rect.x, at.y - rect.y);
        let scrollbar_left = scrollbar::left_edge(rect.area().width, views.style().scale) as f64;
        if !(0.0..=rect.height).contains(&y) || x > scrollbar_left {
            return true;
        }
        let position_at = |at| self.caret_position_at(clamp_to(at, rect), rect, now, views);

        x < 0.0 || position_at(at) == position_at(Point { x: rect.x, ..at })
    }

    /// Строка, чья отметка замечания лежит на полосе прокрутки под точкой `at` области `rect`.
    /// Отметки ошибок лежат поверх предупреждений, а нижние строки - поверх верхних.
    fn problem_mark(
        &self,
        decorations: &TextDecorations,
        at: Point,
        rect: Rect,
        views: &ViewReader,
    ) -> Option<usize> {
        let (editor, area) = (self.editor(), rect.area());
        let point = ((at.x - rect.x) as f32, (at.y - rect.y) as i32);
        let top_count = self.scrollbar(rect, views).rows;
        let is_on_mark = |line: usize| {
            let row = (editor.row_of(line), top_count);

            scrollbar::is_on_mark(views.style(), (area.width, area.height), row, point)
        };
        let marks_of = |is_error: bool| {
            let starts = decorations.problem_lines.iter().rev();

            starts.filter(move |mark| mark.is_error == is_error)
        };

        (marks_of(true).chain(marks_of(false)))
            .map(|mark| mark.line)
            .find(|&line| is_on_mark(line))
    }

    /// Размеры полосы прокрутки области `rect`.
    fn scrollbar(&self, rect: Rect, views: &ViewReader) -> ScrollbarGeometry {
        let (height, line) = (rect.area().height, views.style().line());

        ScrollbarGeometry {
            height,
            line,
            scale: views.style().scale.ui,
            rows: max_top(self.editor().rows(), page_rows(height, line)) + 1,
        }
    }

    /// Прокручивает текст к точке `at` вне него так, как он ушёл бы за `seconds` секунд.
    fn autoscroll(
        &mut self,
        at: Point,
        seconds: f64,
        rect: Rect,
        views: &ViewReader,
        now: Instant,
    ) {
        let grid = self.row_layout(rect, now, views).grid;
        let width = rect.area().width;
        let (x, y) = (at.x - rect.x, at.y - rect.y);
        let scrollbar_left = scrollbar::left_edge(width, views.style().scale) as f64;
        let cell = f64::from(grid.cell);
        // Текст начинается за номерами строк и кончается у полосы прокрутки.
        let text_left = width as f64 - grid.columns(width) * cell;
        let row_delta = drag_speed(y, 0.0, rect.height, grid.line as f64) * seconds;
        let cell_delta = drag_speed(x, text_left, scrollbar_left, cell) * seconds;
        self.scroll_by((cell_delta, row_delta), grid.page(rect), now);
    }
}

impl Texts {
    /// Что под точкой `at` текста `path`. Полоса, значки и выбор места есть только у текста,
    /// который принимает клавиши: нажатие в другой сначала отдаёт клавиши ему.
    pub(super) fn point_at(
        &self,
        path: &PathBuf,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> HitInfo {
        let text_hit = HitInfo {
            menu_action: Some(Action::Menu),
            spot: HitSpot::Text,
            ..HitInfo::default()
        };
        let area = text_area(path.clone());
        let Some((open_text, (_, place))) = self.open_texts.get(path).zip(views.place(&area))
        else {
            return text_hit;
        };
        let is_caret_target =
            caret_target(views).is_some_and(|it| it.path == path && it.in_preview == place.on_top);
        // Текст без клавиш - одно место. Указатель над ним такой же, как над текстом с клавишами.
        if !is_caret_target {
            let cursor_icon = match open_text.editor().buffer().is_supported() {
                true => CursorIcon::Text,
                false => CursorIcon::Default,
            };
            return HitInfo {
                cursor_icon,
                ..text_hit
            };
        }
        let rect = place.at(now);
        // Пока текст выделяют мышью, полоса и значки под указателем не действуют.
        if (views.captured_source(&area)).is_some_and(HitSpot::is_text) {
            return HitInfo {
                cursor_icon: CursorIcon::Text,
                autoscrolls: open_text.is_outside_text(at, rect, now, views),
                ..text_hit
            };
        }
        // У полосы и значков своё место счёта нажатий: нажатие в текст сразу после них считается
        // первым.
        let button_hit = |spot| HitInfo {
            spot,
            cursor_icon: CursorIcon::Pointer,
            click_group: (usize::MAX, usize::MAX),
            ..HitInfo::default()
        };
        let width = rect.area().width;
        let thumb = open_text
            .scrollbar(rect, views)
            .thumb(open_text.drawn_origin(now).1);
        let x = (at.x - rect.x) as f32;
        let decorations = decorations(path, views);
        let is_preview = is_in_preview(views, path);
        if let Some(line) = open_text
            .problem_mark(&decorations, at, rect, views)
            .filter(|_| !is_preview)
        {
            return button_hit(HitSpot::ProblemMark(line));
        }
        if !is_preview
            && thumb.is_some()
            && x >= scrollbar::left_edge(width, views.style().scale) as f32
        {
            return button_hit(HitSpot::Scrollbar);
        }
        let layout = open_text.row_layout(rect, now, views);
        if let Some((icon_spot, (left, right), row)) = layout.icon_at(&decorations, at, rect) {
            let method_icon = decorations.method_icon(row.line);
            let tooltip = method_icon
                .filter(|_| icon_spot == HitSpot::ImplementationIcon(row.line))
                .map(|method_icon| TooltipContent {
                    text: TooltipText::Text(method_icon.tooltip.clone()),
                    anchor: Rect::new(
                        rect.x + f64::from(left),
                        rect.y + f64::from(row.top),
                        f64::from(right - left),
                        layout.grid.line as f64,
                    ),
                });

            return HitInfo {
                tooltip,
                ..button_hit(icon_spot)
            };
        }
        if let Some((line, _)) = layout.removed_line(&decorations, at.y - rect.y) {
            let position = open_text.caret_position_at(at, rect, now, views);

            return HitInfo {
                spot: HitSpot::RemovedLine(line),
                cursor_icon: CursorIcon::Text,
                click_group: (position.line, position.column),
                tooltip: layout.note_tooltip_at(&decorations, at, rect),
                ..text_hit
            };
        }
        if let Some(tooltip) = layout.note_tooltip_at(&decorations, at, rect) {
            return HitInfo {
                spot: HitSpot::LineEndNote(
                    layout
                        .row_at_height(at.y - rect.y)
                        .map_or(0, |row| row.line),
                ),
                tooltip: Some(tooltip),
                ..text_hit
            };
        }
        let position = open_text.caret_position_at(at, rect, now, views);
        // Над ссылкой, которую подчеркнул переход, указатель - рука.
        let is_over_link = decorations.link.is_some_and(|(line, start, end)| {
            let pointed_char = open_text.char_for_word(at, rect, now, views);

            pointed_char.line == line && (start..end).contains(&pointed_char.column)
        });
        let cursor_icon = match is_over_link {
            true => CursorIcon::Pointer,
            false => CursorIcon::Text,
        };

        HitInfo {
            cursor_icon,
            click_group: (position.line, position.column),
            ..text_hit
        }
    }

    /// Нажатие левой кнопки в месте `spot` текста, `clicks`-е подряд.
    pub(super) fn press(
        &mut self,
        path: &PathBuf,
        at: Point,
        (spot, clicks): (HitSpot, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            HitSpot::Scrollbar => {
                cx.capture_pointer(PointerCapture::Drag);
                self.drag_thumb(path, Some(at), cx);
            }
            HitSpot::Fold(line) | HitSpot::FoldedLines(line) | HitSpot::UnchangedLines(line) => {
                self.toggle_fold(path, line, cx);
            }
            // Значок у метода или интерфейса открывает переход.
            HitSpot::ImplementationIcon(_) => cx.act(
                Action::Key(KeyAction::CodeDefinition),
                spot,
                text_area(path.clone()),
            ),
            HitSpot::LineChange(change) => cx.send(ChangesMsg::ShowChange(path.clone(), change)),
            HitSpot::ProblemMark(line) => cx.send(DiagMsg::Mark {
                path: path.clone(),
                line,
            }),
            HitSpot::Docblock(line) => cx.send(HintsMsg::ToggleDoc(path.clone(), line)),
            HitSpot::DocblockLink(line, _) => self.press_link(path, line, at, cx),
            HitSpot::Text | HitSpot::RemovedLine(_) => self.press_text(path, at, clicks, cx),
            _ => {}
        }
    }

    /// Нажатие ссылки в точке `at` оформленного докблока, который начинается со строки `line`:
    /// адрес уходит подсказкам.
    fn press_link(&self, path: &PathBuf, line: usize, at: Point, cx: &mut Cx<Self>) {
        let (views, now) = (cx.views(), cx.now);
        let (Some(open_text), Some((_, place))) = (
            self.open_texts.get(path),
            views.place(&text_area(path.clone())),
        ) else {
            return;
        };
        let rect = place.at(now);
        let layout = open_text.row_layout(rect, now, &views);
        if let Some((_, url, _)) = layout.link(&decorations(path, &views), at, rect) {
            let path = path.clone();
            cx.send(HintsMsg::Link { path, line, url });
        }
    }

    /// Нажатие в текст. Первое ставит курсор, с Shift - выделяет до него, с Alt - добавляет или
    /// убирает курсор; второе выделяет слово, третье - строку. Одиночное без Alt и Ctrl начинает
    /// выделение мышью.
    fn press_text(&mut self, path: &PathBuf, at: Point, clicks: usize, cx: &mut Cx<Self>) {
        let (Some(open_text), Some(rect)) = (self.open_texts.get(path), Self::text_rect(path, cx))
        else {
            return;
        };
        let is_held = |gesture: Gesture| cx.views().are_modifiers_held(gesture.mods());
        let layout = open_text.row_layout(rect, cx.now, &cx.views());
        let caret_position = layout.caret_position_at(at, rect);
        let line = caret_position.line;
        match clicks {
            1 => {
                let (adds_caret, is_jump) = (is_held(Gesture::AddCaret), is_held(Gesture::Jump));
                let select = is_held(Gesture::Extend);
                let command = match adds_caret {
                    true => Command::ToggleCaret(caret_position),
                    false => Command::SetCaret {
                        caret_position,
                        select,
                    },
                };
                if !adds_caret && !is_jump {
                    cx.capture_pointer(PointerCapture::Drag);
                }
                self.run(path, command, ScrollMode::Stay, cx);
                // Переход из предпросмотра открывает его файл насовсем.
                if is_jump && search_preview_text(&cx.views()) == Some(path) {
                    let params = OpenParams {
                        show: true,
                        cause: JumpCause::SearchResult,
                        ..OpenParams::default()
                    };
                    let (path, target) = (path.clone(), Some((line, caret_position.column).into()));
                    cx.send(TextsMsg::Open {
                        path,
                        at: target,
                        params,
                    });
                }
                // Ctrl+щелчок переходит по ссылке или к определению.
                if is_jump && !adds_caret {
                    cx.act(
                        Action::Key(KeyAction::CodeDefinition),
                        HitSpot::Text,
                        text_area(path.clone()),
                    );
                }
            }
            2 => {
                let word = Command::SelectWord(layout.char_for_word(at, rect));
                self.run(path, word, ScrollMode::Reveal, cx);
            }
            _ => self.select_line(path, line, cx),
        }
    }

    /// Нажатие правой кнопки в точке `at` открывает меню действий. Единственный курсор без
    /// выделения встаёт под указатель, если тот над текстом. Меню нет, если файл открыт не как
    /// текст или его нельзя править; у файла запроса на слияние в меню нет правок.
    pub(super) fn menu(&mut self, path: &PathBuf, at: Point, spot: HitSpot, cx: &mut Cx<Self>) {
        let (Some(open_text), Some(rect)) = (self.open_texts.get(path), Self::text_rect(path, cx))
        else {
            return;
        };
        let is_in_request = is_in_request(path, &cx.views());
        if !open_text.editor().buffer().is_supported()
            || (Self::is_read_only(path, cx) && !is_in_request)
        {
            return;
        }
        let has_selection = open_text.editor().has_selection();
        if !has_selection && !open_text.has_multiple_carets() && spot != HitSpot::EditorMargin {
            let (caret_position, select) = (
                open_text.caret_position_at(at, rect, cx.now, &cx.views()),
                false,
            );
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
        let Some(open_text) = self.open_texts.get(path) else {
            return;
        };
        let has_server = cx
            .read::<Text>(path)
            .is_some_and(|text| text.served_as().is_some());
        let has_history = (cx.read::<ComparedCommit>(&()))
            .is_some_and(|repository| path.starts_with(&repository.toplevel));
        let text = open_text.editor().buffer().snapshot();
        let has_comments = comment_marks(path, &text, &cx.views()).is_some();
        let actions = [
            (KeyAction::GitBlame, true),
            (KeyAction::GitFileHistory, has_history),
            (KeyAction::GitLinesHistory, has_history),
            (KeyAction::EditCut, has_selection),
            (KeyAction::EditCopy, has_selection),
            (KeyAction::EditPaste, true),
            (KeyAction::CodeFormat, true),
            (KeyAction::EditComment, has_comments),
            (KeyAction::CodeRename, has_server),
            (KeyAction::EditMoveLineUp, true),
            (KeyAction::EditMoveLineDown, true),
            (KeyAction::CaretSelectNext, true),
            (KeyAction::CaretSelectEvery, true),
            (KeyAction::CaretSingle, open_text.has_multiple_carets()),
            (
                KeyAction::DocsRaw,
                self.shows_raw_docblocks(path) == Some(false),
            ),
            (
                KeyAction::DocsRendered,
                self.shows_raw_docblocks(path) == Some(true),
            ),
            (KeyAction::ViewWrap, true),
        ];
        let is_offered = |action: &KeyAction| !(is_in_request && EDIT_ACTIONS.contains(action));
        let wrap_action = open_text
            .is_wrapped(&cx.views())
            .then_some(KeyAction::ViewWrap);
        cx.send(PopupMsg::Menu {
            cause: OpenCause {
                action: Action::Menu,
                spot,
            },
            area: text_area(path.clone()),
            anchor: Anchor::Area(text_area(path.clone()), at),
            actions: actions
                .into_iter()
                .filter_map(|(action, is_enabled)| is_enabled.then_some(action))
                .filter(is_offered)
                .collect(),
            enabled: wrap_action.into_iter().collect(),
            labels: menu_label(path, &cx.views()).into_iter().collect(),
        });
    }

    /// Сворачивает строки после `line` или разворачивает их.
    fn toggle_fold(&self, path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let (Some(open_text), Some(rect)) = (self.open_texts.get(path), Self::text_rect(path, cx))
        else {
            return;
        };
        let layout = open_text.row_layout(rect, cx.now, &cx.views());
        if let Some((head, last)) = fold_at(&layout, &decorations(path, &cx.views()), line) {
            let path = path.clone();
            cx.send(TextsMsg::Fold { path, head, last });
        }
    }

    /// Нажатый указатель тянут в точку `at`; `autoscroll_seconds` - сколько времени прокручивать
    /// текст.
    pub(super) fn drag(
        &mut self,
        path: &PathBuf,
        at: Point,
        (spot, autoscroll_seconds): (HitSpot, Option<f64>),
        cx: &mut Cx<Self>,
    ) {
        if spot == HitSpot::Scrollbar {
            return self.drag_thumb(path, Some(at), cx);
        }
        let rect = Self::text_rect(path, cx);
        let Some((open_text, rect)) = self.open_texts.get_mut(path, cx).zip(rect) else {
            return;
        };
        // Место берётся до прокрутки: после неё курсор у правого края вставал бы за край и пропадал.
        let caret_position =
            open_text.caret_position_at(clamp_to(at, rect), rect, cx.now, &cx.views());
        if let Some(seconds) = autoscroll_seconds {
            open_text.autoscroll(at, seconds, rect, &cx.views(), cx.now);
        }
        let select = true;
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

    /// Ползунок полосы прокрутки тянут к точке `at`; `None` - отпустили.
    pub(super) fn drag_thumb(&mut self, path: &PathBuf, at: Option<Point>, cx: &mut Cx<Self>) {
        let rect = Self::text_rect(path, cx);
        let Some(open_text) = self.open_texts.get_mut(path, cx) else {
            return;
        };
        let Some((at, rect)) = at.zip(rect) else {
            return open_text.release_bar();
        };
        let scrollbar = open_text.scrollbar(rect, &cx.views());
        open_text.drag_bar(at.y - rect.y, scrollbar, cx.now);
    }

    /// Меняет размер кода на `step` пунктов.
    pub(super) fn zoom(step: Option<i32>, cx: &mut Cx<Self>) {
        if step.is_some() {
            cx.send(ConfigMsg::CodeSize { step });
        }
    }
}

/// Показан ли текст в предпросмотре: там у него нет полосы прокрутки.
fn is_in_preview(views: &ViewReader, path: &Path) -> bool {
    let place = views.place(&text_area(path.to_owned()));

    place.is_some_and(|(_, place)| place.on_top)
}
