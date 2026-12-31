//! Окошко изменения: прежние строки, переход к соседним изменениям и откат. Клавиши остаются у
//! текста, окошку достаётся только Esc.

use std::{path::PathBuf, sync::Arc, time::Instant};

use pepe_lib::vcs::path::RepoPath;

use pepe_core::{
    Command, Snapshot,
    diff::{self, ChangeKind, LineChange, Lines},
};
use pepe_ui::{
    draw::{
        DrawList, LineColors, UiStyle,
        parts::{ChangeCard, ChangeCardLayout, ChangeCardSpot, OldLine, Painter},
    },
    git_status::GitStatus,
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Changes,
    msg::{ChangesMsg, OldText},
};
use crate::{
    diffs::msg::{CompareRequest, ComparedFile, ComparedSource, DiffsMsg, StartAt},
    exec::{
        ComponentId, ComputeView, Cx, Reply, TrackingReader, ViewReader,
        input::{
            Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, TooltipContent,
            TooltipText,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, MoveAnimationXY, Place,
            PlaceView, Point, Rect,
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
    vcs::view::ComparedCommit,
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

/// Под изменением длиннее окошко оказалось бы за краем экрана, поэтому оно стоит над ним.
const MAX_LINES_ABOVE: usize = 10;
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

/// Окошко в окне: раскладка от угла области текста, сама область и плавная прокрутка вместе с
/// текстом.
struct PlacedCard {
    layout: ChangeCardLayout,
    text_rect: Rect,
    animation: MoveAnimationXY,
}

impl ShownChange {
    /// Строка, перед которой раздвинут текст.
    fn next_line(&self) -> usize {
        match self.change.new.len() > MAX_LINES_ABOVE {
            true => self.change.new.start,
            false => self.change.new.end,
        }
    }

    fn title(&self) -> String {
        Phrase::ChangeNumber {
            number: self.number + 1,
            count: self.count,
        }
        .to_string()
    }

    fn note(&self) -> String {
        Phrase::ChangeExtent {
            first: self.change.new.start + 1,
            last: self.change.new.end,
            old: self.change.old.len(),
            new: self.change.new.len(),
        }
        .to_string()
    }

    fn card<'a>(&'a self, (title, note): (&'a str, &'a str)) -> ChangeCard<'a> {
        ChangeCard {
            title,
            note,
            lines: &self.lines,
            first_line: self.change.old.start + 1,
            tab_width: self.tab_width,
            revert_label: t(UiText::RevertChange),
            compare_label: t(UiText::ComparisonTab),
        }
    }

    fn rows(&self, layout: &ChangeCardLayout) -> Rows<'static> {
        Rows::Even {
            count: self.lines.len(),
            page: layout.page,
        }
    }

    /// Где стоит окошко; `None` - промежутка под него не видно.
    fn place_card(&self, views: &mut TrackingReader) -> Option<PlacedCard> {
        let text_rect = views.place(&text_area(self.path.clone()))?.1.rect;
        let viewport = views.read::<Viewport>(&self.path)?;
        let (gutter, line_height) = (viewport.grid.gutter, viewport.grid.line as f64);
        let text = views.read::<Text>(&self.path)?;
        let rows = ChangeCardLayout::rows(views.style(), self.lines.len()) as f64;
        let next_line = self.next_line();
        // Промежуток виден между строками: место берётся у той из них, что на экране.
        let previous_line_end = next_line.checked_sub(1).map(|line| {
            let column = text.snapshot.line(line).chars().count();

            ((line, column), 0.0)
        });
        let next_line_start = ((next_line, 0), -(rows + 1.0) * line_height);
        let (top, animation) =
            (previous_line_end.into_iter().chain([next_line_start])).find_map(|(at, shift)| {
                match text_position(&self.path, at, views)? {
                    PositionOnScreen::Visible(point, animation) => {
                        Some((point.y + shift, animation))
                    }
                    PositionOnScreen::OutOfView(_) => None,
                }
            })?;
        let (title, note) = (self.title(), self.note());
        let layout = with_measuring_pen(views.style(), views.fonts(), |pen| {
            let size = (text_rect.width as f32, gutter);
            let top = (top - text_rect.y).round() as i32;

            ChangeCardLayout::new(pen, &self.card((&title, &note)), size, top)
        });

        Some(PlacedCard {
            layout,
            text_rect,
            animation,
        })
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
    /// Видимая часть окошка.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let Some(placed_card) = self.place_card(views) else {
            return PlaceView::default();
        };
        let (text_rect, rect) = (placed_card.text_rect, placed_card.layout.rect);
        let top = f64::from(rect.top).max(0.0);
        let bottom = (f64::from(rect.top) + rect.height as f64).min(text_rect.height);
        let visible_rect = Rect::new(
            text_rect.x + f64::from(rect.left),
            text_rect.y + top,
            rect.width.into(),
            (bottom - top).max(0.0),
        );

        PlaceView {
            animation: placed_card.animation,
            ..visible_rect.into()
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
        self.close_card(cx);
        self.card.insert((), card, cx);
        self.sync_gap(cx);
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
        if let Some(card) = self.card.remove(&(), cx)
            && let Some(changes) = self.texts.get_mut(&card.path, cx)
        {
            changes.card = None;
        }
    }

    /// Раздвигает текст там, где стоит окошко.
    fn sync_gap(&mut self, cx: &mut Cx<Self>) {
        let Some(card) = self.card.get(&()) else {
            return;
        };
        let gap = Some((card.next_line(), card.lines.len()));
        if self.texts.get(&card.path).is_some_and(|it| it.card != gap)
            && let Some(changes) = self.texts.get_mut(&card.path, cx)
        {
            changes.card = gap;
        }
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
        self.sync_gap(cx);
    }

    /// Окошко закрывается вместе с показом своего текста.
    pub(super) fn sync_card_with_panes(&mut self, cx: &mut Cx<Self>) {
        let is_shown = |path: &PathBuf| {
            (cx.read::<ShownFiles>(&()))
                .is_some_and(|shown_files| shown_files.paths().any(|it| it == path))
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

    /// Открывает файл во вкладке "Сравнение" на изменении из окошка.
    fn compare_change(&mut self, cx: &mut Cx<Self>) {
        let Some(card) = self.card.get(&()) else {
            return;
        };
        let toplevel = cx.read::<ComparedCommit>(&()).map(|it| &it.toplevel);
        let name = toplevel.and_then(|toplevel| RepoPath::of(toplevel, &card.path));
        let Some(name) = name else {
            return;
        };
        let files = self.files.get(&()).map(|files| Arc::clone(&files.0));
        let known_file =
            files.and_then(|files| files.iter().find(|file| file.path == name).cloned());
        let file = known_file.unwrap_or(ComparedFile {
            path: name,
            original: None,
            status: GitStatus::Modified,
        });
        cx.send(DiffsMsg::Compare(CompareRequest {
            source: ComparedSource::WorkingCopy,
            file: Some(file),
            start_at: StartAt::Change(card.number),
            keeps_focus: false,
        }));
        self.close_card(cx);
    }

    fn placed_card(&self, views: &ViewReader) -> Option<PlacedCard> {
        self.card.get(&())?.place_card(&mut views.as_tracking())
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
                ChangeCardSpot::Compare => self.compare_change(cx),
                ChangeCardSpot::Close => self.close_card(cx),
            },
            Input::Wheel { delta, phase, .. } => self.scroll_card((delta, phase), cx),
            _ => {}
        }
    }

    fn scroll_card(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let placed_card = self.placed_card(&cx.views());
        let rows = (self.card.get(&()).zip(placed_card)).map(|(card, it)| card.rows(&it.layout));
        let (line, now) = (cx.style().line() as f64, cx.now);
        if let Some(rows) = rows
            && let Some(card) = self.card.get_mut(&(), cx)
        {
            card.scroll.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn card_hit_test(&self, at: Point, views: &ViewReader) -> HitInfo {
        let Some(PlacedCard {
            layout, text_rect, ..
        }) = self.placed_card(views)
        else {
            return HitInfo::default();
        };
        let corner = (
            text_rect.x + f64::from(layout.rect.left),
            text_rect.y + f64::from(layout.rect.top),
        );
        let Some(spot) = layout.under((at.x - corner.0, at.y - corner.1)) else {
            return HitInfo::default();
        };
        let button = layout.button_rect(spot);
        let anchor = Rect::new(
            corner.0 + f64::from(button.left),
            corner.1 + f64::from(button.top),
            button.width.into(),
            button.height as f64,
        );
        let button = match spot {
            ChangeCardSpot::Previous => (UiText::PreviousChange, KeyAction::CodePrevChange),
            ChangeCardSpot::Next => (UiText::NextChange, KeyAction::CodeNextChange),
            ChangeCardSpot::Close => (UiText::CloseChange, KeyAction::CommonCancel),
            ChangeCardSpot::Revert | ChangeCardSpot::Compare => {
                return HitInfo {
                    spot: HitSpot::ChangeCard(spot),
                    cursor_icon: CursorIcon::Pointer,
                    ..HitInfo::default()
                };
            }
        };

        HitInfo {
            spot: HitSpot::ChangeCard(spot),
            cursor_icon: CursorIcon::Pointer,
            tooltip: Some(TooltipContent {
                text: TooltipText::Button {
                    name: t(button.0),
                    action: Some(button.1),
                },
                anchor,
            }),
            ..HitInfo::default()
        }
    }

    /// Рисует окошко внутри области его текста: за её край оно не выходит.
    pub(super) fn card_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let hovered = match views.hovered_spot(&CARD) {
            Some(HitSpot::ChangeCard(spot)) => Some(spot),
            _ => None,
        };
        let Some((card, placed_card)) = self.card.get(&()).zip(self.placed_card(views)) else {
            return;
        };
        let mut layout = placed_card.layout;
        let shift = (placed_card.animation.y).map_or(0.0, |animation| animation.offset(now));
        layout.rect.top += shift.round() as i32;
        let (title, note) = (card.title(), card.note());
        let top = card.scroll.drawn_top(now);
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        painter.viewport(placed_card.text_rect.area(), |painter| {
            (card.card((&title, &note))).paint(painter, &layout, top, hovered);
        });
    }

    pub(super) fn card_animation_end(&self, now: Instant) -> Option<Instant> {
        self.card.get(&())?.scroll.animation_end(now)
    }
}
