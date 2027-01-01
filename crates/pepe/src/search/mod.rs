//! Поиск в тексте активной вкладки, поиск файла и символа по имени и поиск по проекту с
//! предпросмотром; замена. Открыта всегда одна строка поиска. Закрытая оставляет следующей переключатели, список
//! файлов проекта и найденное.

mod file_symbols;
mod files;
mod find;
mod grep;
mod line;
pub mod msg;
mod paint;
mod replace;
mod scope;
mod scope_list;
mod symbols;
pub mod view;

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use files::{FileSearch, RANK_FILES, SCAN_PROJECT};
use find::{TextMatches, TextSearch};
use grep::{Backdrop, PreviewedFile, ProjectSearch};
use line::{SearchLine, SearchMode, StartQuery};
use msg::{AfterSearch, SearchMsg};
use pepe_core::{SearchFlags, Snapshot};
use pepe_lib::{keymap::Gesture, search::directories::ProjectDirectories};
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, Fonts, Scale, UiStyle,
        buttons::{FindButton, SearchToggle},
        parts::{DIRECTORY_FIELD, FindSpot, FinderSpot},
    },
    keys::Mods,
    text::UiText,
};
use scope_list::{ListKind, ScopeList};
use symbols::SYMBOL_TARGET;
use view::{Prompt, RecentScopes, RecentScopesView, SCOPE_LIST};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, TrackedValue, ViewId,
        ViewReader, ViewTypeId,
        input::{Button, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{
            Area, AreaId, AreaKey, HeldModifiers, OpenCause, Place, PlaceId, Point, Project, Rect,
        },
        views_from_state,
    },
    file_ops::msg::FileOpsEvent,
    search::view::INPUT_LINE,
    system::ClipboardRead,
    texts::{
        msg::{JumpCause, TextsEvent},
        view::{Decorations, Text, TextView},
    },
    widget::{
        field::{Field, FieldOutcome},
        list::Rows,
    },
};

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
    previewed_file: TrackedMap<PreviewedFile>,
    /// Есть, пока открыто окошко поиска по проекту.
    backdrop: TrackedMap<Backdrop>,
    /// Открытый список под полем строки параметров.
    scope_list: TrackedMap<ScopeList>,
    recent_scopes: TrackedValue<RecentScopesView>,
    /// Директории проекта, прочитанные последний раз.
    directories: Arc<ProjectDirectories>,
    saved_search: SavedSearch,
    /// Идёт замена по проекту: она продолжается и при закрытом окошке.
    is_replacing: bool,
    /// Проект, к которому относится `saved_search`.
    root: Option<PathBuf>,
    /// Сколько строк поиска открыто за всё время: по этому числу они получают номера.
    opened_count: u64,
    /// Несохранённые тексты и их ревизии, в которых искали по проекту последний раз.
    searched_edits: BTreeMap<PathBuf, u64>,
}

/// Снимки открытых текстов: поиск и замена по проекту смотрят в них вместо диска.
fn open_texts(cx: &Cx<Search>) -> HashMap<PathBuf, Snapshot> {
    let open_texts = cx.ids::<Text>().filter_map(|path| {
        let text = cx.read::<Text>(path)?;

        text.is_supported
            .then(|| (path.clone(), text.snapshot.clone()))
    });

    open_texts.collect()
}

/// Ревизия текста `path`, если в нём есть несохранённые правки.
fn edited_revision(path: &PathBuf, cx: &Cx<Search>) -> Option<u64> {
    let text = cx.read::<Text>(path).filter(|text| text.is_dirty);

    text.map(TextView::revision)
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
    scope_list: ScopeList[id: ()] => {
        Area(SCOPE_LIST),
        Place(PlaceId { area: SCOPE_LIST, parent: SCOPE_LIST }),
    }
    recent_scopes: RecentScopesView[id: ()] => { RecentScopes(id) }
    previewed_file: PreviewedFile[path: PathBuf] => {
        Place(PlaceId { area: AreaKey { component: ComponentId::Texts, area: AreaId::Text(path) }, parent: INPUT_LINE }),
    }
} }

impl Search {
    /// Открывает строку поиска вместо прежней и отдаёт ей фокус.
    fn open(
        &mut self,
        cause: OpenCause,
        (query, replacement): (StartQuery, Option<String>),
        mode: SearchMode,
        cx: &mut Cx<Self>,
    ) {
        self.opened_count += 1;
        let flags = self
            .line
            .get(&())
            .map_or(self.saved_search.flags, |it| it.flags);
        let line = SearchLine::new((self.opened_count, cause), query, replacement, flags, mode);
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
        self.saved_search.flags = line.flags;
        match line.mode {
            SearchMode::Find(_) => {
                cx.cancel(find::FIND);
                for path in self.text_matches.ids() {
                    self.text_matches.remove(&path, cx);
                }
            }
            SearchMode::File(files) => {
                cx.cancel(RANK_FILES);
                self.saved_search.files = files;
            }
            SearchMode::Symbol(symbols) => symbols.cancel(cx),
            SearchMode::FileSymbol(_) => {}
            SearchMode::Grep(grep) => {
                self.close_scope_list(cx);
                self.remember_mask(&grep.scope.active_mask(), cx);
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
            _ => &self.saved_search.files,
        };

        SavedSearch {
            flags: line.map_or(self.saved_search.flags, |line| line.flags),
            files: files.without_results(),
            ..SavedSearch::default()
        }
    }

    /// Проект сменился: закрывает строку, забывает файлы и найденное прежнего.
    fn forget_project(&mut self, cx: &mut Cx<Self>) {
        self.close(cx);
        cx.cancel(SCAN_PROJECT);
        cx.cancel(SYMBOL_TARGET);
        self.saved_search = SavedSearch {
            flags: self.saved_search.flags,
            ..SavedSearch::default()
        };
        *self.recent_scopes.get_mut(cx) = RecentScopesView::default();
        self.directories = Arc::default();
    }
}

impl Search {
    fn run_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(line) = self.line.get(&()) else {
            return;
        };
        // Файлы найденного есть только у поиска по проекту, в остальных строках это шаг по списку.
        let action = match (action, &line.mode) {
            (_, SearchMode::Grep(_)) => action,
            (KeyAction::FindNextFile, _) => KeyAction::ListDown,
            (KeyAction::FindPrevFile, _) => KeyAction::ListUp,
            _ => action,
        };
        let is_replace_focused = line.replace_focused;
        let (is_find, is_by_name) = (
            matches!(line.mode, SearchMode::Find(_)),
            line.mode.name_list().is_some(),
        );
        let is_aside = action == KeyAction::ListOpenAside
            || cx.views().are_modifiers_held(Gesture::Aside.mods());
        if self.run_scope_action(action, cx) {
            return;
        }
        match action {
            KeyAction::CommonCancel
            | KeyAction::FindInFile
            | KeyAction::FindProject
            | KeyAction::FindFile
            | KeyAction::FindSymbol
            | KeyAction::FindSymbolInFile => self.close(cx),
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
                    _ if is_replace_focused => self.replace_one(cx),
                    KeyAction::FindSelectFound => self.select_found(cx),
                    _ => self.jump(if is_aside { -1 } else { 1 }, cx),
                }
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound
                if is_by_name =>
            {
                self.open_named(is_aside, cx);
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound => {
                self.accept_selected(is_aside, cx)
            }
            KeyAction::FindOpen => self.open_selected(is_aside, cx),
            KeyAction::FindNextFile => self.step_file(1, cx),
            KeyAction::FindPrevFile => self.step_file(-1, cx),
            KeyAction::FindNext | KeyAction::ListDown if is_find => self.jump(1, cx),
            KeyAction::FindPrev | KeyAction::ListUp if is_find => self.jump(-1, cx),
            _ if self.handle_list_action(action, cx) => {}
            _ => self.edit_field(cx, |field, (number, id), cx| {
                let on_paste = move |clipboard| SearchMsg::Pasted {
                    number,
                    field: id,
                    clipboard,
                };

                field.act_with_clipboard(action, on_paste, cx)
            }),
        }
    }

    /// Исполняет действие списка под строкой. Возвращает, относится ли действие к списку.
    fn handle_list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) -> bool {
        let (rows, now) = (self.name_rows(cx), cx.now);
        let mode = self.line.get(&()).map(|line| &line.mode);
        if let Some(SearchMode::Grep(_)) = mode {
            return self.handle_grep_action(action, cx);
        }
        let Some((list, ..)) = mode.and_then(SearchMode::name_list) else {
            return false;
        };
        let Some(row) = list.step(action, rows, false, |_| false) else {
            return false;
        };
        if row != list.selected()
            && let Some(line) = self.line.get_mut(&(), cx)
            && let Some(list) = line.mode.name_list_mut()
        {
            list.select(row, rows, now);
        }

        true
    }

    /// Сколько строк в списке окошка поиска по имени и сколько из них видно.
    fn name_rows(&self, cx: &Cx<Self>) -> Rows<'static> {
        let list = self.line.get(&()).and_then(|line| line.mode.name_list());

        Rows::Even {
            count: list.map_or(0, |(_, count, _)| count),
            page: paint::visible_name_rows(cx.style(), &cx.views()),
        }
    }

    /// Открывает выбранное в окошке поиска по имени.
    fn open_named(&mut self, is_aside: bool, cx: &mut Cx<Self>) {
        match self.line.get(&()).map(|line| &line.mode) {
            Some(SearchMode::File(_)) => self.open_file(is_aside, cx),
            Some(SearchMode::Symbol(_)) => self.open_symbol(is_aside, cx),
            Some(SearchMode::FileSymbol(_)) => self.open_file_symbol(is_aside, cx),
            Some(SearchMode::Find(_) | SearchMode::Grep(_)) | None => {}
        }
    }

    /// Правит поле, в котором фокус; если искомое стало другим, ищет его.
    fn edit_field(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, (u64, usize), &mut Cx<Self>) -> FieldOutcome,
    ) {
        if let Some(id) = self.line.get(&()).map(|line| line.focused_id()) {
            self.edit_field_with_id(id, cx, edit);
        }
    }

    /// То же с полем `id`, где бы ни был фокус.
    fn edit_field_with_id(
        &mut self,
        id: usize,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, (u64, usize), &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(line) = self.line.get_mut(&(), cx) else {
            return;
        };
        let number = line.number;
        let old_query = line.query_field.text().to_owned();
        let is_edited = edit(line.field_mut(id), (number, id), cx) == FieldOutcome::Edited;
        if id >= DIRECTORY_FIELD {
            if is_edited {
                self.scope_field_edited(id, cx);
            }
            return;
        }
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
            Some(SearchMode::Symbol(_)) => self.schedule_symbol_search(cx),
            Some(SearchMode::FileSymbol(_)) => self.list_file_symbols(false, cx),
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
        self.focus_scope_field(None, cx);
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
            apply(line.field_mut(id), (at.x - left, layout), font_metrics);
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
        // Набранное в поле директории принимается до кнопки: заменять надо уже в ней.
        match spot {
            Some(FinderSpot::Find(FindSpot::Field(id))) => self.focus_field(id, cx),
            Some(FinderSpot::Scope(_)) => {}
            _ => self.focus_scope_field(None, cx),
        }
        match button {
            Some(FindButton::Close) => return self.close(cx),
            Some(FindButton::Expand) => return self.toggle_replace(cx),
            Some(FindButton::Previous) => return self.jump(-1, cx),
            Some(FindButton::Next) => return self.jump(1, cx),
            Some(FindButton::Replace) => return self.replace_one(cx),
            Some(FindButton::ReplaceAll) if self.grep().is_some() => {
                return self.replace_project(false, cx);
            }
            Some(FindButton::ReplaceAll) => return self.replace_all(cx),
            None => {}
        }
        match spot {
            Some(FinderSpot::Find(FindSpot::Field(id))) => {
                self.with_field_at((id, at), cx, |field, pointer, font_metrics| {
                    field.press(pointer, (clicks, is_shift_held), font_metrics);
                });
                if id == DIRECTORY_FIELD {
                    self.open_scope_list(ListKind::Directories, cx);
                }
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Some(FinderSpot::Scope(spot)) => self.press_scope(spot, cx),
            Some(FinderSpot::Action(action)) => self.run_action(action, cx),
            Some(FinderSpot::Find(FindSpot::Switch(switch))) => self.toggle(switch, cx),
            Some(FinderSpot::Check(row)) => self.toggle_excluded(row, cx),
            Some(FinderSpot::Line(row)) if self.grep().is_some() => {
                self.press_grep_row(row, (clicks, is_shift_held), cx);
            }
            Some(FinderSpot::Line(row)) => {
                if let Some(line) = self.line.get_mut(&(), cx)
                    && let Some(list) = line.mode.name_list_mut()
                {
                    list.select_without_scroll(row);
                }
                self.open_named(is_shift_held, cx);
            }
            _ => {}
        }
    }

    /// Вставляет прочитанное из буфера обмена в поле `id` строки `number`, если она ещё открыта: пока
    /// буфер читался, фокус мог уйти в другое поле.
    fn text_pasted(
        &mut self,
        (number, id): (u64, usize),
        clipboard: ClipboardRead,
        cx: &mut Cx<Self>,
    ) {
        match clipboard {
            Ok(Some(clip)) if self.line.get(&()).is_some_and(|it| it.number == number) => {
                self.edit_field_with_id(id, cx, |field, _, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                });
            }
            Ok(_) => {}
            Err(error) => cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard)),
        }
    }
}

impl Component for Search {
    const ID: ComponentId = ComponentId::Search;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::ShownFiles,
        ViewTypeId::Project,
        ViewTypeId::ServerActivity,
        ViewTypeId::LanguageServer,
        ViewTypeId::FileSymbols,
        ViewTypeId::ParsedTree,
    ];
    type Msg = SearchMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: SearchMsg, cx: &mut Cx<Self>) {
        match msg {
            SearchMsg::Find { cause, replace } => self.open_find(cause, replace, cx),
            SearchMsg::Grep {
                cause,
                replace,
                start,
            } => self.open_grep(cause, (replace, start), cx),
            SearchMsg::File(cause) => self.open_files(cause, cx),
            SearchMsg::FileSymbol(cause) => self.open_file_symbols(cause, cx),
            SearchMsg::Symbol(cause) => self.open_symbols(cause, cx),
            SearchMsg::Cancel => self.close(cx),
            SearchMsg::Step { back } => self.jump(if back { -1 } else { 1 }, cx),
            SearchMsg::Found {
                revision,
                after_search,
                answer,
            } => self.matches_found(revision, after_search, answer, cx),
            SearchMsg::Replaced {
                revision,
                all: replaced_count,
            } => self.replacement_sent(revision, replaced_count, cx),
            SearchMsg::FilesListed { root, answer } => self.scan_finished(root, answer, cx),
            SearchMsg::DirectoriesListed { root, answer } => {
                self.directories_listed(&root, answer, cx)
            }
            SearchMsg::DirectoryChecked { directory, answer } => {
                self.directory_checked(directory, answer, cx)
            }
            SearchMsg::RestoreRecentScopes(saved) => self.restore_recent_scopes(saved, cx),
            SearchMsg::Ranked(answer) => self.ranking_received(answer, cx),
            SearchMsg::ProjectMatches(answer) => self.results_received(answer, cx),
            SearchMsg::ReplaceConfirmed(reply) => self.replace_confirmed(&reply, cx),
            SearchMsg::SymbolsFound(server, reply) => self.symbols_found(server, reply, cx),
            SearchMsg::SymbolLocated(answer) => Self::symbol_located(answer, cx),
            SearchMsg::ColorsReceived { path, reply } => self.colors_received(&path, reply, cx),
            SearchMsg::Planned(answer) => self.plan_received(answer, cx),
            SearchMsg::Pasted {
                number,
                field,
                clipboard,
            } => self.text_pasted((number, field), clipboard, cx),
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
            }) if self.grep().is_some() && self.previewed_file.get(path).is_some() => {
                self.close(cx)
            }
            // Список файлов читается заново, только если какие-то появились или пропали.
            Event::Disk(DiskEvent::Changed {
                created_or_deleted, ..
            }) => {
                self.mark_outdated(cx);
                if !created_or_deleted.is_empty() {
                    self.files_moved(cx);
                }
            }
            Event::Disk(DiskEvent::ReplaceFinished) => self.replace_finished(cx),
            Event::FileOps(FileOpsEvent::Moved { old, new }) => {
                self.move_grep_paths((old, new), cx);
                self.move_scopes((old, new), cx);
                self.files_moved(cx);
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => {
                self.text_changed(path, cx);
                self.searched_text_changed(path, cx);
            }
            ViewId::ShownFiles(()) => self.shown_files_changed(cx),
            ViewId::ServerActivity(_) | ViewId::LanguageServer(_) => {
                self.symbol_servers_changed(cx)
            }
            ViewId::FileSymbols(_) | ViewId::ParsedTree(_) => self.file_symbols_changed(cx),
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

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        if *area == AreaId::ScopeList {
            return self.scope_list_input(input, cx);
        }
        match input {
            Input::Action(action, _) => self.run_action(action, cx),
            Input::Text(text) => self.edit_field(cx, |field, _, _| field.insert_typed(&text)),
            Input::Close => self.close(cx),
            Input::FocusChild(child) => {
                self.focus_scope_field(None, cx);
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
        match area {
            AreaId::InputLine => Some(self.hit_info_at(at, now, views)),
            AreaId::ScopeList => self.scope_list_hit(at, now, views),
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
            AreaId::Backdrop => self.paint_backdrop((style, views), out),
            AreaId::ScopeList => self.paint_scope_list(now, (style, views), out),
            _ => self.draw(now, (style, views), out),
        }
    }

    /// Когда начать поиск по проекту или спросить о символах после паузы в наборе или нарисовать
    /// следующий кадр плавной прокрутки списка.
    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let (list, search_deadline) = match &self.line.get(&())?.mode {
            SearchMode::Find(_) => return None,
            SearchMode::File(files) => (&files.list, None),
            SearchMode::Grep(grep) => (&grep.list, grep.search_deadline),
            SearchMode::Symbol(symbols) => (&symbols.list, symbols.search_deadline),
            SearchMode::FileSymbol(symbols) => (&symbols.list, None),
        };
        let scope_list = self.scope_list.get(&());
        let scope_end = scope_list.and_then(|list| list.animation_end(now));
        let scroll_end = list.animation_end(now).max(scope_end);
        let scroll = scroll_end.map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: SCROLL_DEADLINE,
        });

        let search = search_deadline.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: TYPING_DEADLINE,
        });

        Deadline::nearest([scroll, search])
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.run_project_search(cx);
        self.run_symbol_search(cx);
    }

    /// Закрывает строку и забывает найденное; переключатели, файлы проекта и недавние маски остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Self {
            saved_search: self.state_after_panic(),
            root: self.root.take(),
            opened_count: self.opened_count,
            recent_scopes: std::mem::take(&mut self.recent_scopes),
            ..Self::default()
        };
    }
}
