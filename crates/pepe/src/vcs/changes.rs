//! Список изменённых файлов окна просмотра в панели файлов, сегмент "Изменения".

use std::{path::PathBuf, time::Instant};

use pepe_ui::{
    draw::{
        Display, Look,
        pen::{Pen, row_height},
    },
    text::{Text as Words, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::Vcs;
use crate::{
    exec::{
        Cx, Part, Reader, Seen, View,
        input::{Button, Context, Cursor, Input, K, Source, Under},
        view::{Area, AreaKind, AreaView, Keys, Point},
    },
    files::view::{Listing, ListingView, listing},
    status::msg::StatusMsg,
    texts::msg::{Cause, How, TextsMsg},
    widget::list::{List, Rows},
};

const ACTS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ListAccept,
    K::ListOpenAside,
    K::CommonCancel,
];

/// Изменённые от ревизии просмотра файлы: подпись строки и путь.
pub(super) struct Changes {
    pub(super) rows: Vec<(String, PathBuf)>,
    list: List,
}

impl View<Listing> for Changes {
    fn view(&self, (): &(), _: &mut Reader) -> ListingView {
        ListingView {
            label: Words::Changes,
            count: self.rows.len(),
        }
    }
}

impl View<Area> for Changes {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Tree,
                text: false,
                passing: false,
            }),
            take: true,
            acts: ACTS,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

/// Строк списка видно сразу.
fn page(seen: &Seen) -> usize {
    let height = seen
        .place(&listing(Part::Vcs))
        .map_or(0.0, |it| it.1.rect.height);

    (height / row_height(seen.look().scale.ui) as f64)
        .floor()
        .max(1.0) as usize
}

impl Vcs {
    /// Файлы просмотра встали списком в панель; файлов нет - так и сказано.
    pub(super) fn list_changes(&mut self, rows: Vec<(String, PathBuf)>, cx: &mut Cx<Self>) {
        if rows.is_empty() {
            self.changes.remove(&(), cx);
            return cx.to(StatusMsg::Show(t(Words::NoChangesFromBase).into()));
        }
        let changes = Changes {
            rows,
            list: List::new(0),
        };
        self.changes.insert((), changes, cx);
    }

    fn rows(&self, seen: &Seen) -> Rows<'static> {
        let count = self.changes.get(&()).map_or(0, |it| it.rows.len());

        Rows::Even {
            count,
            page: page(seen),
        }
    }

    /// Выбранный файл открыт (`aside` - в соседней панели).
    fn open_change(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let changes = self.changes.get(&());
        let Some((_, path)) = changes.and_then(|it| it.rows.get(it.list.picked())) else {
            return;
        };
        let how = How {
            aside,
            show: true,
            cause: Cause::Jump,
            ..How::default()
        };
        let path = path.clone();
        cx.to(TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }

    fn change_act(&mut self, act: K, cx: &mut Cx<Self>) {
        let (rows, now) = (self.rows(&cx.seen()), cx.now);
        match act {
            K::CommonCancel => _ = self.changes.remove(&(), cx),
            K::ListAccept | K::ListOpenAside => self.open_change(act == K::ListOpenAside, cx),
            _ => {
                let to =
                    (self.changes.get(&())).and_then(|it| it.list.step(act, rows, true, |_| false));
                if let Some(row) = to
                    && let Some(changes) = self.changes.get_mut(&(), cx)
                {
                    changes.list.choose(row, rows, now);
                }
            }
        }
    }

    fn change_row(&self, at: Point, now: Instant, seen: &Seen) -> Option<usize> {
        let changes = self.changes.get(&())?;
        let place = seen.place(&listing(Part::Vcs))?.1.rect;
        let size = (row_height(seen.look().scale.ui), place.height as usize);

        changes
            .list
            .under(at.y - place.y, size, changes.rows.len(), now)
    }

    pub(super) fn change_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(act, _) => self.change_act(act, cx),
            Input::Pointer {
                button: Button::Left,
                source: Source::Row(row),
                ..
            } => {
                let shift = cx.seen().held(pepe_lib::keymap::Gesture::Aside.mods());
                if let Some(changes) = self.changes.get_mut(&(), cx) {
                    changes.list.mark(row);
                }
                self.open_change(shift, cx);
            }
            Input::Wheel { delta, phase, .. } => self.change_wheel((delta, phase), cx),
            _ => {}
        }
    }

    pub(super) fn change_wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let (rows, now) = (self.rows(&cx.seen()), cx.now);
        let line = cx.look().line() as f64;
        if let Some(changes) = self.changes.get_mut(&(), cx) {
            changes.list.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn change_under(&self, at: Point, now: Instant, seen: &Seen) -> Under {
        match self.change_row(at, now, seen) {
            Some(row) => Under {
                source: Source::Row(row),
                cursor: Cursor::Pointer,
                spot: (1, row),
                ..Under::default()
            },
            None => Under::default(),
        }
    }

    pub(super) fn change_paint(
        &self,
        now: Instant,
        (look, seen): (&Look, &Seen),
        out: &mut Display,
    ) {
        let (Some(changes), Some((_, place))) =
            (self.changes.get(&()), seen.place(&listing(Part::Vcs)))
        else {
            return;
        };
        let lit = match seen.hot(&listing(Part::Vcs)) {
            Some(Source::Row(row)) => Some(row),
            _ => None,
        };
        let rows = changes
            .rows
            .iter()
            .map(|(label, path)| (label.as_str(), path.as_path()));
        let mut pen = Pen {
            out,
            look,
            fonts: seen.fonts(),
        };
        let area = place.rect.area();
        let top = changes.list.drawn(now);
        pen.part(area, |pen| {
            pen.files_list(area, rows, (changes.list.picked(), lit), top)
        });
    }

    pub(super) fn change_due(&self, now: Instant) -> Option<Instant> {
        self.changes.get(&())?.list.due(now)
    }
}
