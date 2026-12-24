//! Окошко изменения: прежние строки, переход к соседним изменениям и откат. Клавиши остаются у
//! текста, окошку достаётся только Esc.

use std::{path::PathBuf, sync::Arc, time::Instant};

use pepe_core::{
    Command, Snapshot,
    diff::{self, ChangeKind, LineChange, Lines},
};
use pepe_ui::{
    draw::{
        DrawList, LineColors, UiStyle,
        parts::{ChangeCard, ChangeCardLayout, ChangeCardSpot, OldLine, Painter},
    },
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Changes,
    msg::{ChangesMsg, OldText},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, Reply, TrackingReader, ViewReader,
        input::{
            Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, TooltipContent,
            TooltipText,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceView, Point, Rect,
        },
        work::RequestSlot,
    },
    highlighting::{
        Highlighting,
        msg::{FileColorsRequest, FileLineColors},
    },
    panes::view::{ShownFiles, text_area},
    texts::{
        msg::TextsMsg,
        view::{PositionOnScreen, Text, Viewport, text_position},
    },
    widget::{
        list::{ListScroll, Rows},
        with_measuring_pen,
    },
};

pub(super) const CARD: AreaKey = AreaKey {
    component: ComponentId::Changes,
    area: AreaId::ChangeCard,
};

const OLD_COLORS: RequestSlot = RequestSlot::new("old colors");

/// Промежуток между окошком и строками изменения и поле до края текста, при масштабе 1.
const GAP: f32 = 4.0;
const MARGIN: f32 = 16.0;
/// Длиннее строки в окошке не показываются.
const MAX_LINE_LEN: usize = 1000;
/// По словам сравниваются изменения не больше этого числа строк.
const MAX_WORD_LINES: usize = 200;

/// Открытое окошко.
pub(super) struct ShownChange {
    pub(super) path: PathBuf,
    /// Номер изменения в тексте и сколько их всего.
    pub(super) number: usize,
    count: usize,
    change: LineChange,
    lines: Vec<OldLine>,
    tab_width: usize,
    scroll: ListScroll,
}

/// Прежние строки изменения; у изменённых отмечены слова, которых в новых нет.
fn old_lines(change: &LineChange, old: &Snapshot, new: &Snapshot) -> Vec<OldLine> {
    let compares_words = change.kind() == ChangeKind::Modified
        && change.old.len() == change.new.len()
        && change.old.len() <= MAX_WORD_LINES;
    let lines = change.old.clone().enumerate().map(|(offset, line)| {
        let text = Lines::get(old, line);
        let words = match compares_words {
            true => diff::word_changes(&text, &Lines::get(new, change.new.start + offset)).0,
            false => Vec::new(),
        };

        OldLine {
            text: text.chars().take(MAX_LINE_LEN).collect(),
            colors: None,
            words,
        }
    });

    lines.collect()
}

impl ShownChange {
    fn title(&self) -> String {
        Phrase::ChangeNumber {
            number: self.number + 1,
            count: self.count,
        }
        .to_string()
    }

    fn card<'a>(&'a self, title: &'a str) -> ChangeCard<'a> {
        ChangeCard {
            title,
            lines: &self.lines,
            tab_width: self.tab_width,
            revert_label: t(UiText::RevertChange),
        }
    }

    /// Раскладка в области текста `text_rect`, у которой слева от строк колонки шириной `gutter`.
    fn layout(&self, painter: &Painter, text_rect: Rect, gutter: f32) -> ChangeCardLayout {
        let title = self.title();
        let max_width = text_rect.width as f32 - gutter - MARGIN * painter.style.scale.ui;

        ChangeCardLayout::new(
            painter,
            &self.card(&title),
            (max_width, text_rect.height as usize),
        )
    }

    fn rows(&self, layout: &ChangeCardLayout) -> Rows<'static> {
        Rows::Even {
            count: self.lines.len(),
            page: layout.page,
        }
    }
}

impl ComputeView<Area> for ShownChange {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Editor,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions: &[KeyAction::CommonCancel],
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: true,
                click_through: true,
            })
        }
    }
}

impl ComputeView<Place> for ShownChange {
    /// Окошко стоит под изменением, а если там тесно - над ним; его текст - ровно под нынешним.
    /// Пока изменения не видно, не видно и окошка.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let hidden = PlaceView::default();
        let Some((_, text_place)) = views.place(&text_area(self.path.clone())) else {
            return hidden;
        };
        let (Some(viewport), Some(text)) = (
            views.read::<Viewport>(&self.path),
            views.read::<Text>(&self.path),
        ) else {
            return hidden;
        };
        let (gutter, line_height) = (viewport.grid.gutter, viewport.grid.line as f64);
        let (Some(first_row), Some(last_row)) = (viewport.rows.first(), viewport.rows.last())
        else {
            return hidden;
        };
        let first_line = self.change.line();
        let last_line = self.change.new.end.saturating_sub(1).max(first_line);
        let last_line = last_line.min(text.snapshot.line_count() - 1);
        if last_line < first_row.line || first_line > last_row.line {
            return hidden;
        }
        let last_column = text.snapshot.line(last_line).chars().count();
        let position = |line, column, views: &mut TrackingReader| match text_position(
            &self.path,
            (line, column),
            views,
        )? {
            PositionOnScreen::Visible(point, animation) => Some((point.y, Some(animation))),
            PositionOnScreen::OutOfView(point) => Some((point.y, None)),
        };
        let (Some((bottom, bottom_animation)), Some((top, top_animation))) = (
            position(last_line, last_column, views),
            position(first_line, 0, views),
        ) else {
            return hidden;
        };
        let text_rect = text_place.rect;
        let (style, fonts) = (views.style(), views.fonts());
        let layout = with_measuring_pen(style, fonts, |pen| self.layout(pen, text_rect, gutter));
        let (gap, height) = (f64::from(GAP * style.scale.ui), layout.height as f64);
        let text_bottom = text_rect.y + text_rect.height;
        let (below, above) = (bottom + gap, top - line_height - gap - height);
        let y = if below + height <= text_bottom {
            below
        } else if above >= text_rect.y {
            above
        } else {
            (text_bottom - height).max(text_rect.y)
        };
        let left = gutter - ChangeCardLayout::text_left(style);
        let rect = Rect::new(
            text_rect.x + f64::from(left),
            y.round(),
            layout.width.into(),
            height,
        );

        PlaceView {
            animation: bottom_animation.or(top_animation).unwrap_or_default(),
            ..rect.into()
        }
    }
}

impl Changes {
    /// Открывает окошко изменения `index` текста `path`.
    pub(super) fn show_card(&mut self, path: PathBuf, index: usize, cx: &mut Cx<Self>) {
        let (Some(changes), Some(text)) = (self.texts.get(&path), cx.read::<Text>(&path)) else {
            return;
        };
        let Some(change) = changes.changes.get(index) else {
            return;
        };
        let old = match &changes.old {
            Some(OldText::Known(old)) => Some(old.clone()),
            _ => None,
        };
        let lines = (old.as_ref()).map(|old| old_lines(change, old, &text.snapshot));
        let card = ShownChange {
            number: index,
            count: changes.changes.len(),
            change: change.clone(),
            lines: lines.unwrap_or_default(),
            tab_width: text.indentation.tab_width,
            scroll: ListScroll::default(),
            path: path.clone(),
        };
        let has_lines = !card.lines.is_empty();
        self.card.insert((), card, cx);
        cx.cancel(OLD_COLORS);
        if let Some(old) = old.filter(|_| has_lines) {
            let request = FileColorsRequest {
                path,
                from_tabs: false,
                text: Some(old),
            };
            cx.ask::<Highlighting>(request, OLD_COLORS, ChangesMsg::OldColors);
        }
    }

    pub(super) fn old_colors_received(&mut self, reply: Reply<FileLineColors>, cx: &mut Cx<Self>) {
        let (Reply::Answered(Some(colors)), Some(card)) = (reply, self.card.get_mut(&(), cx))
        else {
            return;
        };
        for (line, old) in card.change.old.clone().zip(&mut card.lines) {
            old.colors = colors.get(line).map(|spans| LineColors {
                spans: Arc::clone(spans),
                base: 0,
            });
        }
    }

    pub(super) fn close_card(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(OLD_COLORS);
        self.card.remove(&(), cx);
    }

    /// Изменения текста `path` сменились: окошко остаётся у того же изменения, а если его больше
    /// нет, закрывается.
    pub(super) fn sync_card(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(card) = self.card.get(&()).filter(|card| card.path == *path) else {
            return;
        };
        let changes = self.texts.get(path).map(|it| Arc::clone(&it.changes));
        let changes = changes.unwrap_or_default();
        let Some(number) = changes.iter().position(|it| it.old == card.change.old) else {
            return self.close_card(cx);
        };
        let state = (number, changes.len(), &changes[number]);
        if state == (card.number, card.count, &card.change) {
            return;
        }
        if let Some(card) = self.card.get_mut(&(), cx) {
            (card.number, card.count) = (number, changes.len());
            card.change = changes[number].clone();
        }
    }

    /// Окошко закрывается вместе с показом своего текста.
    pub(super) fn sync_card_with_panes(&mut self, cx: &mut Cx<Self>) {
        let is_shown = |path: &PathBuf| {
            (cx.read::<ShownFiles>(&())).is_some_and(|shown| shown.paths().any(|it| it == path))
        };
        if (self.card.get(&())).is_some_and(|card| !is_shown(&card.path)) {
            self.close_card(cx);
        }
    }

    /// Возвращает изменению из окошка прежний вид: это обычная правка, её отменяет Ctrl+Z.
    fn revert_change(&mut self, cx: &mut Cx<Self>) {
        let Some(card) = self.card.get(&()) else {
            return;
        };
        let (Some(changes), Some(text)) = (self.texts.get(&card.path), cx.read::<Text>(&card.path))
        else {
            return;
        };
        let empty = pepe_core::Buffer::empty(&card.path).snapshot();
        let old = match &changes.old {
            Some(OldText::Known(old)) => old,
            _ => &empty,
        };
        let edit = diff::reverted(&card.change, old, &text.snapshot);
        cx.send(TextsMsg::Edit {
            path: card.path.clone(),
            revision: text.revision(),
            command: Command::Replace(vec![edit]),
            reveal: true,
        });
        self.close_card(cx);
    }

    /// Выполняет `run` с раскладкой открытого окошка и его местом.
    fn with_card<R>(
        &self,
        views: &ViewReader,
        run: impl FnOnce(&ShownChange, &ChangeCardLayout, Rect) -> R,
    ) -> Option<R> {
        let card = self.card.get(&())?;
        let (_, place) = views.place(&CARD)?;
        let (_, text_place) = views.place(&text_area(card.path.clone()))?;
        let gutter = views.read::<Viewport>(&card.path)?.grid.gutter;

        Some(with_measuring_pen(views.style(), views.fonts(), |pen| {
            let layout = card.layout(pen, text_place.rect, gutter);

            run(card, &layout, place.rect)
        }))
    }

    pub(super) fn card_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Close | Input::Action(KeyAction::CommonCancel, _) => self.close_card(cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::ChangeCard(spot),
                ..
            } => match spot {
                ChangeCardSpot::Previous => self.jump(-1, cx),
                ChangeCardSpot::Next => self.jump(1, cx),
                ChangeCardSpot::Revert => self.revert_change(cx),
            },
            Input::Wheel { delta, phase, .. } => self.scroll_card((delta, phase), cx),
            _ => {}
        }
    }

    fn scroll_card(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let rows = self.with_card(&cx.views(), |card, layout, _| card.rows(layout));
        let (line, now) = (cx.style().line() as f64, cx.now);
        if let Some(rows) = rows
            && let Some(card) = self.card.get_mut(&(), cx)
        {
            card.scroll.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn card_hit_test(&self, at: Point, views: &ViewReader) -> HitInfo {
        let found = self.with_card(views, |_, layout, rect| {
            let spot = layout.under((at.x - rect.x, at.y - rect.y))?;
            let button = layout.button_rect(spot);
            let anchor = Rect::new(
                rect.x + f64::from(button.left),
                rect.y + f64::from(button.top),
                button.width.into(),
                button.height as f64,
            );

            Some((spot, anchor))
        });
        let Some((spot, anchor)) = found.flatten() else {
            return HitInfo::default();
        };
        let button = match spot {
            ChangeCardSpot::Previous => Some((UiText::PreviousChange, KeyAction::CodePrevChange)),
            ChangeCardSpot::Next => Some((UiText::NextChange, KeyAction::CodeNextChange)),
            ChangeCardSpot::Revert => None,
        };

        HitInfo {
            spot: HitSpot::ChangeCard(spot),
            cursor_icon: CursorIcon::Pointer,
            tooltip: button.map(|(name, action)| TooltipContent {
                text: TooltipText::Button {
                    name: t(name),
                    action: Some(action),
                },
                anchor,
            }),
            ..HitInfo::default()
        }
    }

    pub(super) fn card_paint(
        &self,
        rect: Rect,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let hovered = match views.hovered_spot(&CARD) {
            Some(HitSpot::ChangeCard(spot)) => Some(spot),
            _ => None,
        };
        let place = pepe_ui::draw::Rect {
            left: rect.x as f32,
            top: rect.y as i32,
            width: rect.width as f32,
            height: rect.height as usize,
        };
        let fonts = views.fonts();
        self.with_card(views, |card, layout, _| {
            let (title, top) = (card.title(), card.scroll.drawn_top(now));
            let mut painter = Painter { out, style, fonts };
            (card.card(&title)).paint(&mut painter, layout, (place, top), hovered);
        });
    }

    pub(super) fn card_animation_end(&self, now: Instant) -> Option<Instant> {
        self.card.get(&())?.scroll.animation_end(now)
    }
}
