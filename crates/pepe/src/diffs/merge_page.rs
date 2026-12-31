//! Окно "Слияние" на экране: место, рисование, указатель и клавиши.

use std::{path::PathBuf, sync::Arc, time::Instant};

use pepe_lib::infra::util::shown_file_name;

use pepe_core::{
    ShownName,
    diff::{Lines, MergeKind},
    merge_result::{ConflictState, MergeSide},
};
use pepe_lib::{infra::util::name, vcs::repository::Operation};
use pepe_ui::{
    draw::{
        DrawList, LineColors, LineFill, TextDecorations, UiStyle,
        parts::{MergeLayout, MergeLine, MergeMark, MergeSpot, MergeTab, MergeView, Painter},
    },
    keys::Context,
    text::{Phrase, UiText, t},
};

use super::{
    Diffs,
    merge::{FileMerge, MergeBackdrop, MergeFile, MergeWindow, MergedText},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{
            Button, CursorIcon, HitInfo, HitSpot, Input, KeyAction, TooltipContent, TooltipText,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceView, Point, Rect,
            Stack, Window,
        },
    },
    panes::view::text_area,
    texts::{
        msg::TextsMsg,
        view::{Decorations, LineGaps, LineGapsView, Text, Viewport},
    },
    vcs::{msg::VcsMsg, view::abort_label},
    widget::with_measuring_pen,
};

pub(super) const MERGE: AreaKey = AreaKey {
    component: ComponentId::Diffs,
    area: AreaId::Merge,
};
pub(super) const MERGE_BACKDROP: AreaKey = AreaKey {
    component: ComponentId::Diffs,
    area: AreaId::Backdrop,
};

const ACTIONS: &[KeyAction] = &[
    KeyAction::CodeNextChange,
    KeyAction::CodePrevChange,
    KeyAction::CommonCancel,
];

impl ComputeView<Area> for MergeBackdrop {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Backdrop)
    }
}

/// Всё окно редактора.
fn whole_window(views: &mut TrackingReader) -> PlaceView {
    let window = views.read::<Window>(&());

    window.map_or(PlaceView::default(), |it| {
        Rect::new(0.0, 0.0, it.width, it.height).into()
    })
}

impl ComputeView<Place> for MergeBackdrop {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        whole_window(views)
    }
}

impl ComputeView<Area> for MergeWindow {
    /// Клавиши получает результат, а то, чего он не берёт, - окно.
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Comparison,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            focused_child: Some(text_area(self.files[self.shown_index].path.clone())),
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: false,
                above_backdrop: true,
            })
        }
    }
}

impl ComputeView<Place> for MergeWindow {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let window = whole_window(views).rect.area();
        let layout = with_measuring_pen(views.style(), views.fonts(), |pen| {
            self.with_view(None, |view| {
                MergeLayout::new(pen, view, (window.width, window.height))
            })
        });

        Rect::new(
            layout.rect.left.into(),
            layout.rect.top.into(),
            layout.rect.width.into(),
            layout.rect.height as f64,
        )
        .into()
    }
}

impl ComputeView<Place> for MergedText {
    /// Место результата не зависит от файла: колонки одинаковы.
    fn compute_view(&self, _: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let window = whole_window(views).rect.area();
        let layout = with_measuring_pen(views.style(), views.fonts(), |pen| {
            MergeLayout::new(pen, &EMPTY_VIEW, (window.width, window.height))
        });

        PlaceView {
            on_top: true,
            ..Rect::from(layout.result).into()
        }
    }
}

/// Окно без содержимого: место колонок зависит только от размера.
const EMPTY_VIEW: MergeView = MergeView {
    title: "",
    note: "",
    files: &[],
    shown_file: 0,
    direction: "",
    position: "",
    take_all: ["", ""],
    legend: [
        (LineFill::Added, ""),
        (LineFill::Ours, ""),
        (LineFill::Conflict, ""),
        (LineFill::Edited, ""),
    ],
    columns: ["", "", ""],
    abort: "",
    rest: "",
    done: "",
    can_finish: false,
    has_result_focus: false,
    hovered: None,
};

impl ComputeView<Decorations> for MergedText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        self.decorations()
    }
}

impl ComputeView<LineGaps> for MergedText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> LineGapsView {
        LineGapsView {
            revision: self.revision,
            gaps: self.gaps.clone(),
            ..LineGapsView::default()
        }
    }
}

/// Подпись файла: сколько в нём конфликтов и сколько решено.
fn file_note(file: &MergeFile) -> String {
    let Some(merge) = file.merge.as_ref().filter(|_| !file.is_solved) else {
        return String::new();
    };
    let (total, open) = (merge.conflicts().len(), merge.open_conflicts().len());

    match total - open {
        0 => total.to_string(),
        solved_count => Phrase::SolvedOf {
            solved_count,
            total,
        }
        .to_string(),
    }
}

impl MergeWindow {
    /// Вызывает `run` с видом окна; `hovered` - что под указателем и у результата ли клавиши.
    fn with_view<R>(
        &self,
        state: Option<(Option<MergeSpot>, bool, bool)>,
        run: impl FnOnce(&MergeView) -> R,
    ) -> R {
        let file = &self.files[self.shown_index];
        let notes: Vec<(ShownName, String)> = (self.files.iter())
            .map(|file| (shown_file_name(&file.path), file_note(file)))
            .collect();
        let tabs: Vec<MergeTab> = (self.files.iter().zip(&notes))
            .map(|(file, (name, note))| MergeTab {
                name: name.borrowed(),
                note,
                is_solved: file.is_solved,
            })
            .collect();
        let left = |file: &MergeFile| match (&file.merge, file.is_solved) {
            (Some(merge), false) => merge.open_conflicts().len(),
            _ => 0,
        };
        let total: usize = self.files.iter().map(left).sum();
        let file_count = self.files.iter().filter(|file| left(file) > 0).count();
        let conflict_count = file.merge.as_ref().map_or(0, |it| it.conflicts().len());
        let title = match self.operation {
            Operation::Merge | Operation::Rebase | Operation::Am => UiText::MergeTitle,
            Operation::CherryPick => UiText::PickTitle,
            Operation::Revert => UiText::RevertTitle,
        };
        let abort = abort_label(self.operation);
        let title = format!("{}: {}", t(title), name(&file.path));
        let note = match total {
            0 => String::new(),
            _ => Phrase::ConflictsLeft {
                conflicts: total,
                files: file_count,
            }
            .to_string(),
        };
        let direction = format!("{} → {}", self.info.name, self.branch);
        let position = match conflict_count {
            0 => String::new(),
            count => Phrase::ConflictOf {
                number: self.current + 1,
                count,
            }
            .to_string(),
        };
        let theirs = [&self.info.name, &self.info.author, &self.info.date];
        let theirs: Vec<&str> = (theirs.into_iter().map(String::as_str))
            .filter(|part| !part.is_empty())
            .collect();
        let columns = [
            format!("{} · {}", t(UiText::OwnSide), self.branch),
            t(UiText::MergeResult).to_owned(),
            format!("{} · {}", t(UiText::TheirSide), theirs.join(", ")),
        ];
        let rest = match left(file) {
            0 => String::new(),
            conflicts => Phrase::ConflictsInFile { conflicts }.to_string(),
        };
        let (hovered, has_result_focus, can_finish) = state.unwrap_or_default();

        run(&MergeView {
            title: &title,
            note: &note,
            files: &tabs,
            shown_file: self.shown_index,
            direction: &direction,
            position: &position,
            take_all: [t(UiText::TakeAllOurs), t(UiText::TakeAllTheirs)],
            legend: [
                (LineFill::Added, t(UiText::LegendTheirs)),
                (LineFill::Ours, t(UiText::LegendOurs)),
                (LineFill::Conflict, t(UiText::LegendConflict)),
                (LineFill::Edited, t(UiText::LegendEdited)),
            ],
            columns: columns.each_ref().map(|it| &**it),
            abort: t(abort),
            rest: &rest,
            done: t(UiText::MergeFileDone),
            can_finish,
            has_result_focus,
            hovered,
        })
    }
}

/// Где в крайних колонках стоят куски: верх каждого от верха колонки, в пикселях.
fn block_tops(
    merge: &FileMerge,
    viewport: &crate::texts::view::ViewportView,
    now: Instant,
) -> Vec<f64> {
    let Some(placed_blocks) = &merge.placed_blocks else {
        return Vec::new();
    };
    let line_height = viewport.grid.line as f64;
    let shift = (viewport.vertical_animation)
        .map_or(0.0, |it| it.reversed_in_units(line_height).offset(now));
    // Ряд каждого куска, если бы строки не переносились и не сворачивались.
    let mut row = 0;
    let rows: Vec<usize> = (placed_blocks.blocks.iter())
        .map(|block| {
            let first = row;
            row += merge.rows(block);

            first
        })
        .collect();
    let row_of = |line: usize| {
        let index = (placed_blocks.blocks).partition_point(|block| block.lines.end <= line);
        let index = index.min(placed_blocks.blocks.len().saturating_sub(1));

        rows[index] + line.saturating_sub(placed_blocks.blocks[index].lines.start)
    };
    let first_rows: Vec<_> = (viewport.rows.iter())
        .filter(|row| row.row_in_line == 0)
        .collect();

    (placed_blocks.blocks.iter().zip(&rows))
        .map(|(block, &row)| {
            // Места считаются от ближайшей видимой строки над куском: перенос строк их не сбивает.
            let index = first_rows.partition_point(|it| it.line <= block.lines.start);
            let anchor = first_rows.get(index.saturating_sub(1));

            anchor.map_or(0.0, |anchor| {
                let distance = row as f64 - row_of(anchor.line) as f64;

                f64::from(anchor.top) + distance * line_height + shift
            })
        })
        .collect()
}

impl FileMerge {
    /// Видимые строки крайней колонки высотой `height`.
    fn side_lines(
        &self,
        side: MergeSide,
        (tops, line_height, height): (&[f64], usize, usize),
        tab_width: usize,
    ) -> Vec<MergeLine> {
        let Some(placed_blocks) = &self.placed_blocks else {
            return Vec::new();
        };
        let version = self.version(side);
        let colors = self.colors[usize::from(side == MergeSide::Theirs)].as_ref();
        let mut lines = Vec::new();
        for (index, (block, &top)) in placed_blocks.blocks.iter().zip(tops).enumerate() {
            let range = block.side(side);
            let state = self.state(index);
            let is_changed = match side {
                MergeSide::Ours => block.block.kind == MergeKind::Ours || block.is_conflict(),
                MergeSide::Theirs => block.block.kind == MergeKind::Theirs || block.is_conflict(),
            };
            let fill = is_changed.then_some(match side {
                MergeSide::Ours => LineFill::Ours,
                MergeSide::Theirs => LineFill::Added,
            });
            let is_other_taken =
                matches!(state, Some(ConflictState::Taken(taken_side)) if taken_side != side);
            let is_refused = is_other_taken || self.is_refused(index, side);
            let mark = match state {
                Some(ConflictState::Taken(taken_side)) if taken_side == side => {
                    Some(MergeMark::Taken)
                }
                Some(_) if !is_refused => Some(MergeMark::Buttons(index)),
                _ => None,
            };
            // Стороне, которая строки удалила, тоже нужны кнопки: они стоят в пустой строке.
            let count = range.len().max(usize::from(block.is_conflict()));
            let first = ((-top) / line_height as f64).floor().max(0.0) as usize;
            for offset in first.min(count)..count {
                let line_top = (top + (offset * line_height) as f64).round() as i32;
                if line_top >= height as i32 {
                    break;
                }
                let line = (offset < range.len()).then_some(range.start + offset);
                let spans = line.and_then(|line| colors?.get(line));
                lines.push(MergeLine {
                    top: line_top,
                    number: line.map(|line| line + 1),
                    text: line.map_or(String::new(), |line| Lines::get(version, line).into()),
                    tab_width,
                    colors: spans.map(|spans| LineColors {
                        spans: Arc::clone(spans),
                        base: 0,
                    }),
                    fill,
                    is_refused,
                    mark: mark.filter(|_| offset == 0),
                });
            }
        }

        lines
    }
}

impl Diffs {
    /// Раскладка окна и строки крайних колонок.
    fn merge_layout(
        &self,
        now: Instant,
        views: &ViewReader,
    ) -> Option<(MergeLayout, [Vec<MergeLine>; 2])> {
        let (window, file) = self.shown_merge()?;
        let size = views.read::<Window>(&())?;
        let size = (size.width as usize, size.height as usize);
        let layout = with_measuring_pen(views.style(), views.fonts(), |pen| {
            window.with_view(None, |view| MergeLayout::new(pen, view, size))
        });
        let viewport = views.read::<Viewport>(&file.path);
        let sides = file.merge.as_ref().zip(viewport).map(|(merge, viewport)| {
            let tops = block_tops(merge, viewport, now);
            let size = (&*tops, viewport.grid.line, layout.result.height);

            let text = views.read::<Text>(&file.path);
            let tab_width = text.map_or(pepe_core::TAB_WIDTH, |text| text.indentation.tab_width);

            [MergeSide::Ours, MergeSide::Theirs].map(|side| merge.side_lines(side, size, tab_width))
        });

        Some((layout, sides.unwrap_or_default()))
    }

    pub(super) fn merge_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some((window, file)) = self.shown_merge() else {
            return;
        };
        let Some((layout, sides)) = self.merge_layout(now, views) else {
            return;
        };
        let hovered = match views.hovered_spot(&MERGE) {
            Some(HitSpot::Merge(spot)) => Some(spot),
            _ => None,
        };
        let focused = views.read::<Stack>(&()).map(|stack| &stack.focused_area);
        let has_focus = focused == Some(&text_area(file.path.clone()));
        let viewport = views.read::<Viewport>(&file.path);
        let shift = viewport.map_or(0.0, |viewport| viewport.grid.shift);
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        window.with_view(Some((hovered, has_focus, self.can_finish())), |view| {
            view.paint(
                &mut painter,
                &layout,
                sides.each_ref().map(|it| &**it),
                shift,
            );
        });
    }

    pub(super) fn paint_merge_backdrop(out: &mut DrawList) {
        out.push(pepe_ui::draw::Item::Scrim(None));
    }

    pub(super) fn merge_hit(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        let Some((layout, sides)) = self.merge_layout(now, views) else {
            return HitInfo::default();
        };
        let lines = sides.each_ref().map(|it| &**it);
        let (spot, mark_rect) = with_measuring_pen(views.style(), views.fonts(), |pen| {
            let spot = layout.under(pen, (at.x, at.y), lines);
            let side = |side| lines[usize::from(side == MergeSide::Theirs)];
            let mark_rect = match spot {
                Some(spot @ (MergeSpot::Take(from, _) | MergeSpot::Refuse(from, _))) => {
                    layout.mark_rect(pen, spot, side(from))
                }
                _ => None,
            };

            (spot, mark_rect)
        });
        let Some(spot) = spot else {
            return HitInfo::default();
        };
        let name = match spot {
            MergeSpot::Previous => Some((UiText::PreviousConflict, KeyAction::CodePrevChange)),
            MergeSpot::Next => Some((UiText::NextConflict, KeyAction::CodeNextChange)),
            MergeSpot::Close => Some((UiText::CloseChange, KeyAction::CommonCancel)),
            _ => None,
        };
        let name = name
            .map(|(name, action)| (name, Some(action)))
            .or(match spot {
                MergeSpot::Take(..) => Some((UiText::TakeToResult, None)),
                MergeSpot::Refuse(..) => Some((UiText::RefuseChange, None)),
                MergeSpot::Done if !self.can_finish() => Some((UiText::SolveFirst, None)),
                _ => None,
            });
        let anchor = mark_rect.or_else(|| layout.button_rect(spot));
        let tooltip = name
            .zip(anchor)
            .map(|((name, action), rect)| TooltipContent {
                text: TooltipText::Button {
                    name: t(name),
                    action,
                },
                anchor: Rect::new(
                    rect.left.into(),
                    rect.top.into(),
                    rect.width.into(),
                    rect.height as f64,
                ),
            });

        HitInfo {
            spot: HitSpot::Merge(spot),
            cursor_icon: match spot {
                MergeSpot::Side(_) => CursorIcon::Default,
                MergeSpot::Done if !self.can_finish() => CursorIcon::Default,
                _ => CursorIcon::Pointer,
            },
            tooltip,
            ..HitInfo::default()
        }
    }

    pub(super) fn merge_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Close | Input::Action(KeyAction::CommonCancel, _) => self.close_merge(cx),
            Input::Action(KeyAction::CodeNextChange, _) => self.step_conflict(1, cx),
            Input::Action(KeyAction::CodePrevChange, _) => self.step_conflict(-1, cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Merge(spot),
                ..
            } => match spot {
                MergeSpot::Close => self.close_merge(cx),
                MergeSpot::File(index) => self.show_file(index, cx),
                MergeSpot::Previous => self.step_conflict(-1, cx),
                MergeSpot::Next => self.step_conflict(1, cx),
                MergeSpot::TakeAll(side) => self.take_all(side, cx),
                MergeSpot::Take(side, block) => self.take(side, block, cx),
                MergeSpot::Refuse(side, block) => self.refuse(side, block, cx),
                MergeSpot::Side(_) => {}
                MergeSpot::Abort => cx.send(VcsMsg::AskAbort),
                MergeSpot::Done => self.finish_file(cx),
            },
            // Колонки прокручиваются вместе с результатом.
            Input::Wheel { delta, phase, .. } => {
                if let Some((_, file)) = self.shown_merge() {
                    cx.send(TextsMsg::Scroll {
                        path: file.path.clone(),
                        wheel: (delta, phase),
                    });
                }
            }
            _ => {}
        }
    }
}
