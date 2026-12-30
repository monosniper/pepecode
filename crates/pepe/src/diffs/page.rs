//! Вкладка "Сравнение" на экране: рисование, указатель и клавиши.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Command, diff::line_totals};
use pepe_lib::{
    editor::{list::scroll_lines, scroll::WheelInput},
    keymap::Gesture,
};
use pepe_ui::{
    blame::Blame,
    draw::{
        DrawList, Face, Icon, PixelRect, UiStyle,
        parts::{
            AuthorRow, DiffHeader, DiffHeaderLayout, DiffHeaderSpot, DiffSide, DiffSpot,
            DiffTabSpot, DiffView, HistoryLayout, HistorySpot, Notice, Painter, blame_time_range,
        },
    },
    text::{UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Diffs,
    comparison::{Comparison, Content},
    msg::Side,
    view::diff_area,
};
use crate::{
    exec::{
        Cx, ViewReader,
        input::{
            Button, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture, TooltipContent,
            TooltipText,
        },
        view::{Point, Rect},
    },
    panes::view::page_rect,
    texts::view::Text,
    vcs::view::{AuthorsColumn, blame_column_width},
    widget::{
        field::Field,
        scroll::{ScrollRange, ScrollbarGeometry, wheel_by_axis},
        scrollbar::{self, ScrollbarAxis},
        with_measuring_pen,
    },
};

pub(super) const ACTIONS: &[KeyAction] = &[
    KeyAction::CodeNextChange,
    KeyAction::CodePrevChange,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::EditUndo,
    KeyAction::EditRedo,
    KeyAction::GitOpenFile,
];

/// Сколько строк проходит стрелка.
const ARROW: f64 = 1.0;

/// Место шапки и место строк под ней.
pub(super) struct Parts {
    /// Список коммитов и его место.
    pub(super) history: Option<(HistoryLayout, PixelRect)>,
    header: DiffHeaderLayout,
    page: PixelRect,
    /// Колонка авторов слева от строк; без неё ширина нулевая.
    authors: PixelRect,
    body: PixelRect,
}

/// Подписи шапки.
struct HeaderText {
    dir: String,
    name: String,
    lines: (usize, usize),
    position: String,
    /// Сообщение коммита.
    note: String,
    is_of_commit: bool,
}

impl HeaderText {
    fn new(comparison: &Comparison) -> Self {
        if let Some(history) = &comparison.history {
            let commit = history.selected().map(|it| &it.commit);

            return HeaderText {
                dir: String::new(),
                name: commit.map_or_else(String::new, |it| it.short_hash.clone()),
                lines: (0, 0),
                position: String::new(),
                note: commit.map_or_else(String::new, |it| it.subject.clone()),
                is_of_commit: commit.is_some(),
            };
        }
        let path = &comparison.file.path;
        let (dir, name) = path
            .rsplit_once('/')
            .map_or(("", &**path), |(dir, name)| (dir, name));
        let count = comparison.change_count();

        HeaderText {
            dir: if dir.is_empty() {
                String::new()
            } else {
                format!("{dir}/")
            },
            name: name.to_owned(),
            lines: (comparison.texts()).map_or((0, 0), |texts| line_totals(&texts.changes)),
            position: match count {
                0 => String::new(),
                count => format!("{} / {count}", comparison.current_index() + 1),
            },
            note: String::new(),
            is_of_commit: false,
        }
    }

    fn view(&self, comparison: &Comparison) -> DiffHeader<'_> {
        DiffHeader {
            note: &self.note,
            button: self.is_of_commit.then(|| t(UiText::OpenCommit)),
            dir: &self.dir,
            name: &self.name,
            lines: self.lines,
            position: &self.position,
            is_split: (comparison.history.is_none()).then_some(comparison.is_split),
        }
    }
}

impl Comparison {
    fn view<'a>(
        &'a self,
        (hovered, removed_note): (Option<DiffSpot>, Option<&'a str>),
        now: Instant,
        tab_width: usize,
    ) -> Option<DiffView<'a>> {
        let texts = self.texts()?;
        let is_editable = self.source.is_working_copy();

        Some(DiffView {
            old: DiffSide {
                text: &texts.old,
                colors: texts.old_colors.as_deref(),
            },
            new: DiffSide {
                text: &texts.new,
                colors: texts.new_colors.as_deref(),
            },
            first_line: 0,
            rows: &self.rows,
            edges: &self.edges,
            is_split: self.is_split,
            top: self.vertical.drawn_position(self.top, now),
            left: self.left,
            tab_width,
            revert_label: is_editable.then(|| t(UiText::RevertChange)),
            hovered,
            removed_note,
        })
    }

    /// Автор удалённой строки `line`.
    fn old_blame(&self, line: usize) -> Option<&Blame> {
        self.blames[Side::Old as usize]
            .blames()?
            .get(line)?
            .as_deref()
    }

    /// Рисует колонку авторов в области `area`; под указателем - ряд `hovered_row`.
    fn paint_authors(
        &self,
        painter: &mut Painter,
        (area, hovered_row): (PixelRect, Option<usize>),
        now: Instant,
        tab_width: usize,
    ) {
        let view = self.view((None, None), now, tab_width);
        let rows = view.iter().flat_map(|view| view.visible(area.height));
        let rows = rows.filter_map(|(row, top)| {
            Some(AuthorRow {
                top,
                blame: self.blame(row)?,
                is_hovered: hovered_row == Some(row),
            })
        });
        let blames = self.blames.iter().filter_map(|it| it.blames());
        let time_range = blame_time_range(blames.map(|blames| &**blames));
        let line_height = painter.style.line();
        painter.viewport(area, |painter| {
            painter.authors(area, line_height, time_range, rows)
        });
    }

    /// Автор в точке `at` колонки `area`.
    fn author_hit(&self, area: PixelRect, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        let y = at.y - area.top as f64;
        // Ширина таба на высоту рядов не влияет.
        let view = self.view((None, None), now, pepe_core::TAB_WIDTH);
        let rows = view.iter().flat_map(|view| view.visible(area.height));
        let row = rows.take_while(|(_, top)| f64::from(*top) <= y).last();
        let Some(((row, top), blame)) = row.and_then(|row| Some((row, self.blame(row.0)?))) else {
            return HitInfo::default();
        };
        let line_height = views.style().line() as f64;
        if y >= f64::from(top) + line_height {
            return HitInfo::default();
        }

        HitInfo {
            spot: HitSpot::Diff(DiffTabSpot::Author(row)),
            cursor_icon: CursorIcon::Pointer,
            tooltip: Some(TooltipContent {
                text: TooltipText::Text(blame.note().into()),
                anchor: Rect::new(
                    area.left as f64,
                    area.top as f64 + f64::from(top),
                    area.width as f64,
                    line_height,
                ),
            }),
            ..HitInfo::default()
        }
    }

    fn scrollbar(&self, body: PixelRect, scale: f32) -> ScrollbarGeometry {
        ScrollbarGeometry {
            height: body.height,
            line: 1,
            scale,
            rows: self.max_top(body.height as f64) as usize + 1,
        }
    }
}

impl Diffs {
    pub(super) fn parts(&self, path: &PathBuf, views: &ViewReader) -> Option<Parts> {
        let comparison = self.comparison.get(path)?;
        let place = views.place(&diff_area(path.clone()))?.1.rect;
        let full_page = page_rect(place, views);
        let history = comparison.history.as_ref().map(|_| {
            with_measuring_pen(views.style(), views.fonts(), |pen| {
                HistoryLayout::new(pen, (full_page.width, full_page.height))
            })
        });
        let list_width = history.as_ref().map_or(0, |layout| layout.width);
        let page = PixelRect {
            left: full_page.left + list_width,
            width: full_page.width - list_width,
            ..full_page
        };
        let history = history.map(|layout| {
            let area = PixelRect {
                width: list_width,
                ..full_page
            };

            (layout, area)
        });
        if page.width == 0 || page.height == 0 {
            return None;
        }
        let text = HeaderText::new(comparison);
        let header = with_measuring_pen(views.style(), views.fonts(), |pen| {
            DiffHeaderLayout::new(pen, &text.view(comparison), page.width as f32)
        });
        let below_header = PixelRect {
            top: page.top + header.height,
            height: page.height.saturating_sub(header.height),
            ..page
        };
        // Рядом стоят две версии, и одна колонка авторов не сказала бы, о какой из них речь.
        let column = views.read::<AuthorsColumn>(&());
        let column = column.filter(|_| !comparison.is_split && comparison.history.is_none());
        let authors_width = column.map_or(0, |column| {
            blame_column_width(*column, views.style().scale.ui, page.width)
        });
        let authors = PixelRect {
            width: authors_width,
            ..below_header
        };
        let body = PixelRect {
            left: page.left + authors_width,
            width: page.width - authors_width,
            ..below_header
        };

        Some(Parts {
            history,
            header,
            page,
            authors,
            body,
        })
    }

    /// Высота места строк; ноль - вкладки не видно.
    pub(super) fn view_height(&self, page: &PathBuf, views: &ViewReader) -> f64 {
        (self.parts(page, views)).map_or(0.0, |parts| parts.body.height as f64)
    }

    /// Ширина таба сравниваемого файла.
    fn tab_width(&self, views: &ViewReader) -> usize {
        let path = self.compared_path(views);
        let text = path.and_then(|path| views.read::<Text>(&path));

        text.map_or(pepe_core::TAB_WIDTH, |text| text.indentation.tab_width)
    }

    pub(super) fn paint_page(
        &self,
        path: &PathBuf,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some((comparison, parts)) = self.comparison.get(path).zip(self.parts(path, views))
        else {
            return;
        };
        let hovered = match views.hovered_spot(&diff_area(path.clone())) {
            Some(HitSpot::Diff(spot)) => Some(spot),
            _ => None,
        };
        let (header_spot, body_spot) = match hovered {
            Some(DiffTabSpot::Header(spot)) => (Some(spot), None),
            Some(DiffTabSpot::Body(spot)) => (None, Some(spot)),
            Some(DiffTabSpot::Author(_) | DiffTabSpot::Scrollbar | DiffTabSpot::History(_))
            | None => (None, None),
        };
        let removed_note = match body_spot {
            Some(DiffSpot::Removed { line, .. }) => comparison.old_blame(line).map(|it| it.note()),
            _ => None,
        };
        let list_spot = match hovered {
            Some(DiffTabSpot::History(spot)) => Some(spot),
            _ => None,
        };
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        let text = HeaderText::new(comparison);
        if let Some((history, (layout, area))) = comparison.history.as_ref().zip(parts.history) {
            painter.part(area, |painter| {
                history.paint(painter, &layout, now, list_spot)
            });
        }
        painter.part(parts.page, |painter| {
            let header = text.view(comparison);
            let width = parts.page.width as f32;
            (parts.header).paint(painter, &header, (width, header_spot));
        });
        if parts.authors.width > 0 {
            let hovered_row = match hovered {
                Some(DiffTabSpot::Author(row)) => Some(row),
                _ => None,
            };
            let authors_place = (parts.authors, hovered_row);
            comparison.paint_authors(&mut painter, authors_place, now, self.tab_width(views));
        }
        let size = (parts.body.width, parts.body.height);
        painter.part(parts.body, |painter| {
            if let Content::Note(note) = &comparison.content {
                let background = style.theme.background;
                (painter.out).fill((0.0, size.0 as f32), 0, size.1, background);
                let notice = Notice {
                    icon: Icon::File,
                    is_error: false,
                    title: note.clone(),
                    detail: String::new(),
                };

                return painter.notice(size, &notice);
            }
            let Some(view) = comparison.view(
                (body_spot, removed_note.as_deref()),
                now,
                self.tab_width(views),
            ) else {
                let background = style.theme.background;

                return painter
                    .out
                    .fill((0.0, size.0 as f32), 0, size.1, background);
            };
            view.paint(painter, size);
            if view.rows.is_empty() || comparison.change_count() == 0 {
                let label = t(UiText::NothingToCompare);
                let left = (size.0 as f32 - painter.width(Face::Body, label)) / 2.0;
                let top = style.scale.centered(Face::Body, 0, size.1);
                painter.write(Face::Body, label, (left, top), style.theme.dim);
            }
            let thumb = comparison
                .scrollbar(parts.body, style.scale.ui)
                .thumb(view.top);
            let alpha = comparison.vertical.scrollbar_alpha(now);
            if let Some(thumb) = thumb.filter(|_| alpha > 0) {
                let axis = ScrollbarAxis::Vertical;
                scrollbar::paint(painter.out, style, axis, size, thumb, alpha);
            }
        });
    }

    pub(super) fn page_hit(
        &self,
        path: &PathBuf,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> HitInfo {
        let Some((comparison, parts)) = self.comparison.get(path).zip(self.parts(path, views))
        else {
            return HitInfo::default();
        };
        let on_spot = |spot| HitInfo {
            spot: HitSpot::Diff(spot),
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };
        if let Some((history, (layout, area))) = comparison.history.as_ref().zip(parts.history)
            && at.x < parts.page.left as f64
        {
            let point = (at.x - area.left as f64, at.y - area.top as f64);
            let spot = with_measuring_pen(views.style(), views.fonts(), |pen| {
                history.under(pen, &layout, (point, now))
            });

            return match spot {
                Some(spot @ HistorySpot::Field) => HitInfo {
                    cursor_icon: CursorIcon::Text,
                    ..on_spot(DiffTabSpot::History(spot))
                },
                Some(spot @ HistorySpot::Commit(row)) => HitInfo {
                    click_group: (1, row),
                    ..on_spot(DiffTabSpot::History(spot))
                },
                Some(spot) => on_spot(DiffTabSpot::History(spot)),
                None => HitInfo::default(),
            };
        }
        if at.y < parts.body.top as f64 {
            let point = (at.x - parts.page.left as f64, at.y - parts.page.top as f64);
            let Some((spot, rect)) = parts.header.under(point) else {
                return HitInfo::default();
            };
            let (name, action) = match spot {
                DiffHeaderSpot::Previous => {
                    (UiText::PreviousChange, Some(KeyAction::CodePrevChange))
                }
                DiffHeaderSpot::Next => (UiText::NextChange, Some(KeyAction::CodeNextChange)),
                DiffHeaderSpot::Unified => (UiText::UnifiedView, None),
                DiffHeaderSpot::Split => (UiText::SplitView, None),
                // На кнопке всё написано.
                DiffHeaderSpot::OpenCommit => return on_spot(DiffTabSpot::Header(spot)),
            };
            let anchor = Rect::new(
                parts.page.left as f64 + f64::from(rect.left),
                parts.page.top as f64 + f64::from(rect.top),
                rect.width.into(),
                rect.height as f64,
            );
            let text = TooltipText::Button {
                name: t(name),
                action,
            };

            return HitInfo {
                tooltip: Some(TooltipContent { text, anchor }),
                ..on_spot(DiffTabSpot::Header(spot))
            };
        }
        if at.x < parts.body.left as f64 {
            return comparison.author_hit(parts.authors, at, now, views);
        }
        let point = (at.x - parts.body.left as f64, at.y - parts.body.top as f64);
        let size = (parts.body.width, parts.body.height);
        let scale = views.style().scale;
        let is_scrollable = comparison.max_top(size.1 as f64) > 0.0;
        if is_scrollable && point.0 >= scrollbar::left_edge(size.0, scale) as f64 {
            return on_spot(DiffTabSpot::Scrollbar);
        }
        let Some(view) = comparison.view((None, None), now, self.tab_width(views)) else {
            return HitInfo::default();
        };
        let spot = with_measuring_pen(views.style(), views.fonts(), |pen| {
            view.under(pen, point, size)
        });
        match spot {
            Some(spot @ (DiffSpot::Change(_) | DiffSpot::Removed { .. })) => HitInfo {
                cursor_icon: CursorIcon::Default,
                ..on_spot(DiffTabSpot::Body(spot))
            },
            Some(spot) => on_spot(DiffTabSpot::Body(spot)),
            None => HitInfo::default(),
        }
    }

    pub(super) fn page_input(&mut self, path: &PathBuf, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.page_action(path, action, cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::Diff(spot),
                clicks,
            } => {
                cx.focus(crate::panes::view::text_area(path.clone()));
                match spot {
                    DiffTabSpot::Header(DiffHeaderSpot::Previous) => self.step(path, -1, cx),
                    DiffTabSpot::Header(DiffHeaderSpot::Next) => self.step(path, 1, cx),
                    DiffTabSpot::Header(DiffHeaderSpot::Unified) => self.set_split(path, false, cx),
                    DiffTabSpot::Header(DiffHeaderSpot::Split) => self.set_split(path, true, cx),
                    DiffTabSpot::Header(DiffHeaderSpot::OpenCommit) => self.open_commit(path, cx),
                    DiffTabSpot::History(spot) => self.history_press(path, (spot, at, clicks), cx),
                    DiffTabSpot::Body(DiffSpot::Fold(line)) => self.expand(path, line, cx),
                    DiffTabSpot::Body(DiffSpot::Revert(change)) => self.revert(change, cx),
                    DiffTabSpot::Author(row) => self.show_author_history(path, row, cx),
                    DiffTabSpot::Body(
                        DiffSpot::Change(change) | DiffSpot::Removed { change, .. },
                    ) => {
                        self.edit_comparison(path, cx, |comparison| comparison.current = change);
                    }
                    DiffTabSpot::Scrollbar => {
                        cx.capture_pointer(PointerCapture::Drag);
                        self.drag_bar(path, Some(at), cx);
                    }
                }
            }
            Input::Pointer {
                at,
                button: Button::Right,
                spot: HitSpot::Diff(DiffTabSpot::History(HistorySpot::Commit(row))),
                ..
            } => self.open_commit_menu(path, (row, at), cx),
            Input::Text(text) => self.edit_search(path, cx, |field, _| field.insert_typed(&text)),
            Input::Drag {
                at,
                spot: HitSpot::Diff(DiffTabSpot::History(HistorySpot::Field)),
                ..
            } => self.with_search_at(path, at, cx, Field::drag_selection),
            Input::Pointer { .. } => cx.focus(crate::panes::view::text_area(path.clone())),
            Input::Drag {
                at,
                spot: HitSpot::Diff(DiffTabSpot::Scrollbar),
                ..
            } => self.drag_bar(path, Some(at), cx),
            Input::Release {
                spot: HitSpot::Diff(DiffTabSpot::Scrollbar),
                ..
            } => self.drag_bar(path, None, cx),
            Input::Enter(HitSpot::Diff(DiffTabSpot::Scrollbar)) => self.hover_bar(path, true, cx),
            Input::Leave(HitSpot::Diff(DiffTabSpot::Scrollbar)) => self.hover_bar(path, false, cx),
            Input::Wheel {
                at, delta, phase, ..
            } => {
                let parts = self.parts(path, &cx.views());
                let is_over_list = parts.is_some_and(|parts| at.x < parts.page.left as f64);
                match is_over_list {
                    true => self.history_wheel(path, (delta, phase), cx),
                    false => self.wheel(path, (delta, phase), cx),
                }
            }
            _ => {}
        }
    }

    /// Показывает историю строки, автор которой подписан в ряду `row`.
    fn show_author_history(&mut self, path: &PathBuf, row: usize, cx: &mut Cx<Self>) {
        let place = (self.comparison.get(path)).and_then(|it| it.committed_place(row));
        if let Some((file, line)) = place {
            self.show_committed_line(file, line, cx);
        }
    }

    fn page_action(&mut self, path: &PathBuf, action: KeyAction, cx: &mut Cx<Self>) {
        let has_history = (self.comparison.get(path)).is_some_and(|it| it.history.is_some());
        let is_page = matches!(action, KeyAction::ListPageUp | KeyAction::ListPageDown);
        match action {
            KeyAction::CodeNextChange => self.step(path, 1, cx),
            KeyAction::CodePrevChange => self.step(path, -1, cx),
            _ if has_history && !is_page => self.history_action(path, action, cx),
            KeyAction::GitOpenFile => self.open_compared_file(cx),
            KeyAction::EditUndo => self.undo(Command::Undo, cx),
            KeyAction::EditRedo => self.undo(Command::Redo, cx),
            _ => {
                let line = cx.style().line() as f64;
                let page = (self.view_height(path, &cx.views()) / line)
                    .floor()
                    .max(1.0);
                if let Some(lines) = scroll_lines(Some(action), ARROW, page) {
                    self.scroll(path, WheelInput::Notch(lines * line), cx);
                }
            }
        }
    }

    fn drag_bar(&mut self, path: &PathBuf, at: Option<Point>, cx: &mut Cx<Self>) {
        let Some(at) = at else {
            // Полосу отпускают и тогда, когда страница уже не видна.
            return self.edit_comparison(path, cx, |comparison| comparison.vertical.release_bar());
        };
        let Some(parts) = self.parts(path, &cx.views()) else {
            return;
        };
        let (scale, now) = (cx.style().scale.ui, cx.now);
        self.edit_comparison(path, cx, |comparison| {
            let geometry = comparison.scrollbar(parts.body, scale);
            let y = at.y - parts.body.top as f64;
            comparison.top += (comparison.vertical).drag_bar(y, geometry, comparison.top, now);
            comparison.follow_scroll(parts.body.height as f64);
        });
    }

    fn hover_bar(&mut self, path: &PathBuf, is_hovered: bool, cx: &mut Cx<Self>) {
        let now = cx.now;
        self.edit_comparison(path, cx, |comparison| {
            comparison.vertical.hover_bar(is_hovered, now);
        });
    }

    /// Строки кончились выше нижнего края страницы, хотя их хватает на всю: последняя встаёт у
    /// этого края. Страница без места остаётся как была.
    pub(super) fn keep_filled(&mut self, page: &PathBuf, cx: &mut Cx<Self>) {
        let view_height = self.view_height(page, &cx.views());
        let is_past_end =
            |comparison: &Comparison| comparison.top > comparison.max_top(view_height);
        if view_height > 0.0 && self.comparison.get(page).is_some_and(is_past_end) {
            self.edit_comparison(page, cx, |comparison| {
                comparison.top = comparison.max_top(view_height);
            });
        }
    }

    /// Прокручивает вниз на путь `wheel` в пикселях.
    fn scroll(&mut self, path: &PathBuf, wheel: WheelInput, cx: &mut Cx<Self>) {
        let Some(parts) = self.parts(path, &cx.views()) else {
            return;
        };
        let (view_height, now) = (parts.body.height as f64, cx.now);
        self.edit_comparison(path, cx, |comparison| {
            let range = ScrollRange {
                position: comparison.top,
                max: comparison.max_top(view_height),
            };
            comparison.top += comparison.vertical.wheel(wheel, range, now);
            comparison.follow_scroll(view_height);
        });
    }

    fn wheel(&mut self, path: &PathBuf, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let views = cx.views();
        let (line, cell) = (
            views.style().line() as f64,
            f64::from(views.fonts().cell(views.style().scale)),
        );
        let is_sideways = views.are_modifiers_held(Gesture::Sideways.mods());
        let (horizontal_distance, vertical_distance) =
            wheel_by_axis(wheel, is_sideways, (cell, line));
        if let Some(WheelInput::Notch(cells) | WheelInput::Fingers(cells)) = horizontal_distance {
            let max_left = self.max_left(path, cx.now, &views);
            self.edit_comparison(path, cx, |comparison| {
                comparison.left = (comparison.left + cells * cell).clamp(0.0, max_left);
            });
        }
        if let Some(down) = vertical_distance {
            self.scroll(path, down.times(line), cx);
        }
    }

    pub(super) fn max_left(&self, path: &PathBuf, now: Instant, views: &ViewReader) -> f64 {
        let (Some(comparison), Some(parts)) = (self.comparison.get(path), self.parts(path, views))
        else {
            return 0.0;
        };
        let view = comparison.view((None, None), now, self.tab_width(views));

        let longest_line = comparison.longest_line(self.tab_width(views));

        view.map_or(0.0, |view| {
            with_measuring_pen(views.style(), views.fonts(), |pen| {
                view.max_left(pen, parts.body.width as f32, longest_line)
            })
        })
    }
}
