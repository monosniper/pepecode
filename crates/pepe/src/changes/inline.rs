//! Файл запроса на слияние: сравнение с веткой, в которую он идёт, прямо в тексте. Над текстом -
//! шапка с путём и переходом по изменениям, неизменённое свёрнуто.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{
    Gap, Snapshot,
    diff::{ExpandedLines, LineChange, line_totals, old_line, unchanged_folds},
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        code::inline_diff::InlineDiff,
        parts::{DiffHeader, DiffHeaderLayout, DiffHeaderSpot, DiffTabSpot, Painter},
    },
    syntax::FileHighlight,
    text::{UiText, t},
};

use super::{
    Changes,
    msg::ChangesMsg,
    view::{InlineHeader, header_height},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, Reply, TrackingReader, ViewReader,
        input::{CursorIcon, HitInfo, HitSpot, KeyAction, TooltipContent, TooltipText},
        view::{Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceView, Point, Rect},
        work::RequestSlot,
    },
    highlighting::{
        Highlighting,
        msg::{FileColorsRequest, FileLineColors},
    },
    panes::view::{pane_rect, text_area},
    texts::{
        msg::{JumpCause, TextsMsg},
        view::{Caret, Text},
    },
    vcs::{
        msg::VcsMsg,
        view::{ComparedCommit, OpenedRequest},
    },
    widget::with_measuring_pen,
};

/// Сколько строк видно вокруг изменения.
const CONTEXT: usize = 3;
const OLD_COLORS: &str = "request colors";

/// Сравнение, показанное в тексте файла.
pub(super) struct Inline {
    pub(super) diff: Arc<InlineDiff>,
    /// Развёрнутые строки без изменений.
    expanded_lines: ExpandedLines,
}

impl Inline {
    /// Ряды для удалённых строк и подписей свёрнутого.
    pub(super) fn gaps(&self) -> Vec<Gap> {
        let removed_gaps = self.diff.changes.iter().map(|change| Gap {
            next_line: change.new.start,
            rows: change.old.len(),
        });
        let folds = self.diff.folds.iter().map(|(_, last)| Gap {
            next_line: last + 1,
            rows: 1,
        });

        removed_gaps.chain(folds).collect()
    }
}

/// Номера в прежнем тексте у строк, свёрнутых под строкой `head` по `last`.
fn hidden_old_lines(changes: &[LineChange], (head, last): (usize, usize)) -> Range<usize> {
    let first = old_line(changes, head + 1).unwrap_or(0);

    first..first + (last - head)
}

/// Шапка над текстом файла запроса.
pub(super) struct Header;

fn header_area(path: PathBuf) -> AreaKey {
    AreaKey {
        component: ComponentId::Changes,
        area: AreaId::DiffHeader(path),
    }
}

impl ComputeView<InlineHeader> for Header {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) {}
}

impl ComputeView<Area> for Header {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for Header {
    /// Во всю ширину панели, над текстом и колонкой авторов.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let pane = pane_rect(path, views);
        let text = (views.place(&text_area(path.clone()))).map(|(_, place)| place.rect);
        let (Some(pane), Some(text)) = (pane, text.filter(|rect| !rect.is_empty())) else {
            return PlaceView::default();
        };
        let height = header_height(views.style()) as f64;

        Rect::new(pane.left as f64, text.y - height, pane.width as f64, height).into()
    }
}

/// Подписи шапки.
struct HeaderText {
    dir: String,
    name: String,
    lines: (usize, usize),
    position: String,
}

impl HeaderText {
    fn header(&self) -> DiffHeader<'_> {
        DiffHeader {
            dir: &self.dir,
            name: &self.name,
            lines: self.lines,
            position: &self.position,
            is_split: None,
            note: "",
            button: None,
        }
    }
}

impl Changes {
    /// Изменения текста запроса сменились: составляет то, что в нём вставлено и свёрнуто.
    pub(super) fn sync_inline(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        // До сравнения: авторы строк другого прежнего текста в него не попадут.
        self.ask_old_blames(path, cx);
        let is_review = (cx.read::<ComparedCommit>(&())).is_some_and(|it| it.is_review);
        let text = cx.read::<Text>(path);
        let known_text = self
            .texts
            .get(path)
            .filter(|it| is_review && !it.changes.is_empty());
        let Some((known_text, text)) = known_text.zip(text) else {
            self.headers.remove(path, cx);
            if self.texts.get(path).is_some_and(|it| it.inline.is_some())
                && let Some(known_text) = self.texts.get_mut(path, cx)
            {
                known_text.inline = None;
            }
            return;
        };
        let Some(old) = known_text.compared_old.clone() else {
            return;
        };
        let line_count = text.snapshot.line_count();
        let changes = Arc::clone(&known_text.changes);
        let is_new = known_text.inline.is_none();
        let caret = cx.read::<Caret>(path);
        let caret_line = caret.map_or(0, |caret| caret.position.line);
        let folds = unchanged_folds(&changes, line_count, CONTEXT);
        // Развёрнутое помнится строками прежнего текста: в другом под их номерами другие строки.
        let mut expanded_lines = (known_text.inline.as_ref())
            .filter(|inline| {
                is_same(&inline.diff.old, &old) || inline.diff.old.text() == old.text()
            })
            .map_or_else(ExpandedLines::default, |inline| {
                inline.expanded_lines.clone()
            });
        let hides_caret = |(head, last): &(usize, usize)| (head + 1..=*last).contains(&caret_line);
        if is_new {
            // Файл открыли на этом месте: оно остаётся видно.
            if let Some(around) = folds.iter().find(|fold| hides_caret(fold)) {
                expanded_lines.insert(hidden_old_lines(&changes, *around));
            }
        }
        // Свёртка над курсором увела бы его со строки, где только что была правка.
        let is_shown = |fold: &(usize, usize)| {
            !hides_caret(fold) && !expanded_lines.overlaps(&hidden_old_lines(&changes, *fold))
        };
        let folds = folds.into_iter().filter(is_shown).collect();
        let old_colors = (known_text.inline.as_ref())
            .and_then(|inline| inline.diff.old_colors.clone())
            .filter(|_| {
                known_text
                    .inline
                    .as_ref()
                    .is_some_and(|it| is_same(&it.diff.old, &old))
            });
        let needs_colors = is_new || old_colors.is_none();
        let diff = Arc::new(InlineDiff {
            old: old.clone(),
            old_colors,
            old_blames: known_text.old_blames.blames().cloned(),
            changes,
            folds,
        });
        if (known_text.inline.as_ref()).is_none_or(|inline| inline.diff != diff)
            && let Some(known_text) = self.texts.get_mut(path, cx)
        {
            known_text.inline = Some(Inline {
                diff,
                expanded_lines,
            });
        }
        if self.headers.get(path).is_none() {
            self.headers.insert(path.clone(), Header, cx);
        }
        if needs_colors {
            let request = FileColorsRequest {
                path: path.clone(),
                from_tabs: false,
                text: Some(old),
            };
            let page = path.clone();
            cx.ask::<Highlighting>(
                request,
                RequestSlot::for_file(OLD_COLORS, path),
                move |reply| ChangesMsg::RequestColors(page.clone(), reply),
            );
        }
    }

    pub(super) fn request_colors_received(
        &mut self,
        path: &PathBuf,
        reply: Reply<FileLineColors>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(Some(colors)) = reply else {
            return;
        };
        self.edit_inline(path, cx, |inline| {
            inline.diff = Arc::new(InlineDiff {
                old_colors: Some(colors as Arc<FileHighlight>),
                ..(*inline.diff).clone()
            });
        });
    }

    fn edit_inline(&mut self, path: &PathBuf, cx: &mut Cx<Self>, edit: impl FnOnce(&mut Inline)) {
        if self.texts.get(path).is_some_and(|it| it.inline.is_some())
            && let Some(inline) =
                (self.texts.get_mut(path, cx)).and_then(|known_text| known_text.inline.as_mut())
        {
            edit(inline);
        }
    }

    /// Текст развернул строки без изменений под строкой `head`.
    pub(super) fn handle_unfold(&mut self, path: &PathBuf, head: usize, cx: &mut Cx<Self>) {
        self.edit_inline(path, cx, |inline| {
            let (unfolded, folds): (Vec<_>, Vec<_>) =
                (inline.diff.folds.iter()).partition(|fold| fold.0 == head);
            for fold in unfolded {
                let lines = hidden_old_lines(&inline.diff.changes, fold);
                inline.expanded_lines.insert(lines);
            }
            inline.diff = Arc::new(InlineDiff {
                folds,
                ..(*inline.diff).clone()
            });
        });
    }

    /// F7 и Shift+F7 в файле запроса: к следующему (`step` 1) или прошлому (-1) изменению, а с
    /// крайнего - к соседнему файлу.
    pub(super) fn jump_in_request(&mut self, path: PathBuf, step: isize, cx: &mut Cx<Self>) {
        let changes = self.texts.get(&path).map(|it| Arc::clone(&it.changes));
        let changes = changes.unwrap_or_default();
        let line = (cx.read::<Caret>(&path)).map_or(0, |caret| caret.position.line);
        let target = match step > 0 {
            true => changes.iter().find(|change| change.line() > line),
            false => changes
                .iter()
                .rev()
                .find(|change| change.new.end.max(change.line() + 1) <= line),
        };
        let is_only_file = (cx.read::<OpenedRequest>(&())).is_some_and(|it| it.files.len() < 2);
        let edge = if step > 0 {
            changes.first()
        } else {
            changes.last()
        };
        match target.or(edge.filter(|_| is_only_file)) {
            Some(change) => {
                let at = (change.line(), 0).into();
                let cause = JumpCause::Jump;
                cx.send(TextsMsg::MoveCaret { path, at, cause });
            }
            None => {
                self.arriving_step = Some(step);
                self.arrived_from = Some(path.clone());
                cx.send(VcsMsg::NeighbourFile(path, step));
            }
        }
    }

    /// Пришли по F7 из соседнего файла: курсор встаёт на первое изменение показанного файла, а при
    /// шаге назад - на последнее.
    pub(super) fn finish_jump(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown_path(cx) else {
            return;
        };
        let known_text = self
            .texts
            .get(&path)
            .filter(|it| !it.is_first && it.inline.is_some());
        let Some((step, known_text)) = self.arriving_step.zip(known_text) else {
            return;
        };
        if self.arrived_from.as_ref() == Some(&path) {
            return;
        }
        let change = match step > 0 {
            true => known_text.changes.first(),
            false => known_text.changes.last(),
        };
        if let Some(change) = change {
            let at = (change.line(), 0).into();
            let cause = JumpCause::NoHistory;
            cx.send(TextsMsg::MoveCaret { path, at, cause });
        }
        (self.arriving_step, self.arrived_from) = (None, None);
    }

    fn header_text(&self, path: &PathBuf, views: &ViewReader) -> Option<HeaderText> {
        let changes = &self.texts.get(path)?.changes;
        let worktree = &views.read::<OpenedRequest>(&())?.worktree;
        let name = path
            .strip_prefix(worktree)
            .unwrap_or(path)
            .to_string_lossy();
        let (dir, name) = name.rsplit_once('/').unwrap_or(("", &name));
        let line = views
            .read::<Caret>(path)
            .map_or(0, |caret| caret.position.line);
        let index = changes
            .iter()
            .rposition(|change| change.line() <= line)
            .unwrap_or(0);

        Some(HeaderText {
            dir: match dir {
                "" => String::new(),
                dir => format!("{dir}/"),
            },
            name: name.to_owned(),
            lines: line_totals(changes),
            position: format!("{} / {}", index + 1, changes.len()),
        })
    }

    pub(super) fn header_hit_test(
        &self,
        path: &PathBuf,
        at: Point,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let rect = views.place(&header_area(path.clone()))?.1.rect;
        let text = self.header_text(path, views)?;
        let layout = with_measuring_pen(views.style(), views.fonts(), |pen| {
            DiffHeaderLayout::new(pen, &text.header(), rect.width as f32)
        });
        let Some((spot, button)) = layout.under((at.x - rect.x, at.y - rect.y)) else {
            return Some(HitInfo::default());
        };
        let (name, action) = match spot {
            DiffHeaderSpot::Previous => (UiText::PreviousChange, KeyAction::CodePrevChange),
            _ => (UiText::NextChange, KeyAction::CodeNextChange),
        };

        Some(HitInfo {
            spot: HitSpot::Diff(DiffTabSpot::Header(spot)),
            cursor_icon: CursorIcon::Pointer,
            tooltip: Some(TooltipContent {
                text: TooltipText::Button {
                    name: t(name),
                    action: Some(action),
                },
                anchor: Rect::new(
                    rect.x + f64::from(button.left),
                    rect.y + f64::from(button.top),
                    button.width.into(),
                    button.height as f64,
                ),
            }),
            ..HitInfo::default()
        })
    }

    pub(super) fn header_press(&mut self, path: &Path, spot: DiffHeaderSpot, cx: &mut Cx<Self>) {
        let step = if spot == DiffHeaderSpot::Previous {
            -1
        } else {
            1
        };
        cx.focus(text_area(path.to_owned()));
        self.jump_in_request(path.to_owned(), step, cx);
    }

    pub(super) fn header_paint(
        &self,
        (path, rect): (&PathBuf, Rect),
        _: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(text) = self.header_text(path, views) else {
            return;
        };
        let hovered = match views.hovered_spot(&header_area(path.clone())) {
            Some(HitSpot::Diff(DiffTabSpot::Header(spot))) => Some(spot),
            _ => None,
        };
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        let width = rect.width as f32;
        painter.part(rect.area(), |painter| {
            let layout = DiffHeaderLayout::new(painter, &text.header(), width);
            layout.paint(painter, &text.header(), (width, hovered));
        });
    }
}

fn is_same(one: &Snapshot, other: &Snapshot) -> bool {
    one.revision() == other.revision()
}
