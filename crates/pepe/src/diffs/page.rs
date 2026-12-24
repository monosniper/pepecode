//! Вкладка "Сравнение" на экране: рисование, указатель и клавиши.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Command, diff::line_totals};
use pepe_lib::{
    editor::{list::scroll_lines, scroll::WheelInput},
    keymap::Gesture,
};
use pepe_ui::{
    draw::{
        DrawList, Face, Icon, PixelRect, UiStyle,
        parts::{
            DiffHeader, DiffHeaderLayout, DiffHeaderSpot, DiffSide, DiffSpot, DiffTabSpot,
            DiffView, Notice, Painter,
        },
    },
    text::{UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Diffs,
    comparison::{Comparison, Content},
    msg::ComparedSource,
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
    widget::{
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
struct Parts {
    header: DiffHeaderLayout,
    page: PixelRect,
    body: PixelRect,
}

/// Подписи шапки.
struct HeaderText {
    dir: String,
    name: String,
    lines: (usize, usize),
    position: String,
}

impl HeaderText {
    fn new(comparison: &Comparison) -> Self {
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
                count => format!("{} / {count}", comparison.current + 1),
            },
        }
    }

    fn view(&self, is_split: bool) -> DiffHeader<'_> {
        DiffHeader {
            dir: &self.dir,
            name: &self.name,
            lines: self.lines,
            position: &self.position,
            is_split: Some(is_split),
        }
    }
}

impl Comparison {
    fn view<'a>(
        &'a self,
        hovered: Option<DiffSpot>,
        now: Instant,
        tab_width: usize,
    ) -> Option<DiffView<'a>> {
        let texts = self.texts()?;
        let is_editable = self.source == ComparedSource::WorkingCopy;

        Some(DiffView {
            old: DiffSide {
                text: &texts.old,
                colors: texts.old_colors.as_deref(),
            },
            new: DiffSide {
                text: &texts.new,
                colors: texts.new_colors.as_deref(),
            },
            rows: &self.rows,
            edges: &self.edges,
            is_split: self.is_split,
            top: self.vertical.drawn(self.top, now),
            left: self.left,
            tab_width,
            revert_label: is_editable.then(|| t(UiText::RevertChange)),
            hovered,
        })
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
    fn parts(&self, path: &PathBuf, views: &ViewReader) -> Option<Parts> {
        let comparison = self.comparison.get(path)?;
        let place = views.place(&diff_area(path.clone()))?.1.rect;
        let page = page_rect(place, views);
        if page.width == 0 || page.height == 0 {
            return None;
        }
        let text = HeaderText::new(comparison);
        let header = with_measuring_pen(views.style(), views.fonts(), |pen| {
            DiffHeaderLayout::new(pen, &text.view(comparison.is_split), page.width as f32)
        });
        let body = PixelRect {
            top: page.top + header.height,
            height: page.height.saturating_sub(header.height),
            ..page
        };

        Some(Parts { header, page, body })
    }

    /// Высота места строк; ноль - вкладки не видно.
    pub(super) fn view_height(&self, views: &ViewReader) -> f64 {
        let path = self.open_comparison().map(|(path, _)| path.clone());
        let parts = path.and_then(|path| self.parts(&path, views));

        parts.map_or(0.0, |parts| parts.body.height as f64)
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
            Some(DiffTabSpot::Scrollbar) | None => (None, None),
        };
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        let text = HeaderText::new(comparison);
        painter.part(parts.page, |painter| {
            let header = text.view(comparison.is_split);
            let width = parts.page.width as f32;
            (parts.header).paint(painter, &header, (width, header_spot));
        });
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
            let Some(view) = comparison.view(body_spot, now, self.tab_width(views)) else {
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
        let point = (at.x - parts.body.left as f64, at.y - parts.body.top as f64);
        let size = (parts.body.width, parts.body.height);
        let scale = views.style().scale;
        let is_scrollable = comparison.max_top(size.1 as f64) > 0.0;
        if is_scrollable && point.0 >= scrollbar::left_edge(size.0, scale) as f64 {
            return on_spot(DiffTabSpot::Scrollbar);
        }
        let Some(view) = comparison.view(None, now, self.tab_width(views)) else {
            return HitInfo::default();
        };
        let spot = with_measuring_pen(views.style(), views.fonts(), |pen| {
            view.under(pen, point, size)
        });
        match spot {
            Some(spot @ DiffSpot::Change(_)) => HitInfo {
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
                ..
            } => {
                cx.focus(crate::panes::view::text_area(path.clone()));
                match spot {
                    DiffTabSpot::Header(DiffHeaderSpot::Previous) => self.step(-1, cx),
                    DiffTabSpot::Header(DiffHeaderSpot::Next) => self.step(1, cx),
                    DiffTabSpot::Header(DiffHeaderSpot::Unified) => self.set_split(false, cx),
                    DiffTabSpot::Header(DiffHeaderSpot::Split) => self.set_split(true, cx),
                    DiffTabSpot::Body(DiffSpot::Fold(line)) => self.expand(line, cx),
                    DiffTabSpot::Body(DiffSpot::Revert(change)) => self.revert(change, cx),
                    DiffTabSpot::Body(DiffSpot::Change(change)) => {
                        self.edit_comparison(cx, |comparison| comparison.current = change);
                    }
                    DiffTabSpot::Scrollbar => {
                        cx.capture_pointer(PointerCapture::Drag);
                        self.drag_bar(path, Some(at), cx);
                    }
                }
            }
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
            Input::Enter(HitSpot::Diff(DiffTabSpot::Scrollbar)) => self.hover_bar(true, cx),
            Input::Leave(HitSpot::Diff(DiffTabSpot::Scrollbar)) => self.hover_bar(false, cx),
            Input::Wheel { delta, phase, .. } => self.wheel(path, (delta, phase), cx),
            _ => {}
        }
    }

    fn page_action(&mut self, path: &PathBuf, action: KeyAction, cx: &mut Cx<Self>) {
        match action {
            KeyAction::CodeNextChange => self.step(1, cx),
            KeyAction::CodePrevChange => self.step(-1, cx),
            KeyAction::GitOpenFile => self.open_compared_file(cx),
            KeyAction::EditUndo => self.undo(Command::Undo, cx),
            KeyAction::EditRedo => self.undo(Command::Redo, cx),
            _ => {
                let line = cx.style().line() as f64;
                let page = (self.view_height(&cx.views()) / line).floor().max(1.0);
                if let Some(lines) = scroll_lines(Some(action), ARROW, page) {
                    self.scroll(path, WheelInput::Notch(lines * line), cx);
                }
            }
        }
    }

    fn drag_bar(&mut self, path: &PathBuf, at: Option<Point>, cx: &mut Cx<Self>) {
        let Some(parts) = self.parts(path, &cx.views()) else {
            return;
        };
        let (scale, now) = (cx.style().scale.ui, cx.now);
        self.edit_comparison(cx, |comparison| match at {
            Some(at) => {
                let geometry = comparison.scrollbar(parts.body, scale);
                let y = at.y - parts.body.top as f64;
                comparison.top += (comparison.vertical).drag_bar(y, geometry, comparison.top, now);
                comparison.follow_scroll(parts.body.height as f64);
            }
            None => comparison.vertical.release_bar(),
        });
    }

    fn hover_bar(&mut self, is_hovered: bool, cx: &mut Cx<Self>) {
        let now = cx.now;
        self.edit_comparison(cx, |comparison| {
            comparison.vertical.hover_bar(is_hovered, now);
        });
    }

    /// Прокручивает вниз на путь `wheel` в пикселях.
    fn scroll(&mut self, path: &PathBuf, wheel: WheelInput, cx: &mut Cx<Self>) {
        let Some(parts) = self.parts(path, &cx.views()) else {
            return;
        };
        let (view_height, now) = (parts.body.height as f64, cx.now);
        self.edit_comparison(cx, |comparison| {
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
        let (sideways, down) = wheel_by_axis(wheel, is_sideways, (cell, line));
        if let Some(WheelInput::Notch(cells) | WheelInput::Fingers(cells)) = sideways {
            let max_left = self.max_left(path, cx.now, &views);
            self.edit_comparison(cx, |comparison| {
                comparison.left = (comparison.left + cells * cell).clamp(0.0, max_left);
            });
        }
        if let Some(down) = down {
            self.scroll(path, down.times(line), cx);
        }
    }

    fn max_left(&self, path: &PathBuf, now: Instant, views: &ViewReader) -> f64 {
        let (Some(comparison), Some(parts)) = (self.comparison.get(path), self.parts(path, views))
        else {
            return 0.0;
        };
        let view = comparison.view(None, now, self.tab_width(views));

        view.map_or(0.0, |view| {
            with_measuring_pen(views.style(), views.fonts(), |pen| {
                view.max_left(pen, parts.body.width as f32, comparison.longest_line())
            })
        })
    }
}
