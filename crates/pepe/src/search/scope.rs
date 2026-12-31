//! Где искать по проекту: весь проект или директория, маска файла, библиотеки, недавние маски и
//! директории.
//! Поля строки параметров правятся здесь; их списки - в `scope_list`.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use pepe_core::visible_path;

use pepe_lib::{
    infra::util::path_after_move,
    search::scope::{ANY_FILE, FileMask, InvalidMask, ScopeDirectory, SearchScope, directory_path},
};
use pepe_ui::{
    draw::parts::{DIRECTORY_FIELD, MASK_FIELD, REPLACE_FIELD, ScopeSpot, ScopeView},
    text::{Phrase, UiText, shown, t},
};

use super::{
    Search,
    msg::{GrepStart, SearchMsg},
    paint,
    scope_list::ListKind,
    view::{MAX_RECENT_SCOPES, RecentScopes, RecentScopesView},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader,
        input::KeyAction,
        view::Project,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::active_text_area,
    widget::{field::Field, with_measuring_pen},
};

pub(super) const CHECK_DIRECTORY: RequestSlot = RequestSlot::new("scope-dir");

/// Строка параметров окошка поиска по проекту.
pub(super) struct ScopeFields {
    /// Ищут в директории, а не во всём проекте.
    pub(super) is_directory: bool,
    pub(super) directory_field: Field,
    /// Выбранная директория, путь от корня проекта. В поле бывает набрано другое.
    directory: PathBuf,
    /// Набранной директории в проекте нет.
    is_directory_wrong: bool,
    is_nested: bool,
    pub(super) mask_field: Field,
    /// Ищут и в библиотеках.
    pub(super) has_vendor: bool,
    /// Номер поля с фокусом; `None` - фокус в искомом или замене.
    pub(super) focus: Option<usize>,
}

/// Поле маски, в которой все файлы.
fn any_file_field() -> Field {
    let mut field = Field::new(ANY_FILE);
    field.place(0, false);

    field
}

impl Default for ScopeFields {
    fn default() -> Self {
        ScopeFields {
            is_directory: false,
            directory_field: Field::new(""),
            directory: PathBuf::new(),
            is_directory_wrong: false,
            is_nested: true,
            mask_field: any_file_field(),
            has_vendor: false,
            focus: None,
        }
    }
}

impl ScopeFields {
    pub(super) fn directory(&self) -> &Path {
        &self.directory
    }

    fn mask(&self) -> Result<Option<FileMask>, InvalidMask> {
        FileMask::parse(self.mask_field.text())
    }

    fn scope_directory(&self) -> Option<ScopeDirectory> {
        // Корень с вложенными - это весь проект.
        let is_narrowed = !self.directory.as_os_str().is_empty() || !self.is_nested;

        (self.is_directory && is_narrowed).then(|| ScopeDirectory {
            path: self.directory.clone(),
            is_nested: self.is_nested,
        })
    }

    /// Область, в которой ищут; ошибка - маска не разобрана.
    pub(super) fn scope(&self) -> Result<SearchScope, InvalidMask> {
        Ok(SearchScope {
            directory: self.scope_directory(),
            mask: self.mask()?,
            has_vendor: self.has_vendor,
        })
    }

    /// Действующая маска; пустая - её нет или в ней ошибка.
    pub(super) fn active_mask(&self) -> String {
        let mask = self.mask().ok().flatten();

        mask.map_or(String::new(), |mask| mask.text().to_owned())
    }

    /// Надпись плашки; пустая - поиск не сужен.
    pub(super) fn summary(&self) -> String {
        let directory = self.scope_directory();
        let path = (directory.as_ref()).map(|directory| visible_path(&directory.path));

        Phrase::SearchScope {
            directory: path.map(|path| (shown(path), self.is_nested)),
            mask: shown(self.active_mask()),
        }
        .to_string()
    }

    /// Почему поиск не идёт.
    pub(super) fn error_text(&self) -> Option<&'static str> {
        match self.mask() {
            Err(InvalidMask) => Some(t(UiText::WrongMask)),
            Ok(_) => {
                (self.is_directory && self.is_directory_wrong).then(|| t(UiText::NoSuchDirectory))
            }
        }
    }

    /// Набрана не та директория, в которой искали: заменять ещё рано.
    pub(super) fn has_unchosen_directory(&self, root: &Path) -> bool {
        let text = self.directory_field.text();
        // Имя, в котором не все знаки видны, в поле записано не так, как на диске.
        let is_chosen = text == visible_path(&self.directory).text
            || directory_path(text, root).as_ref() == Some(&self.directory);

        self.is_directory && !is_chosen
    }

    pub(super) fn view(&self) -> ScopeView<'_> {
        ScopeView {
            directory: self.is_directory.then(|| self.directory_field.input()),
            is_directory_wrong: self.is_directory_wrong,
            is_nested: self.is_nested,
            mask: self.mask_field.input(),
            is_mask_wrong: self.mask().is_err(),
            has_vendor: self.has_vendor,
            focus: self.focus,
        }
    }

    fn field_mut(&mut self, id: usize) -> &mut Field {
        match id {
            DIRECTORY_FIELD => &mut self.directory_field,
            _ => &mut self.mask_field,
        }
    }

    fn set_directory(&mut self, directory: PathBuf) {
        self.directory_field = Field::new(visible_path(&directory).text);
        self.directory_field.place(0, false);
        (self.directory, self.is_directory_wrong) = (directory, false);
    }

    /// Стёртая маска - все файлы.
    fn settle_mask(&mut self) {
        if self.mask() == Ok(None) {
            self.mask_field = any_file_field();
        }
    }

    /// Что остаётся закрытому окошку: набранное, но не выбранное забыто.
    pub(super) fn settle(&mut self) {
        self.set_directory(self.directory.clone());
        self.settle_mask();
        self.focus = None;
    }

    /// Окошко открывают для `start`.
    pub(super) fn start(&mut self, start: GrepStart) {
        self.focus = None;
        match start {
            GrepStart::Remembered => {}
            GrepStart::WholeProject => self.is_directory = false,
            GrepStart::Directory(directory) => {
                self.set_directory(directory);
                (self.is_directory, self.is_nested) = (true, true);
            }
        }
    }

    /// Путь `old` стал `new` (оба от корня проекта).
    fn move_directory(&mut self, (old, new): (&Path, &Path)) {
        if let Some(directory) = path_after_move(&self.directory, old, new) {
            self.set_directory(directory);
        }
    }
}

impl ComputeView<RecentScopes> for RecentScopesView {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> RecentScopesView {
        self.clone()
    }
}

/// Ставит `text` первым среди недавних.
fn promote(recent: &mut Vec<String>, text: String) {
    recent.retain(|other| *other != text);
    recent.insert(0, text);
    recent.truncate(MAX_RECENT_SCOPES);
}

impl Search {
    pub(super) fn scope_fields(&self) -> Option<&ScopeFields> {
        self.grep().map(|(_, grep)| &grep.scope)
    }

    pub(super) fn scope_fields_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut ScopeFields> {
        self.grep_mut(cx).map(|grep| &mut grep.scope)
    }

    /// Поле строки параметров, в котором фокус.
    fn scope_focus(&self) -> Option<usize> {
        self.scope_fields().and_then(|scope| scope.focus)
    }

    /// Действие строки параметров. Возвращает, относится ли оно к ней.
    pub(super) fn run_scope_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) -> bool {
        if self.scope_fields().is_none() {
            return false;
        }
        match action {
            KeyAction::FindDirectory => self.step_directory(cx),
            KeyAction::FindMask => self.step_mask(cx),
            KeyAction::FocusNext if self.complete_directory(cx) => {}
            KeyAction::FocusNext => self.focus_neighbour(1, cx),
            KeyAction::FocusPrev => self.focus_neighbour(-1, cx),
            _ if self.run_list_action(action, cx) => {}
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound
                if self.scope_focus().is_some() =>
            {
                self.submit_scope_field(cx);
            }
            KeyAction::ListDown if self.scope_focus().is_some() => {
                let kind = match self.scope_focus() {
                    Some(DIRECTORY_FIELD) => ListKind::Directories,
                    _ => ListKind::Masks,
                };
                self.open_scope_list(kind, cx);
            }
            KeyAction::ListUp | KeyAction::ListPageUp | KeyAction::ListPageDown => {
                return self.scope_focus().is_some();
            }
            _ => return false,
        }

        true
    }

    /// Alt+D: ищет в директории и ставит фокус в её поле, а если он уже там - ищет во всём проекте.
    fn step_directory(&mut self, cx: &mut Cx<Self>) {
        match self.scope_focus() {
            Some(DIRECTORY_FIELD) => self.search_whole_project(cx),
            _ => self.search_in_directory(cx),
        }
    }

    /// Alt+K: ставит фокус в поле маски, а если он уже там - сбрасывает маску и уводит его.
    fn step_mask(&mut self, cx: &mut Cx<Self>) {
        match self.scope_focus() {
            Some(MASK_FIELD) => {
                self.focus_scope_field(None, cx);
                self.reset_mask(cx);
                self.schedule_project_search(cx);
            }
            _ => self.focus_scope_field(Some(MASK_FIELD), cx),
        }
    }

    fn search_whole_project(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(CHECK_DIRECTORY);
        self.close_scope_list(cx);
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.settle();
            scope.is_directory = false;
        }
        self.schedule_project_search(cx);
    }

    fn search_in_directory(&mut self, cx: &mut Cx<Self>) {
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.is_directory = true;
        }
        self.focus_scope_field(Some(DIRECTORY_FIELD), cx);
        self.open_scope_list(ListKind::Directories, cx);
        self.schedule_project_search(cx);
    }

    /// Возвращает маску всех файлов; прежняя остаётся в недавних.
    fn reset_mask(&mut self, cx: &mut Cx<Self>) {
        self.remember_current_mask(cx);
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.mask_field = any_file_field();
        }
    }

    /// Нажатие в часть строки параметров или в плашку.
    pub(super) fn press_scope(&mut self, spot: ScopeSpot, cx: &mut Cx<Self>) {
        match spot {
            ScopeSpot::Project => self.search_whole_project(cx),
            ScopeSpot::Directory => self.search_in_directory(cx),
            ScopeSpot::DirectoryTree => {
                self.focus_scope_field(Some(DIRECTORY_FIELD), cx);
                self.toggle_scope_list(ListKind::Tree, cx);
            }
            ScopeSpot::Nested => {
                self.close_scope_list(cx);
                if let Some(scope) = self.scope_fields_mut(cx) {
                    scope.is_nested = !scope.is_nested;
                }
                self.schedule_project_search(cx);
            }
            ScopeSpot::RecentMasks => {
                self.focus_scope_field(Some(MASK_FIELD), cx);
                self.toggle_scope_list(ListKind::Masks, cx);
            }
            ScopeSpot::Vendor => {
                self.close_scope_list(cx);
                if let Some(scope) = self.scope_fields_mut(cx) {
                    scope.has_vendor = !scope.has_vendor;
                }
                self.schedule_project_search(cx);
            }
            ScopeSpot::Reset => {
                self.reset_mask(cx);
                self.search_whole_project(cx);
            }
            // Строки списка лежат в своей области.
            ScopeSpot::Row(_) | ScopeSpot::RowArrow(_) => {}
        }
    }

    /// Ставит фокус в поле `field` строки параметров; `None` - фокус ушёл из неё. Прежнее поле
    /// отдаёт набранное.
    pub(super) fn focus_scope_field(&mut self, field: Option<usize>, cx: &mut Cx<Self>) {
        let previous_field = self.scope_focus();
        if previous_field == field {
            return;
        }
        self.close_scope_list(cx);
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.focus = field;
            // Без фокуса поле показывает начало текста, а с фокусом набранное заменяет прежнее.
            if let Some(id) = previous_field {
                scope.field_mut(id).place(0, false);
            }
            if let Some(id) = field {
                let field = scope.field_mut(id);
                field.select(0, field.text().chars().count());
            }
        }
        match previous_field {
            Some(DIRECTORY_FIELD) => self.apply_typed_directory(cx),
            Some(_) => {
                self.remember_current_mask(cx);
                if let Some(scope) = self.scope_fields_mut(cx) {
                    scope.settle_mask();
                }
            }
            None => {}
        }
    }

    /// Tab и Shift+Tab: искомое, замена, директория, маска по кругу, кроме полей, которых не видно.
    fn focus_neighbour(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some((line, grep)) = self.grep() else {
            return;
        };
        let area = active_text_area(&cx.views());
        let fields: Vec<usize> = with_measuring_pen(cx.style(), cx.fonts(), |painter| {
            let layout = paint::grep_layout(painter, area, (line, grep));
            let fields = [0, 1, DIRECTORY_FIELD, MASK_FIELD].into_iter();

            fields.filter(|id| layout.is_field_shown(*id)).collect()
        });
        let current = fields
            .iter()
            .position(|&id| id == line.focused_id())
            .unwrap_or(0);
        let next = (current as isize + step).rem_euclid(fields.len() as isize);
        self.focus_field(fields[next as usize], cx);
    }

    /// Ставит фокус в поле `id` окошка.
    pub(super) fn focus_field(&mut self, id: usize, cx: &mut Cx<Self>) {
        self.focus_scope_field(Some(id).filter(|&id| id >= DIRECTORY_FIELD), cx);
        if let Some(line) = self.line.get_mut(&(), cx) {
            line.replace_focused = id == REPLACE_FIELD;
        }
    }

    /// Tab в поле директории дополняет путь. `false` - дополнять нечего, и Tab идёт дальше.
    fn complete_directory(&mut self, cx: &mut Cx<Self>) -> bool {
        let Some(scope) = self
            .scope_fields()
            .filter(|it| it.focus == Some(DIRECTORY_FIELD))
        else {
            return false;
        };
        let typed_text = scope.directory_field.text();
        let Some(completed) = self.directories.completed(typed_text) else {
            let is_started = !typed_text.is_empty() && !typed_text.ends_with('/');
            let has_variants = !self.directories.completions(typed_text).is_empty();

            return is_started && has_variants && !self.directories.contains(typed_text);
        };
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.directory_field.set(completed);
        }
        self.directory_edited(cx);

        true
    }

    /// Набранное в поле `id` строки параметров изменилось.
    pub(super) fn scope_field_edited(&mut self, id: usize, cx: &mut Cx<Self>) {
        match id {
            DIRECTORY_FIELD => self.directory_edited(cx),
            _ => {
                self.close_scope_list(cx);
                self.schedule_project_search(cx);
            }
        }
    }

    fn directory_edited(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(CHECK_DIRECTORY);
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.is_directory_wrong = false;
        }
        self.open_scope_list(ListKind::Directories, cx);
    }

    /// Enter без выбранной строки списка: набранное в поле принято, фокус возвращается к искомому.
    fn submit_scope_field(&mut self, cx: &mut Cx<Self>) {
        self.focus_field(0, cx);
    }

    /// Ищет в набранной директории. Прежняя остаётся, пока не ясно, что набранная есть.
    fn apply_typed_directory(&mut self, cx: &mut Cx<Self>) {
        let Some((root, scope)) = cx.read::<Project>(&()).zip(self.scope_fields()) else {
            return;
        };
        if !scope.has_unchosen_directory(root) {
            return self.settle_directory(cx);
        }
        let Some(directory) = directory_path(scope.directory_field.text(), root) else {
            return self.refuse_directory(cx);
        };
        let is_listed = (directory.to_str()).is_some_and(|path| self.directories.contains(path));
        if is_listed || directory.as_os_str().is_empty() {
            return self.choose_directory(directory, cx);
        }
        // Директории, которые git не видит, в списке не стоят.
        let path = root.join(&directory);
        let query = Query::new(WorkQueue::Reads, move |system| system.is_dir(&path));
        cx.query(query.in_slot(CHECK_DIRECTORY), move |answer| {
            SearchMsg::DirectoryChecked {
                directory: directory.clone(),
                answer,
            }
        });
    }

    /// Набрана выбранная директория: лишние `/` из поля пропадают.
    fn settle_directory(&mut self, cx: &mut Cx<Self>) {
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.set_directory(scope.directory.clone());
        }
    }

    fn refuse_directory(&mut self, cx: &mut Cx<Self>) {
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.is_directory_wrong = true;
        }
    }

    pub(super) fn directory_checked(
        &mut self,
        directory: PathBuf,
        answer: Answer<bool>,
        cx: &mut Cx<Self>,
    ) {
        match answer {
            Answer::Fresh(true) | Answer::Cached(true) => self.choose_directory(directory, cx),
            _ => self.refuse_directory(cx),
        }
    }

    /// Ищет в директории `directory`.
    pub(super) fn choose_directory(&mut self, directory: PathBuf, cx: &mut Cx<Self>) {
        cx.cancel(CHECK_DIRECTORY);
        self.remember_directory(&directory, cx);
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.set_directory(directory);
            scope.is_directory = true;
        }
        self.schedule_project_search(cx);
    }

    /// Ищет по маске `mask`.
    pub(super) fn choose_mask(&mut self, mask: String, cx: &mut Cx<Self>) {
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.mask_field.set(mask);
            scope.mask_field.place(0, false);
        }
        self.remember_current_mask(cx);
        self.schedule_project_search(cx);
    }

    pub(super) fn remember_directory(&mut self, directory: &Path, cx: &mut Cx<Self>) {
        if let Some(path) = directory.to_str().filter(|path| !path.is_empty()) {
            promote(&mut self.recent_scopes.get_mut(cx).directories, path.into());
        }
    }

    /// Ставит маску `mask` первой среди недавних; пустую не помнит.
    pub(super) fn remember_mask(&mut self, mask: &str, cx: &mut Cx<Self>) {
        if !mask.is_empty() {
            promote(&mut self.recent_scopes.get_mut(cx).masks, mask.into());
        }
    }

    fn remember_current_mask(&mut self, cx: &mut Cx<Self>) {
        let mask = (self.scope_fields()).map_or(String::new(), ScopeFields::active_mask);
        self.remember_mask(&mask, cx);
    }

    /// Возвращает недавние прошлого сеанса; те, что уже появились в этом, стоят раньше.
    pub(super) fn restore_recent_scopes(&mut self, saved: RecentScopesView, cx: &mut Cx<Self>) {
        let recent = self.recent_scopes.get_mut(cx);
        let extend = |recent: &mut Vec<String>, saved: Vec<String>| {
            for text in saved {
                if !recent.contains(&text) && recent.len() < MAX_RECENT_SCOPES {
                    recent.push(text);
                }
            }
        };
        // Все файлы стоят в списке масок и без недавних.
        let is_mask = |text: &String| matches!(FileMask::parse(text), Ok(Some(_)));
        extend(
            &mut recent.masks,
            saved.masks.into_iter().filter(is_mask).collect(),
        );
        extend(&mut recent.directories, saved.directories);
    }

    /// Путь `old` стал `new`: выбранная и недавние директории переезжают вместе с ним.
    pub(super) fn move_scopes(&mut self, (old, new): (&Path, &Path), cx: &mut Cx<Self>) {
        let root = self.root.clone().unwrap_or_default();
        let (Ok(old), Ok(new)) = (old.strip_prefix(&root), new.strip_prefix(&root)) else {
            return;
        };
        self.saved_search.grep.scope.move_directory((old, new));
        if let Some(scope) = self.scope_fields_mut(cx) {
            scope.move_directory((old, new));
        }
        let directories = &mut self.recent_scopes.get_mut(cx).directories;
        // Под новым именем директория могла там уже стоять: остаётся та, что искали позже. Имя не в
        // UTF-8 набрать нельзя, и директория под ним уходит.
        let mut known = BTreeSet::new();
        directories.retain_mut(|directory| {
            if let Some(path) = path_after_move(Path::new(directory), old, new) {
                let Some(path) = path.to_str() else {
                    return false;
                };
                *directory = path.to_owned();
            }

            known.insert(directory.clone())
        });
    }
}
