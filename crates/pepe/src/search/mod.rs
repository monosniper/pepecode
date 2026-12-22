//! Поиск: в тексте активной вкладки, файла по имени, по проекту с предпросмотром; замена.
//! Открыта одна строка, закрытая оставляет следующей переключатели, файлы проекта и найденное.

mod files;
mod find;
mod grep;
mod line;
pub mod msg;
mod paint;
mod replace;
pub mod view;

use std::{path::PathBuf, time::Instant};

use files::{FileSearch, RANK, SCAN_PROJECT};
use find::{TextMatches, TextSearch};
use grep::{Backdrop, PreviewedFile, ProjectSearch};
use line::{SearchLine, SearchMode};
use msg::{AfterSearch, SearchMsg};
use pepe_core::SearchFlags;
use pepe_lib::keymap::Gesture;
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, Fonts, Scale, UiStyle,
        buttons::{FindButton, SearchToggle},
        parts::{FindSpot, FinderSpot},
    },
    keys::Mods,
    text::Phrase,
};
use view::Prompt;

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{
            Area, AreaId, AreaKey, HeldModifiers, OpenCause, Place, PlaceId, Point, Project, Rect,
        },
        views_from_state,
    },
    file_ops::msg::FileOpsEvent,
    search::view::INPUT_LINE,
    status::msg::StatusMsg,
    system::ClipboardRead,
    texts::{
        msg::{JumpCause, TextsEvent},
        view::Decorations,
    },
    widget::field::{Field, FieldOutcome},
};

#[cfg(test)]
pub(crate) use line::ACTS;

const BACKDROP: AreaKey = AreaKey {
    component: ComponentId::Search,
    area: AreaId::Backdrop,
};

const TYPING_DEADLINE: &str = "набор";
const SCROLL_DEADLINE: &str = "движение списка";

/// Что закрытая строка оставляет следующей.
#[derive(Default)]
struct SavedSearch {
    flags: SearchFlags,
    files: FileSearch,
    grep: ProjectSearch,
}

#[derive(Default)]
pub struct Search {
    line: TrackedMap<SearchLine>,
    found: TrackedMap<TextMatches>,
    previewed: TrackedMap<PreviewedFile>,
    /// Есть, пока открыто окошко поиска по проекту.
    backdrop: TrackedMap<Backdrop>,
    saved: SavedSearch,
    /// Проект, о котором `saved`.
    root: Option<PathBuf>,
    /// Сколько строк открыто за всё время.
    opened: u64,
}

views_from_state! { Search {
    line: SearchLine[id: ()] => {
        Prompt(id),
        Area(AreaKey { component: ComponentId::Search, area: AreaId::InputLine }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Search, area: AreaId::InputLine }, .. })
            = PlaceId::self_placed(INPUT_LINE),
    }
    found: TextMatches[path: PathBuf] => { Decorations((ComponentId::Search, path)) }
    backdrop: Backdrop[id: ()] => {
        Area(BACKDROP),
        Place(PlaceId { area: BACKDROP, parent: BACKDROP }),
    }
    previewed: PreviewedFile[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Texts, area: AreaId::Text(path) }, parent: INPUT_LINE }),
    }
} }

/// Открытие и закрытие.
impl Search {
    /// Строка вместо открытой, клавиши - ей.
    fn open(
        &mut self,
        cause: OpenCause,
        (text, with): (String, Option<String>),
        of: SearchMode,
        cx: &mut Cx<Self>,
    ) {
        self.opened += 1;
        let flags = self.line.get(&()).map_or(self.saved.flags, |it| it.flags);
        let line = SearchLine::new((self.opened, cause), text, with, flags, of);
        let again = matches!(line.mode, SearchMode::Find(_));
        if matches!(line.mode, SearchMode::Grep(_)) {
            self.backdrop.insert((), Backdrop, cx);
        }
        match self.line.insert((), line, cx) {
            // Найденное стоит, пока ищут заново.
            Some(SearchLine {
                mode: SearchMode::Find(_),
                ..
            }) if again => {}
            Some(former) => self.close_and_keep(former, cx),
            None => {}
        }
        cx.focus(INPUT_LINE);
    }

    /// Открытая строка закрыта.
    fn close(&mut self, cx: &mut Cx<Self>) {
        if let Some(line) = self.line.remove(&(), cx) {
            self.close_and_keep(line, cx);
        }
    }

    /// Работы закрытой строки не нужны, нужное следующей - остаётся.
    fn close_and_keep(&mut self, line: SearchLine, cx: &mut Cx<Self>) {
        self.saved.flags = line.flags;
        match line.mode {
            SearchMode::Find(_) => {
                cx.cancel(find::FIND);
                for path in self.found.ids() {
                    self.found.remove(&path, cx);
                }
            }
            SearchMode::File(files) => {
                cx.cancel(RANK);
                self.saved.files = files;
            }
            SearchMode::Grep(grep) => {
                self.backdrop.remove(&(), cx);
                self.close_project_search(*grep, cx);
            }
        }
    }

    /// Что остаётся после паники.
    fn state_after_panic(&self) -> SavedSearch {
        let line = self.line.get(&());
        let files = match line.map(|line| &line.mode) {
            Some(SearchMode::File(files)) => files,
            _ => &self.saved.files,
        };

        SavedSearch {
            flags: line.map_or(self.saved.flags, |line| line.flags),
            files: files.without_results(),
            ..SavedSearch::default()
        }
    }

    /// Проект другой: строка закрыта, файлы и найденное прежнего забыты.
    fn forget_project(&mut self, cx: &mut Cx<Self>) {
        self.close(cx);
        cx.cancel(SCAN_PROJECT);
        self.saved = SavedSearch {
            flags: self.saved.flags,
            ..SavedSearch::default()
        };
    }
}

/// Поля и кнопки.
impl Search {
    /// Действие строки или окошка.
    fn act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let Some(line) = self.line.get(&()) else {
            return;
        };
        let (finds, files) = (
            matches!(line.mode, SearchMode::Find(_)),
            matches!(line.mode, SearchMode::File(_)),
        );
        let aside =
            act == KeyAction::ListOpenAside || cx.views().are_modifiers_held(Gesture::Aside.mods());
        match act {
            KeyAction::CommonCancel
            | KeyAction::FindInFile
            | KeyAction::FindProject
            | KeyAction::FindFile => self.close(cx),
            KeyAction::ReplaceInFile | KeyAction::ReplaceProject => self.toggle_replace(cx),
            KeyAction::FindCase => self.toggle(SearchToggle::Case, cx),
            KeyAction::FindWord => self.toggle(SearchToggle::Word, cx),
            KeyAction::FindRegex => self.toggle(SearchToggle::Regex, cx),
            KeyAction::FocusNext | KeyAction::FocusPrev => {
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.replace_focused =
                        line.replacement_field.is_some() && !line.replace_focused;
                }
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound
                if finds =>
            {
                match act {
                    _ if line.replace_focused => self.replace_one(cx),
                    KeyAction::FindSelectFound => self.select_found(cx),
                    _ => self.jump(if aside { -1 } else { 1 }, cx),
                }
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound
                if files =>
            {
                self.open_file(aside, cx);
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound => {
                self.accept(aside, cx)
            }
            KeyAction::FindNext | KeyAction::ListDown if finds => self.jump(1, cx),
            KeyAction::FindPrev | KeyAction::ListUp if finds => self.jump(-1, cx),
            _ if self.step(act, cx) => {}
            _ => self.edit(cx, |field, number, cx| {
                let pasted = move |pasted| SearchMsg::Pasted(number, pasted);

                field.act_with_clipboard(act, pasted, cx)
            }),
        }
    }

    /// Действие списка под строкой; `false` - оно не списка.
    fn step(&mut self, act: KeyAction, cx: &mut Cx<Self>) -> bool {
        let (rows, now) = (self.file_rows(cx), cx.now);
        match self.line.get(&()).map(|line| &line.mode) {
            Some(SearchMode::Grep(_)) => return self.grep_step(act, cx),
            Some(SearchMode::File(files)) => {
                let Some(row) = files.list.step(act, rows, false, |_| false) else {
                    return false;
                };
                if row != files.list.selected()
                    && let Some(line) = self.line.get_mut(&(), cx)
                    && let SearchMode::File(files) = &mut line.mode
                {
                    files.list.select(row, rows, now);
                }
            }
            _ => return false,
        }

        true
    }

    /// Правка поля, у которого клавиши; другое искомое ищется.
    fn edit(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, u64, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        let (number, before) = (line.number, line.query_field.text().to_owned());
        let edited = edit(line.focused_field(), number, cx) == FieldOutcome::Edited;
        // Файлы ранжируются на каждую правку.
        if line.query_field.text() != before || edited && matches!(line.mode, SearchMode::File(_)) {
            self.query_changed(cx);
        }
    }

    /// Искомое другое.
    fn query_changed(&mut self, cx: &mut Cx<Self>) {
        match self.line.get(&()).map(|line| &line.mode) {
            Some(SearchMode::Find(_)) => self.run_search(AfterSearch::Select, cx),
            Some(SearchMode::Grep(_)) => self.schedule_project_search(cx),
            Some(SearchMode::File(_)) => self.rank_files(cx),
            None => {}
        }
    }

    fn toggle(&mut self, switch: SearchToggle, cx: &mut Cx<Self>) {
        if let Some(line) = self.line.get_mut(&(), cx) {
            line.toggle(switch);
            self.query_changed(cx);
        }
    }

    fn toggle_replace(&mut self, cx: &mut Cx<Self>) {
        if let Some(line) = self.line.get_mut(&(), cx) {
            line.toggle_replace();
        }
    }

    /// Указатель в точке `at` - полю `id`.
    fn with_field_at(
        &mut self,
        (id, at): (usize, Point),
        cx: &mut Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let Some((spot, left)) = self.field_layout(id, &cx.views()) else {
            return;
        };
        let by = (cx.fonts(), cx.style().scale);
        if let Some(line) = self.line.get_mut(&(), cx) {
            give(line.field(id), (at.x - left, spot), by);
        }
    }

    /// Нажатие в место `spot`, `clicks`-е подряд.
    fn press(&mut self, at: Point, (hit_spot, clicks): (HitSpot, usize), cx: &mut Cx<Self>) {
        let shift = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|held| held.has(Mods::SHIFT));
        let spot = match hit_spot {
            HitSpot::Finder(spot) => Some(spot),
            _ => None,
        };
        let button = match spot {
            Some(FinderSpot::Find(FindSpot::Button(button))) => Some(button),
            _ => None,
        };
        // Кнопки клавиш не берут: они остаются у поля или у предпросмотра.
        let still = matches!(
            spot,
            Some(
                FinderSpot::Find(FindSpot::Button(_) | FindSpot::Switch(_)) | FinderSpot::Check(_)
            )
        );
        if !still && let Some(grep) = self.grep_mut(cx) {
            grep.focused_preview = None;
        }
        match button {
            Some(FindButton::Close) => return self.close(cx),
            Some(FindButton::Expand) => return self.toggle_replace(cx),
            Some(FindButton::Previous) => return self.jump(-1, cx),
            Some(FindButton::Next) => return self.jump(1, cx),
            Some(FindButton::Replace) => return self.replace_one(cx),
            Some(FindButton::ReplaceAll) if self.grep().is_some() => {
                return self.replace_project(cx);
            }
            Some(FindButton::ReplaceAll) => return self.replace_all(cx),
            None => {}
        }
        match spot {
            Some(FinderSpot::Find(FindSpot::Field(id))) => {
                self.with_field_at((id, at), cx, |field, at, by| {
                    field.press(at, (clicks, shift), by);
                });
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.replace_focused = id == 1;
                }
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Some(FinderSpot::Find(FindSpot::Switch(switch))) => self.toggle(switch, cx),
            Some(FinderSpot::Check(row)) => self.toggle_excluded(row, cx),
            Some(FinderSpot::Line(row)) if self.grep().is_some() => {
                self.press_row(row, (clicks, shift), cx);
            }
            Some(FinderSpot::Line(row)) => {
                if let Some(line) = self.line.get_mut(&(), cx)
                    && let SearchMode::File(files) = &mut line.mode
                {
                    files.list.select_without_scroll(row);
                }
                self.open_file(shift, cx);
            }
            _ => {}
        }
    }

    /// Прочитанное из буфера обмена - строке `number`, если она ещё открыта.
    fn pasted(&mut self, number: u64, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) if self.line.get(&()).is_some_and(|it| it.number == number) => {
                self.edit(cx, |field, _, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                });
            }
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}

impl Component for Search {
    const ID: ComponentId = ComponentId::Search;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
        ViewTypeId::Project,
    ];
    type Msg = SearchMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SearchMsg, cx: &mut Cx<Self>) {
        match msg {
            SearchMsg::Find { cause, replace } => self.open_find(cause, replace, cx),
            SearchMsg::Grep { cause, replace } => self.open_grep(cause, replace, cx),
            SearchMsg::File(cause) => self.open_files(cause, cx),
            SearchMsg::Cancel => self.close(cx),
            SearchMsg::Step { back } => self.jump(if back { -1 } else { 1 }, cx),
            SearchMsg::Found {
                revision,
                then,
                answer,
            } => self.matches_found(revision, then, answer, cx),
            SearchMsg::Replaced { revision, all } => self.replaced(revision, all, cx),
            SearchMsg::FilesListed { root, answer } => self.scan_finished(root, answer, cx),
            SearchMsg::Ranked(answer) => self.ranked(answer, cx),
            SearchMsg::ProjectMatches(answer) => self.results_received(answer, cx),
            SearchMsg::ColorsReceived { path, reply } => self.colors_received(&path, reply, cx),
            SearchMsg::Planned(answer) => self.planned(answer, cx),
            SearchMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
        }
    }

    /// Файл предпросмотра открыт насовсем - окошко закрыто; диск сменился - найденное устарело.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Jumped {
                path,
                cause: JumpCause::SearchResult,
                ..
            }) if self.grep().is_some() && self.previewed.get(path).is_some() => self.close(cx),
            // Список файлов - заново, только если файлы появились или пропали.
            Event::Disk(DiskEvent::Changed { moved, .. }) => {
                self.mark_outdated(cx);
                if !moved.is_empty() {
                    self.files_moved(cx);
                }
            }
            Event::Disk(DiskEvent::ReplaceFinished) => self.replace_finished(cx),
            Event::FileOps(FileOpsEvent::Moved { old, new }) => {
                self.grep_moved((old, new), cx);
                self.files_moved(cx);
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.text_changed(path, cx),
            ViewId::ShownFiles(()) => self.shown_changed(cx),
            ViewId::Project(()) => {
                let root = cx.read::<Project>(&()).cloned();
                if root != self.root {
                    self.root = root;
                    self.forget_project(cx);
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(act, _) => self.act(act, cx),
            Input::Text(text) => self.edit(cx, |field, _, _| field.insert_typed(&text)),
            Input::Close => self.close(cx),
            Input::FocusChild(child) => {
                if let Some(grep) = self.grep_mut(cx) {
                    grep.focused_preview = Some(child);
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => self.press(at, (spot, clicks), cx),
            Input::Drag {
                at,
                spot: HitSpot::Finder(FinderSpot::Find(FindSpot::Field(id))),
                ..
            } => self.with_field_at((id, at), cx, Field::drag_selection),
            Input::Wheel { delta, phase, .. } => self.wheel((delta, phase), cx),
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
        (*area == AreaId::InputLine).then(|| self.point(at, now, views))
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
            AreaId::Backdrop => self.paint_backdrop((style, views), out),
            _ => self.draw(now, (style, views), out),
        }
    }

    /// Поиск по проекту после паузы набора; список плавно прокручивается - кадры.
    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let (list, due) = match &self.line.get(&())?.mode {
            SearchMode::Find(_) => return None,
            SearchMode::File(files) => (&files.list, None),
            SearchMode::Grep(grep) => (&grep.list, grep.due),
        };
        let glide = list.animation_end(now).map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        });

        glide.or(due.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: TYPING_DEADLINE,
        }))
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.run_project_search(cx);
    }

    /// Строка закрыта, найденное забыто; переключатели и файлы проекта остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Self {
            saved: self.state_after_panic(),
            root: self.root.take(),
            opened: self.opened,
            ..Self::default()
        };
    }
}
