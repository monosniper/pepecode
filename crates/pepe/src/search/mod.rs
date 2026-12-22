//! Поиск в тексте активной вкладки, поиск файла по имени и поиск по проекту с предпросмотром;
//! замена. Открыта всегда одна строка поиска. Закрытая оставляет следующей переключатели, список
//! файлов проекта и найденное.

mod files;
mod find;
mod grep;
mod line;
pub mod msg;
mod paint;
mod replace;
pub mod view;

use std::{path::PathBuf, time::Instant};

use files::{FileSearch, RANK_FILES, SCAN_PROJECT};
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

/// Что закрытая строка поиска оставляет следующей.
#[derive(Default)]
struct SavedSearch {
    flags: SearchFlags,
    files: FileSearch,
    grep: ProjectSearch,
}

#[derive(Default)]
pub struct Search {
    line: TrackedMap<SearchLine>,
    text_matches: TrackedMap<TextMatches>,
    previewed: TrackedMap<PreviewedFile>,
    /// Есть, пока открыто окошко поиска по проекту.
    backdrop: TrackedMap<Backdrop>,
    saved: SavedSearch,
    /// Проект, к которому относится `saved`.
    root: Option<PathBuf>,
    /// Сколько строк поиска открыто за всё время: по этому числу они получают номера.
    opened_count: u64,
}

views_from_state! { Search {
    line: SearchLine[id: ()] => {
        Prompt(id),
        Area(AreaKey { component: ComponentId::Search, area: AreaId::InputLine }),
        Place(PlaceId { area: AreaKey { component: ComponentId::Search, area: AreaId::InputLine }, .. })
            = PlaceId::self_placed(INPUT_LINE),
    }
    text_matches: TextMatches[path: PathBuf] => { Decorations((ComponentId::Search, path)) }
    backdrop: Backdrop[id: ()] => {
        Area(BACKDROP),
        Place(PlaceId { area: BACKDROP, parent: BACKDROP }),
    }
    previewed: PreviewedFile[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Texts, area: AreaId::Text(path) }, parent: INPUT_LINE }),
    }
} }

impl Search {
    /// Открывает строку поиска вместо прежней и отдаёт ей фокус.
    fn open(
        &mut self,
        cause: OpenCause,
        (text, replacement): (String, Option<String>),
        mode: SearchMode,
        cx: &mut Cx<Self>,
    ) {
        self.opened_count += 1;
        let flags = self.line.get(&()).map_or(self.saved.flags, |it| it.flags);
        let line = SearchLine::new((self.opened_count, cause), text, replacement, flags, mode);
        let keeps_matches = matches!(line.mode, SearchMode::Find(_));
        if matches!(line.mode, SearchMode::Grep(_)) {
            self.backdrop.insert((), Backdrop, cx);
        }
        match self.line.insert((), line, cx) {
            // Прежние вхождения остаются на экране, пока ищутся новые.
            Some(SearchLine {
                mode: SearchMode::Find(_),
                ..
            }) if keeps_matches => {}
            Some(previous_line) => self.close_and_keep(previous_line, cx),
            None => {}
        }
        cx.focus(INPUT_LINE);
    }

    fn close(&mut self, cx: &mut Cx<Self>) {
        if let Some(line) = self.line.remove(&(), cx) {
            self.close_and_keep(line, cx);
        }
    }

    /// Отменяет работы закрытой строки и сохраняет то, что пригодится следующей.
    fn close_and_keep(&mut self, line: SearchLine, cx: &mut Cx<Self>) {
        self.saved.flags = line.flags;
        match line.mode {
            SearchMode::Find(_) => {
                cx.cancel(find::FIND);
                for path in self.text_matches.ids() {
                    self.text_matches.remove(&path, cx);
                }
            }
            SearchMode::File(files) => {
                cx.cancel(RANK_FILES);
                self.saved.files = files;
            }
            SearchMode::Grep(grep) => {
                self.backdrop.remove(&(), cx);
                self.close_project_search(*grep, cx);
            }
        }
    }

    /// Что сохраняется после паники.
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

    /// Проект сменился: закрывает строку, забывает файлы и найденное прежнего.
    fn forget_project(&mut self, cx: &mut Cx<Self>) {
        self.close(cx);
        cx.cancel(SCAN_PROJECT);
        self.saved = SavedSearch {
            flags: self.saved.flags,
            ..SavedSearch::default()
        };
    }
}

impl Search {
    fn run_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(line) = self.line.get(&()) else {
            return;
        };
        let (is_find, is_file) = (
            matches!(line.mode, SearchMode::Find(_)),
            matches!(line.mode, SearchMode::File(_)),
        );
        let aside = action == KeyAction::ListOpenAside
            || cx.views().are_modifiers_held(Gesture::Aside.mods());
        match action {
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
                if is_find =>
            {
                match action {
                    _ if line.replace_focused => self.replace_one(cx),
                    KeyAction::FindSelectFound => self.select_found(cx),
                    _ => self.jump(if aside { -1 } else { 1 }, cx),
                }
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound
                if is_file =>
            {
                self.open_file(aside, cx);
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound => {
                self.accept_selected(aside, cx)
            }
            KeyAction::FindNext | KeyAction::ListDown if is_find => self.jump(1, cx),
            KeyAction::FindPrev | KeyAction::ListUp if is_find => self.jump(-1, cx),
            _ if self.handle_list_action(action, cx) => {}
            _ => self.edit_field(cx, |field, number, cx| {
                let on_paste = move |pasted| SearchMsg::Pasted(number, pasted);

                field.act_with_clipboard(action, on_paste, cx)
            }),
        }
    }

    /// Исполняет действие списка под строкой. Возвращает, относится ли действие к списку.
    fn handle_list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) -> bool {
        let (rows, now) = (self.file_rows(cx), cx.now);
        match self.line.get(&()).map(|line| &line.mode) {
            Some(SearchMode::Grep(_)) => return self.handle_grep_action(action, cx),
            Some(SearchMode::File(files)) => {
                let Some(row) = files.list.step(action, rows, false, |_| false) else {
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

    /// Правит поле, в котором фокус; если искомое стало другим, ищет его.
    fn edit_field(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, u64, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        let (number, old_query) = (line.number, line.query_field.text().to_owned());
        let is_edited = edit(line.focused_field(), number, cx) == FieldOutcome::Edited;
        // Список файлов составляется заново на каждую правку, даже если текст поля прежний.
        if line.query_field.text() != old_query
            || is_edited && matches!(line.mode, SearchMode::File(_))
        {
            self.query_changed(cx);
        }
    }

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

    /// Вызывает `apply` с полем `id`, точкой в нём и шрифтами, если строка открыта.
    fn with_field_at(
        &mut self,
        (id, at): (usize, Point),
        cx: &mut Cx<Self>,
        apply: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let Some((layout, left)) = self.field_layout(id, &cx.views()) else {
            return;
        };
        let font_metrics = (cx.fonts(), cx.style().scale);
        if let Some(line) = self.line.get_mut(&(), cx) {
            apply(line.field(id), (at.x - left, layout), font_metrics);
        }
    }

    /// Нажатие в место `hit_spot`, `clicks` раз подряд.
    fn press(&mut self, at: Point, (hit_spot, clicks): (HitSpot, usize), cx: &mut Cx<Self>) {
        let is_shift_held = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|modifiers| modifiers.has(Mods::SHIFT));
        let spot = match hit_spot {
            HitSpot::Finder(spot) => Some(spot),
            _ => None,
        };
        let button = match spot {
            Some(FinderSpot::Find(FindSpot::Button(button))) => Some(button),
            _ => None,
        };
        // Кнопки фокуса не берут: он остаётся в поле или в предпросмотре.
        let keeps_focus = matches!(
            spot,
            Some(
                FinderSpot::Find(FindSpot::Button(_) | FindSpot::Switch(_)) | FinderSpot::Check(_)
            )
        );
        if !keeps_focus && let Some(grep) = self.grep_mut(cx) {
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
                self.with_field_at((id, at), cx, |field, pointer, font_metrics| {
                    field.press(pointer, (clicks, is_shift_held), font_metrics);
                });
                if let Some(line) = self.line.get_mut(&(), cx) {
                    line.replace_focused = id == 1;
                }
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Some(FinderSpot::Find(FindSpot::Switch(switch))) => self.toggle(switch, cx),
            Some(FinderSpot::Check(row)) => self.toggle_excluded(row, cx),
            Some(FinderSpot::Line(row)) if self.grep().is_some() => {
                self.press_grep_row(row, (clicks, is_shift_held), cx);
            }
            Some(FinderSpot::Line(row)) => {
                if let Some(line) = self.line.get_mut(&(), cx)
                    && let SearchMode::File(files) = &mut line.mode
                {
                    files.list.select_without_scroll(row);
                }
                self.open_file(is_shift_held, cx);
            }
            _ => {}
        }
    }

    /// Вставляет прочитанное из буфера обмена в строку `number`, если она ещё открыта.
    fn text_pasted(&mut self, number: u64, clipboard: ClipboardRead, cx: &mut Cx<Self>) {
        match clipboard {
            Ok(Some(clip)) if self.line.get(&()).is_some_and(|it| it.number == number) => {
                self.edit_field(cx, |field, _, _| {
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
                then: after,
                answer,
            } => self.matches_found(revision, after, answer, cx),
            SearchMsg::Replaced {
                revision,
                all: replaced_count,
            } => self.replacement_sent(revision, replaced_count, cx),
            SearchMsg::FilesListed { root, answer } => self.scan_finished(root, answer, cx),
            SearchMsg::Ranked(answer) => self.ranking_received(answer, cx),
            SearchMsg::ProjectMatches(answer) => self.results_received(answer, cx),
            SearchMsg::ColorsReceived { path, reply } => self.colors_received(&path, reply, cx),
            SearchMsg::Planned(answer) => self.plan_received(answer, cx),
            SearchMsg::Pasted(number, pasted) => self.text_pasted(number, pasted, cx),
        }
    }

    /// Если файл предпросмотра открыли насовсем, окошко закрывается. Если сменился диск, найденное
    /// устарело.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Texts(TextsEvent::Jumped {
                path,
                cause: JumpCause::SearchResult,
                ..
            }) if self.grep().is_some() && self.previewed.get(path).is_some() => self.close(cx),
            // Список файлов читается заново, только если какие-то появились или пропали.
            Event::Disk(DiskEvent::Changed { moved, .. }) => {
                self.mark_outdated(cx);
                if !moved.is_empty() {
                    self.files_moved(cx);
                }
            }
            Event::Disk(DiskEvent::ReplaceFinished) => self.replace_finished(cx),
            Event::FileOps(FileOpsEvent::Moved { old, new }) => {
                self.move_grep_paths((old, new), cx);
                self.files_moved(cx);
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => self.text_changed(path, cx),
            ViewId::ShownFiles(()) => self.shown_files_changed(cx),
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
            Input::Action(action, _) => self.run_action(action, cx),
            Input::Text(text) => self.edit_field(cx, |field, _, _| field.insert_typed(&text)),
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
        (*area == AreaId::InputLine).then(|| self.hit_info_at(at, now, views))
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

    /// Когда начать поиск по проекту после паузы в наборе или нарисовать следующий кадр плавной
    /// прокрутки списка.
    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let (list, search_deadline) = match &self.line.get(&())?.mode {
            SearchMode::Find(_) => return None,
            SearchMode::File(files) => (&files.list, None),
            SearchMode::Grep(grep) => (&grep.list, grep.search_deadline),
        };
        let scroll = list.animation_end(now).map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        });

        scroll.or(search_deadline.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: TYPING_DEADLINE,
        }))
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.run_project_search(cx);
    }

    /// Закрывает строку и забывает найденное; переключатели и файлы проекта остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Self {
            saved: self.state_after_panic(),
            root: self.root.take(),
            opened_count: self.opened_count,
            ..Self::default()
        };
    }
}
