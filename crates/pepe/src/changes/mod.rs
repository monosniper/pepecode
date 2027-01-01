//! Рабочая копия и индекс: вкладка "Изменения" в панели файлов, сообщение и коммит. Команды git
//! исполняет очередь записи `Vcs`, а состояние репозитория он публикует видом `Repository`.

mod card;
mod commit;
mod guard;
mod index;
mod inline;
mod lines;
pub mod msg;
mod points;
mod rows;
mod tab;
pub mod view;

use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Instant};

use pepe_ui::{
    draw::{DrawList, UiStyle},
    keys::KeyAction,
    text::UiText,
};

use crate::exec::input::{Button, HitSpot};
use crate::{
    diffs::msg::ComparedFile,
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, RedrawNeed, TrackedMap, TrackingReader,
        ViewId, ViewReader, ViewTypeId,
        input::{HitInfo, Input},
        view::{Area, AreaId, AreaKey, Place, PlaceId, Point, Rect},
        views_from_state,
        work::Answer,
    },
    files::msg::FilesMsg,
    files::view::{PanelList, PanelTab, PanelTabView},
    texts::view::{Decorations, LineGaps},
    vcs::view::{Repository, RepositoryView},
    vcs::{
        msg::{PanelView, VcsMsg},
        view::OpenedRequest,
    },
    widget::{list::List, scroll::RowScroll, text_box::TextBox},
};
use card::{CARD, ShownChange};
use guard::{GUARD, Guard};
use inline::Header;
use lines::TextChanges;
use msg::{ChangeTotals, ChangesMsg, CommitRequest, LastCommitPurpose};
use pepe_lib::vcs::points::SavedPoint;
use pepe_ui::draw::parts::DiffTabSpot;
use points::SincePoint;
use rows::{Group, Row, files, rows};
use tab::{Part, Tab};
use view::{ChangedFiles, FilesSincePoint, InlineHeader, UnfoldedLines};

const SCROLL_DEADLINE: &str = "движение списка изменений";

/// Сколько файлов в строках: частично добавленный считается один раз.
fn file_count(rows: &[Row]) -> usize {
    let is_counted = |file: &rows::ChangedFile| !(file.is_partial && file.group == Group::Modified);

    (rows.iter().filter_map(Row::file))
        .filter(|file| is_counted(file))
        .count()
}

#[derive(Default)]
pub struct Changes {
    repository: Option<Arc<RepositoryView>>,
    totals: ChangeTotals,
    /// Открытая вкладка.
    tab: TrackedMap<Tab>,
    /// Сегмент "Изменения" в шапке панели файлов.
    segment: TrackedMap<Segment>,
    /// Сообщение коммита, пока вкладка закрыта.
    message: Option<TextBox>,
    /// Подставленное начало сообщения: ключ задачи из имени ветки.
    prefix: String,
    /// Сообщения прошлых коммитов, новые первыми; `None` - git ещё не спрошен.
    past_messages: Option<Vec<String>>,
    /// Которое из прошлых сообщений показано и что было набрано до них.
    shown_past: Option<(usize, String)>,
    /// Просили показать прошлое сообщение, а они ещё не пришли.
    is_past_awaited: bool,
    /// Коммит, которому отказал хук: его можно повторить.
    refused_commit: Option<CommitRequest>,
    /// Коммит идёт: второй не начинается.
    is_committing: bool,
    /// Сколько просьб к индексу уже было: по этому числу у каждой своё место.
    index_request_count: usize,
    /// Изменения открытых текстов.
    texts: TrackedMap<TextChanges>,
    /// Шапки над файлами запроса на слияние.
    headers: TrackedMap<Header>,
    /// F7 увела в соседний файл запроса: шаг и файл, из которого ушли.
    arriving_step: Option<isize>,
    arrived_from: Option<PathBuf>,
    /// Окошко изменения.
    card: TrackedMap<ShownChange>,
    /// Окошко о сдвиге подмодуля в индексе.
    guard: TrackedMap<Guard>,
    /// Изменённые файлы для вкладки "Сравнение": с последнего коммита и с выбранной точки.
    files: TrackedMap<ComparedFiles>,
    since_files: TrackedMap<FilesSince>,
    /// Точки, новые первыми.
    points: Vec<SavedPoint>,
    /// Точка, изменения с которой показаны; без неё показаны изменения с последнего коммита.
    since_point: Option<SincePoint>,
    /// Коммит точки, которую надо выбрать, когда придёт их список.
    awaited_point: Option<String>,
}

views_from_state! { Changes {
    tab: Tab[id: ()] => {
        PanelList(ComponentId::Changes),
        Area(AreaKey { component: ComponentId::Changes, area: AreaId::PanelList }),
    }
    segment: Segment[id: ()] => { PanelTab(ComponentId::Changes) }
    texts: TextChanges[path: PathBuf] => {
        Decorations((ComponentId::Changes, path)),
        LineGaps((ComponentId::Changes, path)),
        UnfoldedLines(path),
    }
    headers: Header[path: PathBuf] => {
        InlineHeader(path),
        Area(AreaKey { component: ComponentId::Changes, area: AreaId::DiffHeader(path) }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Changes, area: AreaId::DiffHeader(path) }, .. })
            = header_place(path),
    }
    files: ComparedFiles[id: ()] => { ChangedFiles(id) }
    since_files: FilesSince[commit: String] => { FilesSincePoint(commit) }
    guard: Guard[id: ()] => {
        Area(GUARD),
        Place(PlaceId { area: GUARD, parent: GUARD }),
    }
    card: ShownChange[id: ()] => {
        Area(CARD),
        Place(PlaceId { area: CARD, parent: CARD }),
    }
} }

/// Место шапки задаёт она сама.
fn header_place(path: PathBuf) -> PlaceId {
    let area = AreaKey {
        component: ComponentId::Changes,
        area: AreaId::DiffHeader(path),
    };

    PlaceId {
        parent: area.clone(),
        area,
    }
}

/// Изменённые файлы по порядку групп; частично добавленный в индекс назван один раз.
struct ComparedFiles(Arc<Vec<ComparedFile>>);

impl ComputeView<ChangedFiles> for ComparedFiles {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Arc<Vec<ComparedFile>> {
        Arc::clone(&self.0)
    }
}

/// То же с точки.
struct FilesSince(Arc<Vec<ComparedFile>>);

impl ComputeView<FilesSincePoint> for FilesSince {
    fn compute_view(&self, _: &String, _: &mut TrackingReader) -> Arc<Vec<ComparedFile>> {
        Arc::clone(&self.0)
    }
}

fn compared_files(rows: &[Row]) -> Vec<ComparedFile> {
    let mut seen_paths = BTreeSet::new();
    let files = rows.iter().filter_map(Row::file);

    files
        .filter(|file| file.submodule.is_none())
        .filter(|file| seen_paths.insert(&file.path))
        .map(rows::ChangedFile::compared_file)
        .collect()
}

/// Сегмент шапки: сколько файлов изменено.
#[derive(PartialEq)]
struct Segment(usize);

impl ComputeView<PanelTab> for Segment {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Vec<PanelTabView> {
        vec![PanelTabView {
            label: UiText::Changes,
            count: self.0,
            act: KeyAction::GitChanges,
        }]
    }
}

impl Changes {
    fn toplevel(&self) -> Option<PathBuf> {
        Some(self.repository.as_ref()?.toplevel.clone())
    }

    fn staged_count(&self) -> usize {
        let entries = self.repository.as_ref().map(|it| &it.entries);
        let entries = entries.into_iter().flat_map(|entries| entries.iter());

        entries.filter(|entry| entry.staged.is_some()).count()
    }

    /// Состояние репозитория сменилось: список составляется заново, а числа строк спрашиваются.
    fn repository_changed(&mut self, cx: &mut Cx<Self>) {
        let old = std::mem::replace(
            &mut self.repository,
            cx.read::<Repository>(&()).cloned().map(Arc::new),
        );
        let Some(repository) = self.repository.clone() else {
            self.close(cx);
            self.guard.remove(&(), cx);
            self.segment.remove(&(), cx);
            self.files.remove(&(), cx);
            for commit in self.since_files.ids() {
                self.since_files.remove(&commit, cx);
            }
            *self = Changes {
                tab: std::mem::take(&mut self.tab),
                segment: std::mem::take(&mut self.segment),
                index_request_count: self.index_request_count,
                texts: std::mem::take(&mut self.texts),
                headers: std::mem::take(&mut self.headers),
                card: std::mem::take(&mut self.card),
                ..Changes::default()
            };
            return self.sync_texts(cx);
        };
        let is_other = old
            .as_ref()
            .is_none_or(|old| old.toplevel != repository.toplevel);
        if is_other {
            self.totals = ChangeTotals::default();
            self.past_messages = None;
        }
        if old.is_none_or(|old| old.branch != repository.branch) {
            self.branch_changed(&repository.branch, cx);
        }
        self.update_rows(cx);
        self.sync_guard(cx);
        self.ask_totals(cx);
        self.ask_merge_message(cx);
        self.ask_points(cx);
        self.ask_since_point(cx);
        self.sync_texts(cx);
    }

    /// Строки изменений с последнего коммита.
    fn commit_rows(&self, repository: &RepositoryView) -> Vec<Row> {
        let submodules = (&*repository.toplevel, &repository.submodules[..]);
        let files = files(&repository.entries, &self.totals, submodules);

        rows(files, self.totals.is_untracked_cut)
    }

    fn update_rows(&mut self, cx: &mut Cx<Self>) {
        let Some(repository) = &self.repository else {
            return;
        };
        let commit_rows = self.commit_rows(repository);
        let segment = Segment(file_count(&commit_rows));
        if self.segment.get(&()) != Some(&segment) {
            self.segment.insert((), segment, cx);
        }
        let files = compared_files(&commit_rows);
        if self
            .files
            .get(&())
            .is_none_or(|known_files| *known_files.0 != files)
        {
            self.files.insert((), ComparedFiles(Arc::new(files)), cx);
        }
        let rows = match &self.since_point {
            Some(since_point) => rows(since_point.files.clone(), false),
            None => commit_rows,
        };
        self.publish_since_files(&rows, cx);
        if self.tab.get(&()).is_some_and(|tab| tab.rows != rows)
            && let Some(tab) = self.tab.get_mut(&(), cx)
        {
            tab.replace_rows(rows);
            let selected = tab.list.selected();
            // Список мог стать короче: прокрутка возвращается к его краю.
            self.edit_list(cx, |list, rows, now| list.select(selected, rows, now));
        }
    }

    fn publish_since_files(&mut self, rows: &[Row], cx: &mut Cx<Self>) {
        let commit =
            (self.since_point.as_ref()).map(|since_point| since_point.point.commit.clone());
        for known_commit in self.since_files.ids() {
            if Some(&known_commit) != commit.as_ref() {
                self.since_files.remove(&known_commit, cx);
            }
        }
        if let Some(commit) = commit {
            let files = compared_files(rows);
            if (self.since_files.get(&commit)).is_none_or(|known_files| *known_files.0 != files) {
                self.since_files
                    .insert(commit, FilesSince(Arc::new(files)), cx);
            }
        }
    }

    /// Часть вкладки, которой достаются клавиши, когда вкладку показывают: сообщение коммита, а у
    /// изменений с точки его нет.
    fn main_part(&self) -> Part {
        match self.since_point {
            Some(_) => Part::List,
            None => Part::Message,
        }
    }

    /// Открывает вкладку с курсором в сообщении, а у изменений с точки - в списке; повторно
    /// возвращает дерево файлов.
    fn toggle(&mut self, cx: &mut Cx<Self>) {
        // У запроса на слияние свои изменения.
        if cx.read::<OpenedRequest>(&()).is_some() {
            return cx.send(VcsMsg::ShowRequest(PanelView::Files));
        }
        let Some(repository) = &self.repository else {
            return cx.refuse(UiText::NoRepository);
        };
        if let Some(tab) = self.tab.get(&()) {
            let has_focus = (cx.read::<crate::exec::view::Stack>(&()))
                .is_some_and(|stack| stack.focused_area == tab::TAB);
            if has_focus && tab.part == self.main_part() {
                return self.close(cx);
            }
            self.focus_part(self.main_part(), cx);
            cx.send(FilesMsg::RaiseList(ComponentId::Changes));

            return cx.focus(tab::TAB);
        }
        let rows = match &self.since_point {
            Some(since_point) => rows(since_point.files.clone(), false),
            None => self.commit_rows(repository),
        };
        let first_file = rows.iter().position(|row| row.file().is_some());
        let message = self.message.take();
        let tab = Tab {
            rows,
            list: List::new(first_file.unwrap_or(0)),
            part: self.main_part(),
            message: message.unwrap_or_else(|| TextBox::new(self.prefix.clone())),
            message_scroll: RowScroll::default(),
        };
        self.tab.insert((), tab, cx);
    }

    /// Закрывает вкладку; набранное сообщение остаётся до следующего открытия.
    fn close(&mut self, cx: &mut Cx<Self>) {
        if let Some(tab) = self.tab.remove(&(), cx) {
            self.message = Some(tab.message);
        }
    }
}

impl Component for Changes {
    const ID: ComponentId = ComponentId::Changes;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Repository,
        ViewTypeId::ComparedCommit,
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
    ];
    type Msg = ChangesMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ChangesMsg, cx: &mut Cx<Self>) {
        match msg {
            ChangesMsg::Toggle => self.toggle(cx),
            ChangesMsg::ShowMessage => match self.tab.get(&()) {
                Some(_) => {
                    self.focus_part(self.main_part(), cx);
                    cx.focus(tab::TAB);
                }
                None => self.toggle(cx),
            },
            ChangesMsg::CommitAndPush => self.commit(true, cx),
            ChangesMsg::AskLastCommit(purpose) => self.ask_last_commit(purpose, None, cx),
            ChangesMsg::UndoLastCommit(hash) => {
                self.ask_last_commit(LastCommitPurpose::Undo, Some(hash), cx)
            }
            ChangesMsg::Totals(serial, answer) => self.totals_received(serial, answer, cx),
            ChangesMsg::IndexChanged(reply) => self.index_changed(reply, cx),
            ChangesMsg::SubmodulesUnstaged(reply) => self.submodules_unstaged(reply, cx),
            ChangesMsg::Committed(request, reply) => self.handle_commit_result(request, reply, cx),
            ChangesMsg::RepeatCommit { without_hooks } => self.repeat_commit(without_hooks, cx),
            ChangesMsg::LastCommit(purpose, answer) => {
                self.last_commit_received(purpose, answer, cx);
            }
            ChangesMsg::AmendAnswered(commit, reply) => self.amend_answered(commit, reply, cx),
            ChangesMsg::Undone(message, reply) => self.handle_undo_result(message, reply, cx),
            ChangesMsg::PastMessages(Answer::Cached(messages) | Answer::Fresh(messages)) => {
                self.past_messages_received(messages, cx);
            }
            ChangesMsg::PastMessages(Answer::Failed) => self.is_past_awaited = false,
            ChangesMsg::MergeMessage(answer) => self.merge_message_received(answer, cx),
            ChangesMsg::RevertAnswered(path, reply) => self.revert_answered(path, reply, cx),
            ChangesMsg::Reverted(reply) => self.handle_revert_result(reply, cx),
            ChangesMsg::Jump(step) => self.jump(step, cx),
            ChangesMsg::ShowChange(path, change) => self.show_card(path, change, cx),
            ChangesMsg::OldText {
                path,
                source,
                answer,
            } => self.old_text_received(path, source, answer, cx),
            ChangesMsg::Compared {
                path,
                revision,
                old,
                answer,
            } => self.store_changes(path, (revision, old), answer, cx),
            ChangesMsg::Wheel(wheel) => self.wheel(None, wheel, cx),
            ChangesMsg::NoTextToJump => {
                (self.arriving_step, self.arrived_from) = (None, None);
            }
            ChangesMsg::OldColors(reply) => self.old_colors_received(reply, cx),
            ChangesMsg::Unfolded(path, head) => self.handle_unfold(&path, head, cx),
            ChangesMsg::RequestColors(path, reply) => {
                self.request_colors_received(&path, reply, cx);
            }
            ChangesMsg::OldBlamed(path, file, answer) => {
                self.old_blames_received(&path, &file, answer, cx);
            }
            ChangesMsg::Points(answer) => self.points_received(answer, cx),
            ChangesMsg::PointMade(purpose, reply) => self.point_made(purpose, reply, cx),
            ChangesMsg::SourceChosen(points, reply) => self.source_chosen(points, reply, cx),
            ChangesMsg::SinceFiles(commit, answer) => {
                self.since_files_received(commit, answer, cx);
            }
            ChangesMsg::RevertAllAnswered(commit, reply) => {
                self.revert_all_answered(commit, reply, cx);
            }
            ChangesMsg::RevertedAll(reply) => self.reverted_all(reply, cx),
            ChangesMsg::Pasted(clipboard) => self.paste_clipboard(clipboard, cx),
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Repository(()) => self.repository_changed(cx),
            ViewId::ComparedCommit(()) => self.sync_texts(cx),
            ViewId::Text(path) => self.text_changed(path, cx),
            ViewId::ShownFiles(()) => {
                self.sync_texts(cx);
                self.sync_card_with_panes(cx);
                self.finish_jump(cx);
            }
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match area {
            AreaId::PanelList => self.tab_input(input, cx),
            AreaId::ChangeCard => self.card_input(input, cx),
            AreaId::CommitGuard => self.guard_input(input, cx),
            AreaId::DiffHeader(path) => {
                if let Input::Pointer {
                    button: Button::Left,
                    spot: HitSpot::Diff(DiffTabSpot::Header(spot)),
                    ..
                } = input
                {
                    self.header_press(path, spot, cx);
                }
            }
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
            AreaId::PanelList => Some(self.tab_hit_test(at, now, views)),
            AreaId::ChangeCard => Some(self.card_hit_test(at, views)),
            AreaId::CommitGuard => self.guard_hit_test(at, views),
            AreaId::DiffHeader(path) => self.header_hit_test(path, at, views),
            _ => None,
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        match area {
            AreaId::PanelList => self.tab_paint(rect, now, (style, views), out),
            AreaId::ChangeCard => self.card_paint(now, (style, views), out),
            AreaId::CommitGuard => self.guard_paint((style, views), out),
            AreaId::DiffHeader(path) => self.header_paint((path, rect), now, (style, views), out),
            _ => {}
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let list_end = (self.tab.get(&())).and_then(|tab| tab.list.animation_end(now));
        let at = list_end.max(self.card_animation_end(now))?;

        Some(Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        })
    }

    /// Вкладка вместе с набранным сообщением остаётся; забывается, что было начато.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Changes {
            repository: self.repository.take(),
            totals: std::mem::take(&mut self.totals),
            tab: std::mem::take(&mut self.tab),
            segment: std::mem::take(&mut self.segment),
            message: self.message.take(),
            shown_past: self.shown_past.take(),
            prefix: std::mem::take(&mut self.prefix),
            index_request_count: self.index_request_count,
            texts: std::mem::take(&mut self.texts),
            files: std::mem::take(&mut self.files),
            since_files: std::mem::take(&mut self.since_files),
            points: std::mem::take(&mut self.points),
            since_point: self.since_point.take(),
            ..Changes::default()
        };
        self.repository_changed(cx);
        self.ask_lost_blames(cx);
    }
}
