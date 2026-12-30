//! Вкладка "Сравнение": изменения файла сплошным текстом, переход по ним и откат. Что изменено в
//! рабочей копии, она узнаёт у `Changes`, а содержимое версий читает из git сама.

mod comparison;
mod history;
mod merge;
mod merge_page;
pub mod msg;
mod page;
pub mod view;

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use pepe_core::{Snapshot, TextPosition};
use pepe_ui::{
    draw::{DrawList, UiStyle},
    keys::Context,
};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, RedrawNeed, TrackedMap,
        TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{HitInfo, Input},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceId, Point, Rect,
        },
        views_from_state,
    },
    texts::view::{Decorations, LineGaps, Text},
};
use comparison::Comparison;
use history::Subject;
use merge::{MergeBackdrop, MergeWindow, MergedText};
use merge_page::{MERGE, MERGE_BACKDROP};
use msg::DiffsMsg;

const SCROLL_DEADLINE: &str = "движение сравнения";

/// Правка файла, который открывается ради неё: место, новый текст и каким текст должен быть.
type PendingRevert = (PathBuf, (TextPosition, TextPosition, String), Snapshot);

#[derive(Default)]
pub struct Diffs {
    /// Вкладки "Сравнение" и "История" по их путям; больше одной каждого вида не бывает.
    comparison: TrackedMap<Comparison>,
    /// Вид новых сравнений: рядом или одной колонкой.
    is_split: bool,
    /// Сколько раз спрашивали версии: по этому числу вопросы получают номера.
    request_count: u64,
    pending_revert: Option<PendingRevert>,
    /// Чью историю показать, когда страница вкладки будет записана.
    pending_history: Option<Subject>,
    /// Вкладки, тексты которых уже открыты: когда текст закроется, закроется и сравнение.
    opened_pages: BTreeSet<PathBuf>,
    /// Окно "Слияние", затемнение под ним и текст результата по пути файла.
    merge: TrackedMap<MergeWindow>,
    merge_backdrop: TrackedMap<MergeBackdrop>,
    merge_text: TrackedMap<MergedText>,
}

views_from_state! { Diffs {
    comparison: Comparison[path: PathBuf] => {
        Area(AreaKey { component: ComponentId::Diffs, area: AreaId::Viewer(path) }),
    }
    merge: MergeWindow[id: ()] => {
        Area(MERGE),
        Place(PlaceId { area: MERGE, parent: MERGE }),
    }
    merge_backdrop: MergeBackdrop[id: ()] => {
        Area(MERGE_BACKDROP),
        Place(PlaceId { area: MERGE_BACKDROP, parent: MERGE_BACKDROP }),
    }
    merge_text: MergedText[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Texts, area: AreaId::Text(path) }, parent: MERGE }),
        Decorations((ComponentId::Diffs, path)),
        LineGaps((ComponentId::Diffs, path)),
    }
} }

impl ComputeView<Area> for Comparison {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: match self.history {
                    Some(_) => Context::History,
                    None => Context::Comparison,
                },
                accepts_text: self.history.is_some(),
                sees_unhandled: false,
            }),
            actions: match self.history {
                Some(_) => history::ACTIONS,
                None => page::ACTIONS,
            },
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl Component for Diffs {
    const ID: ComponentId = ComponentId::Diffs;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::ComparedCommit,
        ViewTypeId::ChangedFiles,
        ViewTypeId::FilesSincePoint,
        ViewTypeId::Repository,
        ViewTypeId::AuthorsColumn,
        ViewTypeId::Style,
        ViewTypeId::Place,
    ];
    type Msg = DiffsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: DiffsMsg, cx: &mut Cx<Self>) {
        match msg {
            DiffsMsg::Compare(request) => self.compare(request, cx),
            DiffsMsg::PageReady(request, answer) => self.page_ready(request, answer, cx),
            DiffsMsg::VersionsRead(page, serial, answer) => {
                self.versions_read(&page, serial, answer, cx);
            }
            DiffsMsg::Compared(page, serial, answer) => {
                self.store_comparison(&page, serial, answer, cx)
            }
            DiffsMsg::Colored(page, serial, side, reply) => {
                self.colored(&page, serial, side, reply, cx);
            }
            DiffsMsg::Merge(name) => self.open_merge(name, cx),
            DiffsMsg::MergeInfo(answer) => self.merge_info_received(answer, cx),
            DiffsMsg::ConflictRead(name, answer) => self.conflict_read(name, answer, cx),
            DiffsMsg::MergeColored(name, side, reply) => {
                self.merge_colored(name, side, reply, cx);
            }
            DiffsMsg::Solved(name, reply) => self.handle_solve_result(name, reply, cx),
            DiffsMsg::FilesListed(page, source, answer) => {
                self.files_listed(&page, source, answer, cx);
            }
            DiffsMsg::Blamed(page, side, file, answer) => {
                self.blames_received(&page, side, &file, answer, cx);
            }
            DiffsMsg::ShowHistory(request) => self.show_history(request, cx),
            DiffsMsg::ShowCommittedLine(file, line) => self.show_committed_line(file, line, cx),
            DiffsMsg::HistoryPage(answer) => self.history_page_ready(answer, cx),
            DiffsMsg::HistoryRead(page, answer) => self.history_read(&page, answer, cx),
            DiffsMsg::HistoryPasted(page, text) => self.history_pasted(&page, text, cx),
            DiffsMsg::CommitMenuChosen(page, hash, chosen_item) => {
                self.commit_menu_chosen(&page, hash, chosen_item, cx);
            }
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Disk(DiskEvent::Changed { paths, all, .. }) = event else {
            return;
        };
        // Об открытом тексте скажет он сам.
        let path = self.compared_path(&cx.views());
        let is_changed = path.is_some_and(|path| {
            (*all || paths.contains(&path)) && cx.read::<Text>(&path).is_none()
        });
        if is_changed {
            self.refresh(cx);
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => {
                // Вкладку закрыли: сравнение закрывается вместе с ней.
                if self.comparison.get(path).is_some() && cx.read::<Text>(path).is_none() {
                    if self.opened_pages.remove(path) {
                        self.comparison.remove(path, cx);
                    }
                } else if self.comparison.get(path).is_some() {
                    self.opened_pages.insert(path.clone());
                }
                self.finish_revert(path, cx);
                if self
                    .shown_merge()
                    .is_some_and(|(_, file)| file.path == *path)
                {
                    self.sync_merge(cx);
                }
                self.result_saved(cx);
                if self.compared_path(&cx.views()).as_ref() == Some(path) {
                    self.refresh(cx);
                }
            }
            ViewId::ComparedCommit(()) => {
                self.refresh(cx);
                self.refresh_history(cx);
            }
            ViewId::ChangedFiles(()) => {
                self.files_changed(cx);
                self.sync_merge_files(cx);
            }
            ViewId::FilesSincePoint(_) => self.files_changed(cx),
            ViewId::Repository(()) => self.sync_merge_files(cx),
            ViewId::AuthorsColumn(()) => {
                if let Some(page) = self.open_comparison().map(|(page, _)| page.clone()) {
                    self.ask_blames(&page, cx);
                }
            }
            ViewId::Style(()) => {
                let style = cx.style();
                let pages: Vec<PathBuf> = self.comparison.ids().into_iter().collect();
                for page in pages {
                    self.edit_comparison(&page, cx, |comparison| comparison.update_rows(style));
                    self.keep_filled(&page, cx);
                }
            }
            ViewId::Place(PlaceId {
                area:
                    AreaKey {
                        component: ComponentId::Diffs,
                        area: AreaId::Viewer(page),
                    },
                ..
            }) => self.keep_filled(page, cx),
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match area {
            AreaId::Viewer(path) => self.page_input(path, input, cx),
            AreaId::Merge => self.merge_input(input, cx),
            _ => {}
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::Viewer(path) => Some(self.page_hit(path, at, now, views)),
            AreaId::Merge => Some(self.merge_hit(at, now, views)),
            _ => None,
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        _: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        match area {
            AreaId::Viewer(path) => self.paint_page(path, now, (style, views), out),
            AreaId::Merge => self.merge_paint(now, (style, views), out),
            AreaId::Backdrop => Self::paint_merge_backdrop(out),
            _ => {}
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let redraws = self.comparison.iter().flat_map(|(_, comparison)| {
            let list = comparison.history.as_ref();
            let list = list.and_then(|history| history.list.animation_end(now));

            [
                comparison.vertical.next_redraw(now),
                list.map(|at| (at, true)),
            ]
        });
        // Пока что-то движется, нужен каждый кадр.
        let (at, is_moving) =
            (redraws.flatten()).min_by_key(|(at, is_moving)| (!is_moving, *at))?;

        Some(Deadline {
            at,
            redraw: match is_moving {
                true => RedrawNeed::UntilDeadline,
                false => RedrawNeed::AtDeadline,
            },
            name: SCROLL_DEADLINE,
        })
    }

    /// Открытое сравнение остаётся и читается заново; начатый откат забывается.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Diffs {
            comparison: std::mem::take(&mut self.comparison),
            is_split: self.is_split,
            request_count: self.request_count,
            opened_pages: std::mem::take(&mut self.opened_pages),
            merge: std::mem::take(&mut self.merge),
            merge_backdrop: std::mem::take(&mut self.merge_backdrop),
            merge_text: std::mem::take(&mut self.merge_text),
            ..Diffs::default()
        };
        self.ask_lost_blames(cx);
        self.refresh(cx);
        self.refresh_history(cx);
    }
}
