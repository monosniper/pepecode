//! Указатель над текстом: что под точкой, нажатия, выделение мышью, перетаскивание ползунка,
//! размер кода.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Command;
use pepe_lib::{editor::cursor_tracking::drag_speed, keymap::Gesture};
use pepe_ui::draw::{
    TextDecorations,
    code::{
        FOLD, FOLD_BADGE_PAD, GIT, MARK, TEXT_PAD, fold_badge_right, folded_lines_label,
        folded_span,
    },
    docblock,
};

use super::{
    Texts, caret_target,
    grid::RowLayout,
    msg::{JumpCause, OpenParams, TextsMsg},
    open::{OpenText, ScrollMode},
    view::{Row, decorations, search_preview_text},
};
use crate::{
    config::msg::ConfigMsg,
    diag::msg::DiagMsg,
    exec::{
        Cx, ViewReader,
        input::{
            Action, Cursor as Pointer, HitInfo, InputSource, KeyAction, PointerCapture,
            TooltipContent, TooltipText,
        },
        view::{Origin, Point, Rect},
    },
    hints::msg::HintsMsg,
    panes::view::text_area,
    popup::msg::{Anchor, PopupMsg},
    widget::{scroll::ScrollbarGeometry, scrollbar},
};

/// Место значка или подписи на фоне: левый и правый край от края области.
type HorizontalRange = (f32, f32);

/// Свёртка строки `line`: сделанная или возможная.
fn fold_at(sheet: &RowLayout, decor: &TextDecorations, line: usize) -> Option<(usize, usize)> {
    let foldable = &decor.foldable;
    let able = || foldable.binary_search_by_key(&line, |fold| fold.0).ok();

    folded_span(sheet.editor, line).or_else(|| able().map(|at| foldable[at]))
}

impl RowLayout<'_> {
    /// Края подписи свёрнутых строк `more` в ряду `row`.
    pub(super) fn folded_label_edges(&self, row: &Row, more: &str) -> HorizontalRange {
        let ui = self.look.scale.ui;
        let stop = |column| {
            self.grid.gutter + row.continuation_indent - self.grid.shift + row.char_edge(column)
        };
        let indent = (row.laid.text().chars()).take_while(|sign| sign.is_whitespace());

        (
            stop(row.from + indent.count()) - FOLD_BADGE_PAD * ui,
            fold_badge_right(stop(usize::MAX), self.grid.cell, more, ui),
        )
    }

    /// Значок или подпись на фоне под точкой `at` области `place` и их края.
    fn mark(
        &self,
        decor: &TextDecorations,
        at: Point,
        place: Rect,
    ) -> Option<(InputSource, HorizontalRange, Row)> {
        let (x, down) = ((at.x - place.x) as f32, at.y - place.y);
        let row = self.row_at_height(down)?;
        // Ссылки оформленного блока - поверх него.
        if let Some((index, _, edges)) = self.link(decor, at, place) {
            return Some((InputSource::DocblockLink(row.line, index), edges, row));
        }
        let (ui, gutter, line) = (self.look.scale.ui, self.grid.gutter, row.line);
        let first = row.row_in_line == 0;
        let right = gutter - TEXT_PAD * ui;
        let sign = gutter - (MARK + GIT + FOLD + TEXT_PAD) * ui;
        let contracts = &decor.interface_names;
        let contract = || {
            contracts
                .binary_search_by_key(&line, |mark| mark.line)
                .is_ok()
        };
        let signed = || decor.method_sign(line).is_some() || contract();
        let fold = (first && fold_at(self, decor, line).is_some())
            .then_some((InputSource::Fold(line), (right - FOLD * ui, right)));
        let documented = || (decor.docs.binary_search_by_key(&line, |block| block.head)).is_ok();
        let doc = (first && documented())
            .then_some((InputSource::Docblock(line), (sign, sign + MARK * ui)));
        let sign = (first && signed()).then_some((
            InputSource::ImplementationIcon(line),
            (sign, sign + MARK * ui),
        ));
        let more = folded_lines_label(self.editor, line).filter(|_| row.last);
        let plate = more.map(|more| {
            (
                InputSource::FoldedLines(line),
                self.folded_label_edges(&row, &more),
            )
        });
        // Оформленный блок нажимается весь.
        let tall = documented() && self.editor.is_tall(line);
        let block = tall.then_some((InputSource::Docblock(line), (gutter, f32::INFINITY)));
        let mut marks = [fold, doc, sign, block, plate].into_iter().flatten();
        let (source, edges) = marks.find(|(_, (left, right))| (*left..*right).contains(&x))?;

        Some((source, edges, row))
    }

    /// Ссылка оформленного докблока под точкой `at` области `place`: номер в блоке, адрес и края.
    pub(super) fn link(
        &self,
        decor: &TextDecorations,
        at: Point,
        place: Rect,
    ) -> Option<(usize, String, HorizontalRange)> {
        let (x, y) = ((at.x - place.x) as f32, (at.y - place.y) as i32);
        let row = self.row_at_height(at.y - place.y)?;
        if !self.editor.is_tall(row.line) {
            return None;
        }
        let docs = &decor.docs;
        let block = &docs[docs
            .binary_search_by_key(&row.line, |block| block.head)
            .ok()?];
        let top = row.top - (row.row_in_line * self.grid.line) as i32;
        let links = docblock::links(
            (self.look, self.fonts),
            (self.editor, block),
            (place.area(), top),
            (self.grid.gutter, self.grid.shift),
        );

        links
            .into_iter()
            .enumerate()
            .find_map(|(index, (rect, url))| {
                let across = rect.left..rect.left + rect.width;
                let down = rect.top..rect.top + rect.height as i32;
                let edges = (rect.left, rect.left + rect.width);
                (across.contains(&x) && down.contains(&y)).then_some((index, url, edges))
            })
    }

    /// Подсказка подписи после конца строки, если точка на ней.
    fn note_tip_at(
        &self,
        decor: &TextDecorations,
        at: Point,
        place: Rect,
    ) -> Option<TooltipContent> {
        let row = self.row_at_height(at.y - place.y)?;
        let (line, (left, _)) = self.note(decor, &row, place.area().width)?;
        let (_, text) = decor.line_end_note.as_ref()?;
        let spot = Rect::new(
            place.x + f64::from(left),
            place.y + f64::from(row.top),
            f64::from(line.width()),
            self.grid.line as f64,
        );

        spot.contains(at).then(|| TooltipContent {
            text: TooltipText::Text(text.as_str().into()),
            anchor: spot,
        })
    }
}

/// Точка внутри области: за краем - у ближнего края.
fn clamp_to(at: Point, place: Rect) -> Point {
    let within = |at: f64, from: f64, size: f64| at.clamp(from, (from + size - 1.0).max(from));

    Point {
        x: within(at.x, place.x, place.width),
        y: within(at.y, place.y, place.height),
    }
}

impl OpenText {
    /// Точка вне текста: выше или ниже области, правее начала полосы прокрутки, левее первой
    /// колонки.
    fn is_outside_text(&self, at: Point, place: Rect, now: Instant, seen: &ViewReader) -> bool {
        let (x, y) = (at.x - place.x, at.y - place.y);
        let bar = scrollbar::left_edge(place.area().width, seen.look().scale) as f64;
        if !(0.0..=place.height).contains(&y) || x > bar {
            return true;
        }
        let locate = |at| self.caret_position_at(clamp_to(at, place), place, now, seen);

        x < 0.0 || locate(at) == locate(Point { x: place.x, ..at })
    }

    /// Строка отметки замечаний у полосы под точкой `at` области `place`: ошибки поверх
    /// предупреждений, нижние строки поверх верхних.
    fn problem_mark(
        &self,
        decor: &TextDecorations,
        at: Point,
        place: Rect,
        seen: &ViewReader,
    ) -> Option<usize> {
        let (editor, area) = (self.editor(), place.area());
        let point = ((at.x - place.x) as f32, (at.y - place.y) as i32);
        let hit = |line: usize| {
            let row = (editor.row_of(line), editor.rows());

            scrollbar::is_on_mark(seen.look(), (area.width, area.height), row, point)
        };
        let level = |error: bool| {
            let starts = decor.problem_lines.iter().rev();

            starts.filter(move |start| start.error == error)
        };

        (level(true).chain(level(false)))
            .map(|start| start.line)
            .find(|&line| hit(line))
    }

    /// Полоса прокрутки области `place`.
    fn scrollbar(&self, place: Rect, seen: &ViewReader) -> ScrollbarGeometry {
        ScrollbarGeometry {
            height: place.area().height,
            line: seen.look().line(),
            scale: seen.look().scale.ui,
            rows: self.editor().rows(),
        }
    }

    /// Автопрокрутка текста к точке `at` вне него на `seconds` секунд.
    fn autoscroll(
        &mut self,
        at: Point,
        seconds: f64,
        place: Rect,
        seen: &ViewReader,
        now: Instant,
    ) {
        let grid = self.row_layout(place, now, seen).grid;
        let width = place.area().width;
        let (x, y) = (at.x - place.x, at.y - place.y);
        let bar = scrollbar::left_edge(width, seen.look().scale) as f64;
        let cell = f64::from(grid.cell);
        // Края текста по горизонтали: за номерами строк и у полосы прокрутки.
        let numbers = width as f64 - grid.columns(width) * cell;
        let down = drag_speed(y, 0.0, place.height, grid.line as f64) * seconds;
        let across = drag_speed(x, numbers, bar, cell) * seconds;
        self.scroll_by((across, down), grid.columns(width), now);
    }
}

impl Texts {
    /// Что под точкой `at` текста `path`. Полоса, значки и выбор места - у текста, который
    /// принимает клавиши: нажатие в другой сперва отдаёт ему клавиши.
    pub(super) fn point_at(
        &self,
        path: &PathBuf,
        at: Point,
        now: Instant,
        seen: &ViewReader,
    ) -> HitInfo {
        let text = HitInfo {
            menu_action: Some(Action::Menu),
            source: InputSource::Text,
            ..HitInfo::default()
        };
        let area = text_area(path.clone());
        let Some((open, (_, place))) = self.open.get(path).zip(seen.place(&area)) else {
            return text;
        };
        let here =
            caret_target(seen).is_some_and(|it| it.path == path && it.in_preview == place.on_top);
        // Текст без клавиш - одно место; над ним указатель текстовый, как у текста с клавишами.
        if !here {
            let cursor = match open.editor().buffer().is_supported() {
                true => Pointer::Text,
                false => Pointer::Default,
            };
            return HitInfo { cursor, ..text };
        }
        let place = place.at(now);
        // Пока выделяют мышью, полоса и значки под указателем ни при чём.
        if seen.captured_source(&area) == Some(InputSource::Text) {
            return HitInfo {
                cursor: Pointer::Text,
                autoscrolls: open.is_outside_text(at, place, now, seen),
                ..text
            };
        }
        // Нажатия по полосе и значкам считаются не в месте текста: нажатие в текст после них -
        // первое.
        let hand = |source| HitInfo {
            source,
            cursor: Pointer::Pointer,
            click_group: (usize::MAX, usize::MAX),
            ..HitInfo::default()
        };
        let width = place.area().width;
        let bar = open.scrollbar(place, seen).thumb(open.drawn_origin(now).1);
        let x = (at.x - place.x) as f32;
        let decor = decorations(path, seen);
        let over = is_in_preview(seen, path);
        if let Some(line) = open.problem_mark(&decor, at, place, seen).filter(|_| !over) {
            return hand(InputSource::ProblemMark(line));
        }
        if !over && bar.is_some() && x >= scrollbar::left_edge(width, seen.look().scale) as f32 {
            return hand(InputSource::Scrollbar);
        }
        let sheet = open.row_layout(place, now, seen);
        if let Some((source, (left, right), row)) = sheet.mark(&decor, at, place) {
            let sign = decor.method_sign(row.line);
            let tip = sign
                .filter(|_| source == InputSource::ImplementationIcon(row.line))
                .map(|sign| TooltipContent {
                    text: TooltipText::Text(sign.tip.clone()),
                    anchor: Rect::new(
                        place.x + f64::from(left),
                        place.y + f64::from(row.top),
                        f64::from(right - left),
                        sheet.grid.line as f64,
                    ),
                });

            return HitInfo {
                tooltip: tip,
                ..hand(source)
            };
        }
        if let Some(tip) = sheet.note_tip_at(&decor, at, place) {
            return HitInfo {
                source: InputSource::LineEndNote(
                    sheet
                        .row_at_height(at.y - place.y)
                        .map_or(0, |row| row.line),
                ),
                tooltip: Some(tip),
                ..text
            };
        }
        let spot = open.caret_position_at(at, place, now, seen);
        // Над ссылкой, которую показал переход, - рука.
        let linked = decor.link.is_some_and(|(line, start, end)| {
            let letter = open.char_for_word(at, place, now, seen);

            letter.line == line && (start..end).contains(&letter.column)
        });
        let cursor = match linked {
            true => Pointer::Pointer,
            false => Pointer::Text,
        };

        HitInfo {
            cursor,
            click_group: (spot.line, spot.column),
            ..text
        }
    }

    /// Левая кнопка нажата в месте `source` текста, `clicks`-й раз подряд.
    pub(super) fn press(
        &mut self,
        path: &PathBuf,
        at: Point,
        (source, clicks): (InputSource, usize),
        cx: &mut Cx<Self>,
    ) {
        match source {
            InputSource::Scrollbar => {
                cx.capture_pointer(PointerCapture::Drag);
                self.drag_thumb(path, Some(at), cx);
            }
            InputSource::Fold(line) | InputSource::FoldedLines(line) => {
                self.toggle_fold(path, line, cx)
            }
            // Значок у метода или интерфейса - переходу.
            InputSource::ImplementationIcon(_) => cx.act(
                Action::Key(KeyAction::CodeDefinition),
                source,
                text_area(path.clone()),
            ),
            InputSource::ProblemMark(line) => cx.send(DiagMsg::Mark {
                path: path.clone(),
                line,
            }),
            InputSource::Docblock(line) => cx.send(HintsMsg::ToggleDoc(path.clone(), line)),
            InputSource::DocblockLink(line, _) => self.press_link(path, line, at, cx),
            InputSource::Text => self.press_text(path, at, clicks, cx),
            _ => {}
        }
    }

    /// Нажата ссылка оформленного докблока с первой строкой `line` в точке `at`: адрес -
    /// подсказкам.
    fn press_link(&self, path: &PathBuf, line: usize, at: Point, cx: &mut Cx<Self>) {
        let (seen, now) = (cx.views(), cx.now);
        let (Some(open), Some((_, place))) =
            (self.open.get(path), seen.place(&text_area(path.clone())))
        else {
            return;
        };
        let place = place.at(now);
        let sheet = open.row_layout(place, now, &seen);
        if let Some((_, url, _)) = sheet.link(&decorations(path, &seen), at, place) {
            let path = path.clone();
            cx.send(HintsMsg::Link { path, line, url });
        }
    }

    /// Нажатие в текст: Alt - курсор добавлен или убран, второе - слово, третье - строка, иначе
    /// курсор (Shift - с выделением). Одиночное без Alt и Ctrl начинает выделение мышью.
    fn press_text(&mut self, path: &PathBuf, at: Point, clicks: usize, cx: &mut Cx<Self>) {
        let (Some(open), Some(place)) = (self.open.get(path), Self::place(path, cx)) else {
            return;
        };
        let held = |gesture: Gesture| cx.views().modifiers_held(gesture.mods());
        let sheet = open.row_layout(place, cx.now, &cx.views());
        let cursor = sheet.caret_position_at(at, place);
        let line = cursor.line;
        match clicks {
            1 => {
                let (add, jump) = (held(Gesture::AddCaret), held(Gesture::Jump));
                let select = held(Gesture::Extend);
                let command = match add {
                    true => Command::ToggleCaret(cursor),
                    false => Command::SetCaret { cursor, select },
                };
                if !add && !jump {
                    cx.capture_pointer(PointerCapture::Drag);
                }
                self.run(path, command, ScrollMode::Stay, cx);
                // Переход из предпросмотра: его файл открыт насовсем.
                if jump && search_preview_text(&cx.views()) == Some(path) {
                    let how = OpenParams {
                        show: true,
                        cause: JumpCause::SearchResult,
                        ..OpenParams::default()
                    };
                    let (path, at) = (path.clone(), Some((line, cursor.column).into()));
                    cx.send(TextsMsg::Open { path, at, how });
                }
                // Ctrl+щелчок - переход по ссылке или к определению.
                if jump && !add {
                    cx.act(
                        Action::Key(KeyAction::CodeDefinition),
                        InputSource::Text,
                        text_area(path.clone()),
                    );
                }
            }
            2 => {
                let word = Command::SelectWord(sheet.char_for_word(at, place));
                self.run(path, word, ScrollMode::Reveal, cx);
            }
            _ => self.select_line(path, line, cx),
        }
    }

    /// Правая кнопка нажата у точки `at`: одинокий курсор без выделения встаёт под неё, если она над
    /// текстом, и открывается меню действий. Не у текста и под вопросом о диске меню нет.
    pub(super) fn menu(
        &mut self,
        path: &PathBuf,
        at: Point,
        source: InputSource,
        cx: &mut Cx<Self>,
    ) {
        let (Some(open), Some(place)) = (self.open.get(path), Self::place(path, cx)) else {
            return;
        };
        if !open.editor().buffer().is_supported() || Self::is_read_only(path, cx) {
            return;
        }
        let selected = open.editor().has_selection();
        if !selected && !open.has_multiple_carets() && source != InputSource::EditorMargin {
            let (cursor, select) = (
                open.caret_position_at(at, place, cx.now, &cx.views()),
                false,
            );
            self.run(
                path,
                Command::SetCaret { cursor, select },
                ScrollMode::Stay,
                cx,
            );
        }
        let Some(open) = self.open.get(path) else {
            return;
        };
        let acts = [
            (KeyAction::GitBlame, true),
            (KeyAction::EditCut, selected),
            (KeyAction::EditCopy, selected),
            (KeyAction::EditPaste, true),
            (KeyAction::CaretSelectNext, true),
            (KeyAction::CaretSelectEvery, true),
            (KeyAction::CaretSingle, open.has_multiple_carets()),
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
        let on = open.wrapped(&cx.views()).then_some(KeyAction::ViewWrap);
        let act = Action::Menu;
        cx.send(PopupMsg::Menu {
            origin: Origin {
                action: act,
                source,
            },
            area: text_area(path.clone()),
            anchor: Anchor::Area(text_area(path.clone()), at),
            acts: acts
                .into_iter()
                .filter_map(|(act, on)| on.then_some(act))
                .collect(),
            enabled: on.into_iter().collect(),
        });
    }

    /// Свёртка строки `line` сделана или раскрыта.
    fn toggle_fold(&self, path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let (Some(open), Some(place)) = (self.open.get(path), Self::place(path, cx)) else {
            return;
        };
        let sheet = open.row_layout(place, cx.now, &cx.views());
        if let Some((head, last)) = fold_at(&sheet, &decorations(path, &cx.views()), line) {
            let path = path.clone();
            cx.send(TextsMsg::Fold { path, head, last });
        }
    }

    /// Захваченный указатель тянут в точку `at`; `pull` - секунды автопрокрутки.
    pub(super) fn drag(
        &mut self,
        path: &PathBuf,
        at: Point,
        (source, pull): (InputSource, Option<f64>),
        cx: &mut Cx<Self>,
    ) {
        if source == InputSource::Scrollbar {
            return self.drag_thumb(path, Some(at), cx);
        }
        let place = Self::place(path, cx);
        let Some((open, place)) = self.open.get_mut(path, cx).zip(place) else {
            return;
        };
        let cursor = open.caret_position_at(clamp_to(at, place), place, cx.now, &cx.views());
        if let Some(seconds) = pull {
            open.autoscroll(at, seconds, place, &cx.views(), cx.now);
        }
        let select = true;
        self.run(
            path,
            Command::SetCaret { cursor, select },
            ScrollMode::Stay,
            cx,
        );
    }

    /// Ползунок тянут к точке `at`; `None` - отпущен.
    pub(super) fn drag_thumb(&mut self, path: &PathBuf, at: Option<Point>, cx: &mut Cx<Self>) {
        let place = Self::place(path, cx);
        let Some(open) = self.open.get_mut(path, cx) else {
            return;
        };
        let Some((at, place)) = at.zip(place) else {
            return open.release_bar();
        };
        let bar = open.scrollbar(place, &cx.views());
        open.drag_bar(at.y - place.y, bar, cx.now);
    }

    /// Размер кода - на `step` пунктов.
    pub(super) fn zoom(step: Option<i32>, cx: &mut Cx<Self>) {
        if step.is_some() {
            cx.send(ConfigMsg::CodeSize { step });
        }
    }
}

/// Стоит ли текст в предпросмотре: полосы у него там нет.
fn is_in_preview(seen: &ViewReader, path: &Path) -> bool {
    let place = seen.place(&text_area(path.to_owned()));

    place.is_some_and(|(_, place)| place.on_top)
}
