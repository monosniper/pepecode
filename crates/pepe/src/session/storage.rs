//! Запись и чтение сеанса, места закрытых файлов, аварийная копия после сбоя.

use pepe_core::visible_path;
use pepe_lib::{
    editor::split_tree::{PaneId, Side, SplitTree},
    files::untitled::{free_untitled_path, is_untitled},
    infra::failure::Failure,
    viewers::markdown_page::is_own_page,
};

use pepe_ui::text::shown;

use super::{reviews::OpenReview, *};
use crate::{
    exec::AfterExit,
    search::{
        msg::SearchMsg,
        view::{MAX_RECENT_SCOPES, RecentScopes, RecentScopesView},
    },
    servers::msg::ServersMsg,
};

/// Наименьшая доля панели в сеансе прежнего вида: нулевую долю следующий сеанс не прочтёт.
const MIN_PANE_SHARE: f32 = 0.15;

/// Виды строк о недавних масках и директориях поиска.
const MASK_LINE: &str = "search-mask";
const DIRECTORY_LINE: &str = "search-dir";

/// Что сделать после записи окна и сеанса.
pub(super) enum AfterSave {
    /// Ничего: запись была по сроку.
    Nothing,
    /// Закрыть окно и сделать названное.
    Exit(AfterExit),
    /// Открыть проект с этим корнем.
    OpenProject(PathBuf),
    /// Не писать сеанс запроса на слияние, пока копия просмотра переключается.
    LeaveReview,
}

/// Содержимое файла окна: признак, что оно развёрнуто, или размер. `None`, если размер неизвестен.
fn window_text(window: &WindowView) -> Option<Vec<u8>> {
    (window.width > 0.0).then(|| match window.maximized {
        true => b"maximized".to_vec(),
        false => format!("{} {}", window.width as u32, window.height as u32).into_bytes(),
    })
}

/// Файл сеанса проекта `root` в каталоге состояния.
fn session_file(root: &Path) -> PathBuf {
    Path::new("sessions").join(session_name(root))
}

/// Вид строк о вкладках панели с этим номером.
fn pane_kind(index: usize) -> String {
    match index {
        0 => "tab".to_owned(),
        _ => format!("pane {index}"),
    }
}

/// Помнит ли сеанс файл `path`: страницу редактор пишет заново, когда её просят. Безымянный текст,
/// который не сохранили перед выходом (`is_last`), пропадает вместе с вкладкой.
fn is_remembered(path: &PathBuf, is_last: bool, views: &ViewReader) -> bool {
    let is_dropped = || {
        let text = views.read::<Text>(path).filter(|_| is_untitled(path));

        is_last && text.is_some_and(|text| text.is_dirty)
    };

    !is_own_page(path) && !is_dropped()
}

/// Строки сеанса о виде окна: раскрытые каталоги, вкладки панелей, показанные файлы, дерево
/// разрезов (если панелей несколько) и свёрнута ли панель файлов.
fn layout_lines(views: &ViewReader, is_last: bool) -> Vec<u8> {
    let is_remembered = |path: &PathBuf| is_remembered(path, is_last, views);
    let mut text = Vec::new();
    for dir in views.read::<ExpandedFolders>(&()).into_iter().flatten() {
        text.extend(entry("dir", dir));
    }
    let tabs = views.read::<Tabs>(&());
    for (index, pane) in tabs.iter().flat_map(|tabs| &tabs.panes).enumerate() {
        let kind = pane_kind(index);
        let paths = pane.tabs.iter().filter(|path| is_remembered(path));
        text.extend(paths.flat_map(|path| entry(&kind, path)));
    }
    if let Some(shown_files) = views.read::<ShownFiles>(&()) {
        let (active, inactive) = (shown_files.active().into_iter(), shown_files.inactive());
        let active = active.filter(|path| is_remembered(path));
        text.extend(active.flat_map(|path| entry("shown", path)));
        let inactive = inactive.filter(|path| is_remembered(path));
        text.extend(inactive.flat_map(|path| entry("other", path)));
    }
    if let Some(tabs) = tabs.filter(|tabs| tabs.panes.len() > 1) {
        text.extend(format!("splits {}\n", tabs.splits.to_text()).into_bytes());
    }
    let panel_width = views.read::<FilesPanelWidth>(&());
    if panel_width.is_some_and(|width| *width == 0.0) {
        text.extend(b"hidden\n");
    }

    text
}

/// Строки сеанса о недавних масках и директориях поиска, новые первыми.
fn scope_lines(views: &ViewReader) -> Vec<u8> {
    let Some(recent) = views.read::<RecentScopes>(&()) else {
        return Vec::new();
    };
    let masks = recent.masks.iter().map(|mask| (MASK_LINE, mask));
    let directories = recent.directories.iter().map(|path| (DIRECTORY_LINE, path));

    masks
        .chain(directories)
        .flat_map(|(kind, text)| entry(kind, Path::new(text)))
        .collect()
}

/// Строки сеанса об открытых текстах: кодировка, если это не UTF-8, перенос строк, если его
/// переключали, и место.
fn text_lines(views: &ViewReader, is_last: bool) -> Vec<u8> {
    let mut text = Vec::new();
    let texts: Vec<_> = (views.ids::<Text>())
        .filter(|path| is_remembered(path, is_last, views))
        .filter_map(|path| Some((path, views.read::<Text>(path)?)))
        .collect();
    for (path, view) in &texts {
        let encoding = view.snapshot.encoding();
        if encoding != FileEncoding::UTF8 {
            let kind = format!("encoding {}", encoding.name().replace(' ', "_"));
            text.extend(entry(&kind, path));
        }
    }
    for (path, view) in &texts {
        if let Some(wraps) = view.wraps {
            text.extend(entry(if wraps { "wrap on" } else { "wrap off" }, path));
        }
    }
    for (path, _) in &texts {
        if let Some(Some(view_state)) = views.read::<TextViewState>(path) {
            text.extend(file_view_state_entry(path, view_state));
        }
    }

    text
}

impl Session {
    /// Корень открытого проекта; `None` - проекта нет.
    pub(super) fn project(&self) -> Option<&PathBuf> {
        self.root
            .as_ref()
            .filter(|root| !root.as_os_str().is_empty())
    }

    /// Отмечает, что есть что записать; запись будет не раньше `SAVE_INTERVAL` после прошлой.
    pub(super) fn mark_dirty(&mut self, now: Instant) {
        self.is_dirty = true;
        self.last_save.get_or_insert(now);
    }

    pub(super) fn save_deadline(&self) -> Option<Instant> {
        self.last_save
            .filter(|_| self.is_dirty)
            .map(|at| at + SAVE_INTERVAL)
    }

    /// Содержимое файла сеанса: порядок частей постоянный, места закрытых файлов стоят до мест
    /// открытых. `is_last` - проект закрывается.
    pub(super) fn session_text(&self, views: &ViewReader, is_last: bool) -> Vec<u8> {
        let mut text = layout_lines(views, is_last);
        text.extend(scope_lines(views));
        let pane_count = views.read::<Tabs>(&()).map_or(0, |tabs| tabs.panes.len());
        for (index, path) in &self.unavailable_tabs {
            let index = if *index < pane_count { *index } else { 0 };
            text.extend(entry(&pane_kind(index), path));
        }
        let is_open = |path: &PathBuf| views.read::<Text>(path).is_some();
        let mut closed: Vec<_> = self
            .file_states
            .iter()
            .filter(|(path, _)| !is_open(path) && is_remembered(path, is_last, views))
            .collect();
        closed.sort_by_key(|(_, state)| state.age);
        text.extend(
            closed
                .into_iter()
                .flat_map(|(path, state)| file_view_state_entry(path, &state.view_state)),
        );
        text.extend(text_lines(views, is_last));

        text
    }

    /// Записывает окно и сеанс прочитанного проекта, если они изменились, затем исполняет
    /// `after_save`.
    pub(super) fn save(&mut self, after_save: AfterSave, cx: &mut Cx<Self>) {
        (self.last_save, self.is_dirty, self.is_saving) = (Some(cx.now), false, true);
        let window = cx.read::<Window>(&()).and_then(window_text);
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        files.extend(window.map(|window| (PathBuf::from(WINDOW), window)));
        let is_last = !matches!(after_save, AfterSave::Nothing);
        let mut review = None;
        if let Some(root) = self.project().filter(|_| self.is_read) {
            match &self.review {
                Some(opened_review) => {
                    let text = self.review_text(opened_review, &cx.views(), is_last);
                    review = text.map(|text| (opened_review.link.clone(), text));
                }
                None => files.push((session_file(root), self.session_text(&cx.views(), is_last))),
            }
        }
        let review_file = review
            .iter()
            .map(|(link, text)| (link.into(), text.clone()));
        let open_review = self.open_review(&after_save, &cx.views());
        let saved_files: Vec<_> = (files.iter().cloned().chain(review_file))
            .chain(open_review.iter().map(OpenReview::as_file))
            .collect();
        // Что открыто в проекте, могло записать и другое его окно: верно то, что закрыли последним.
        let is_exit = matches!(after_save, AfterSave::Exit(_)) && open_review.is_some();
        if saved_files != self.saved_files || is_exit {
            self.saved_files = saved_files;
            let job = move |system: &dyn crate::system::System| {
                let is_review_written =
                    review.is_none_or(|(link, text)| reviews::write(system, &link, &text));

                let is_open_written = open_review.is_none_or(|it| it.write(system));

                system.write_state(&files) && is_review_written && is_open_written
            };
            cx.query(
                Query::new(WorkQueue::Writes, job).in_slot(SAVE_SESSION),
                SessionMsg::SessionWritten,
            );
        }
        cx.send(SessionMsg::SaveQueued);
        match after_save {
            AfterSave::Nothing => {}
            AfterSave::Exit(after_exit) => {
                // О правках уже спросили: оставшиеся отброшены.
                self.forget_copies(cx, |_| true);
                let restored = std::mem::take(&mut self.restored_copies);
                self.forget_rescued(restored.into_values().collect(), cx);
                cx.exit(after_exit);
            }
            AfterSave::OpenProject(root) => {
                // Чужой код серверам языка доверять нельзя.
                let is_review = (self.pending_review.as_ref()).is_some_and(|it| it.root == root);
                cx.send(ServersMsg::Review(is_review));
                cx.set_project(root);
            }
            AfterSave::LeaveReview => self.is_review_left = true,
        }
    }

    /// Открыт другой проект: сбрасывает всё, что относилось к прежнему, ищет аварийную копию (и для
    /// окна без проекта), ставит проект первым в списке недавних и читает его сеанс. Сам список
    /// недавних читается один раз, при запуске.
    pub(super) fn project_changed(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        let is_first = self.root.is_none();
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root.clone());
        self.is_review_awaited &= is_first;
        let pending_review = self.pending_review.take();
        self.review = pending_review.filter(|review| review.root == root);
        (self.is_read, self.is_restoring, self.pending_rescued) = (false, false, Vec::new());
        self.forget_review(cx);
        self.restored_copies.clear();
        self.restoring_copies.clear();
        self.unavailable_tabs.clear();
        self.untitled_copies.clear();
        self.is_layout_settled = false;
        self.forget_file_states(cx);
        cx.cancel(RESCUE);
        cx.cancel(RESCUE_QUESTION);
        if is_first {
            let query = Query::new(WorkQueue::Programs, recent).in_slot(RECENT_LIST);
            cx.query(query, SessionMsg::Recent);
        }
        let (requested_root, rescued_root) = (root.clone(), root.clone());
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.rescued_files(&rescued_root)
        })
        .in_slot(RESCUE);
        cx.query(query, move |answer| SessionMsg::Rescued {
            root: requested_root.clone(),
            answer,
        });
        if root.as_os_str().is_empty() {
            return self.settle_layout(cx);
        }
        if self.review.is_some() {
            return self.read_session(root, cx);
        }
        let promoted_root = root.clone();
        let job = move |system: &dyn crate::system::System| {
            _ = system.update_state(Path::new(RECENT_FILE), &|recent_list| {
                promote(&promoted_root, recent_list)
            });
        };
        cx.query(
            Query::new(WorkQueue::Writes, job).in_slot(SAVE_RECENT),
            |_| SessionMsg::StateWritten,
        );
        self.read_session(root, cx);
    }

    /// Читает файл сеанса проекта `root` или сеанс запроса на слияние, открытого в этом каталоге.
    pub(super) fn read_session(&self, root: PathBuf, cx: &mut Cx<Self>) {
        let (session, review) = (session_file(&root), self.review.clone());
        let query = Query::new(WorkQueue::Programs, move |system| {
            let session = match &review {
                Some(review) => reviews::read(system, review)?,
                None => {
                    let text = system.read_state(&session)?.unwrap_or_default();

                    parse_session(&text, system)
                }
            };

            Ok(Box::new(session))
        })
        .in_slot(READ_SESSION);
        cx.query(query, move |answer| SessionMsg::Read {
            root: root.clone(),
            answer,
        });
    }

    /// Прочитан сеанс проекта `root`; если открыт уже другой проект, он отбрасывается. Места
    /// достаются `Session`, каталоги - `Files`, свёрнутая панель - `Layout`, вкладки - `Texts`.
    /// Сеанс считается прочитанным после `SessionMsg::Restored`: оно придёт, только если дошло и
    /// всё остальное. Сеанс, чей файл есть, но не прочитан, прочитанным не считается и не
    /// перезаписывается.
    pub(super) fn restore_session(
        &mut self,
        root: PathBuf,
        answer: Answer<Result<Box<SavedSession>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if self.project() != Some(&root) || self.is_read || self.is_restoring {
            return;
        }
        let session = match answer {
            Answer::Fresh(Ok(session)) | Answer::Cached(Ok(session)) => *session,
            Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                cx.tell_failure(UiText::WorkOpening, error);
                self.publish_review(SavedReviewView::default(), cx);

                return self.settle_layout(cx);
            }
            Answer::Failed => SavedSession::default(),
        };
        self.is_restoring = true;
        let SavedSession {
            dirs,
            tabs,
            unavailable_tabs,
            panel_collapsed,
            encodings,
            wraps,
            recent_scopes,
            file_view_states,
            review,
        } = session;
        self.unavailable_tabs = unavailable_tabs;
        self.add_saved_file_states(file_view_states, cx);
        if !dirs.is_empty() {
            cx.send(FilesMsg::RestoreExpanded(dirs));
        }
        let is_panel_expanded = cx
            .read::<FilesPanelWidth>(&())
            .is_some_and(|width| *width != 0.0);
        if panel_collapsed && is_panel_expanded {
            cx.send(LayoutMsg::CollapsePanel);
        }
        cx.send(TextsMsg::RestoreTabs(texts::msg::SavedTabs {
            tabs,
            encodings,
            wraps,
        }));
        if recent_scopes != RecentScopesView::default() {
            cx.send(SearchMsg::RestoreRecentScopes(recent_scopes));
        }
        cx.send(SessionMsg::Restored {
            root,
            review: Box::new(review),
        });
    }

    /// Добавляет места из прошлого сеанса; они считаются более давними, чем запомненные до его
    /// чтения.
    fn add_saved_file_states(
        &mut self,
        saved_states: Vec<(PathBuf, FileViewState)>,
        cx: &mut Cx<Self>,
    ) {
        let min_age = self.file_states.iter().map(|(_, state)| state.age).min();
        let next_age = min_age.unwrap_or(self.age_counter + 1);
        let new_states: Vec<_> = (saved_states.into_iter())
            .filter(|(path, _)| self.file_states.get(path).is_none())
            .collect();
        let count = new_states.len() as i64;
        for (index, (path, view_state)) in new_states.into_iter().enumerate() {
            let age = next_age + index as i64 - count;
            self.file_states
                .insert(path, RememberedFileState { view_state, age }, cx);
        }
        self.drop_oldest_file_states(cx);
    }

    /// Запоминает место закрытого файла `path` как самое новое; `None` - забывает его.
    pub(super) fn remember_file_state(
        &mut self,
        path: &Path,
        new_state: Option<FileViewState>,
        cx: &mut Cx<Self>,
    ) {
        self.file_states.remove(&path.to_owned(), cx);
        if let Some(view_state) = new_state {
            self.age_counter += 1;
            let age = self.age_counter;
            self.file_states
                .insert(path.to_owned(), RememberedFileState { view_state, age }, cx);
        }
        self.drop_oldest_file_states(cx);
    }

    /// Забывает самые давние места, если их больше предела.
    fn drop_oldest_file_states(&mut self, cx: &mut Cx<Self>) {
        let excess_count = self
            .file_states
            .iter()
            .count()
            .saturating_sub(MAX_REMEMBERED_FILES);
        let mut ages: Vec<(i64, PathBuf)> = (self.file_states.iter())
            .map(|(path, state)| (state.age, path.clone()))
            .collect();
        ages.sort();
        for (_, path) in ages.into_iter().take(excess_count) {
            self.file_states.remove(&path, cx);
        }
    }

    /// Забывает места файлов прежнего проекта.
    pub(super) fn forget_file_states(&mut self, cx: &mut Cx<Self>) {
        let paths: Vec<PathBuf> = self
            .file_states
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        for path in paths {
            self.file_states.remove(&path, cx);
        }
    }

    /// Вкладки сеанса стоят, или их не будет: возвращает безымянные тексты.
    pub(super) fn settle_layout(&mut self, cx: &mut Cx<Self>) {
        self.is_layout_settled = true;
        self.restore_untitled(cx);
    }

    /// Возвращает безымянные тексты из копий без вопроса: на диске их нет, и сравнивать их не с чем.
    /// Текст встаёт в свою вкладку, а если её номер занят другим текстом - в новую.
    fn restore_untitled(&mut self, cx: &mut Cx<Self>) {
        if !self.is_layout_settled {
            return;
        }
        for rescued_file in std::mem::take(&mut self.untitled_copies) {
            let is_taken = |path: &PathBuf| {
                self.restoring_copies.contains_key(path)
                    || cx.read::<Text>(path).is_some_and(|text| text.is_dirty)
            };
            let path = match is_taken(&rescued_file.path) {
                true => free_untitled_path(is_taken),
                false => rescued_file.path,
            };
            self.restoring_copies
                .insert(path.clone(), rescued_file.copy);
            let text = RescuedText {
                text: rescued_file.text,
                history: rescued_file.history,
            };
            cx.send(TextsMsg::Rescued { path, text });
        }
    }

    /// Найдены копии, оставшиеся после сбоя, для проекта `root` (пустой путь - окно без проекта):
    /// спрашивает, восстановить ли их.
    pub(super) fn rescued_files_found(
        &mut self,
        root: PathBuf,
        answer: Answer<RescuedFiles>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(rescued_files) | Answer::Cached(rescued_files)) = answer else {
            return;
        };
        if self.root.as_ref() != Some(&root) {
            return;
        }
        let RescuedFiles { files, unreadable } = rescued_files;
        if !unreadable.is_empty() {
            let paths: Vec<String> =
                (unreadable.iter().map(|copy| visible_path(copy).into_text())).collect();
            let message = Phrase::RescueUnreadable(shown(paths.join(", ")));
            cx.tell_failure(UiText::WorkOpening, message);
        }
        let (untitled, files): (Vec<_>, Vec<_>) =
            (files.into_iter()).partition(|rescued_file| is_untitled(&rescued_file.path));
        self.untitled_copies = untitled;
        self.restore_untitled(cx);
        if files.is_empty() {
            return;
        }
        let mut paths: Vec<&PathBuf> = files
            .iter()
            .map(|rescued_file| &rescued_file.path)
            .collect();
        paths.dedup();
        let question = rescue_question(&rescue_names(&paths, &root));
        self.pending_rescued = files;
        cx.ask::<Popup>(
            PopupRequest::Question(question),
            RESCUE_QUESTION,
            SessionMsg::RescueAnswered,
        );
    }

    /// Пользователь ответил о копиях: восстанавливает тексты файлов либо удаляет копии, о которых
    /// спрашивали. Из копий одного файла восстанавливается последняя, прежние остаются до следующего
    /// запуска.
    pub(super) fn rescue_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        let rescued_files = std::mem::take(&mut self.pending_rescued);
        let Reply::Answered(PopupAnswer::Button { option, .. }) = reply else {
            return;
        };
        match option {
            RESTORE => {
                let mut newest = BTreeMap::new();
                for rescued_file in rescued_files {
                    newest.insert(rescued_file.path, (rescued_file.text, rescued_file.copy));
                }
                for (path, (text, copy)) in newest {
                    self.restoring_copies.insert(path.clone(), copy);
                    let history = None;
                    let text = RescuedText { text, history };
                    cx.send(TextsMsg::Rescued { path, text });
                }
            }
            DISCARD => {
                let copies = rescued_files
                    .into_iter()
                    .map(|rescued_file| rescued_file.copy);
                self.forget_rescued(copies.collect(), cx);
            }
            _ => {}
        }
    }

    fn forget_rescued(&self, copies: Vec<PathBuf>, cx: &mut Cx<Self>) {
        if copies.is_empty() {
            return;
        }
        let job = move |system: &dyn crate::system::System| system.forget_rescued(&copies);
        cx.query(
            Query::new(WorkQueue::Rescue, job)
                .in_slot(FORGET_RESCUED)
                .must_finish(),
            |_| SessionMsg::StateWritten,
        );
    }

    /// Файл `path` записан или закрыт: восстановленная копия его текста больше не нужна.
    pub(super) fn forget_restored(&mut self, path: &Path, cx: &mut Cx<Self>) {
        if let Some(copy) = self.restored_copies.remove(path) {
            self.forget_rescued(vec![copy], cx);
        }
    }

    /// Текст сменился. Аварийная копия правленого пишется, когда правки затихнут, а у текста без
    /// правок она удаляется.
    pub(super) fn track_edits(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        let revision = text.revision();
        if !text.is_dirty {
            return self.forget_copies(cx, |edited_path| edited_path == path);
        }
        let is_known = |edited_text: &EditedText| edited_text.revision == revision;
        let edited_text = self.edited_texts.get(path);
        if !edited_text.is_some_and(is_known) {
            let edited_text = EditedText {
                revision,
                is_copied: false,
                is_copy_failed: edited_text.is_some_and(|it| it.is_copy_failed),
            };
            self.edited_texts.insert(path.clone(), edited_text);
            // Набор без остановок не откладывает копию без конца.
            let copy_by = *(self.copy_by).get_or_insert(cx.now + MAX_COPY_DELAY);
            self.copy_at = Some(copy_by.min(cx.now + COPY_DELAY));
        }
    }

    /// Пишет аварийные копии правленых текстов, у которых их ещё нет.
    pub(super) fn copy_edited_texts(&mut self, cx: &mut Cx<Self>) {
        (self.copy_at, self.copy_by) = (None, None);
        let Some(root) = self.root.clone() else {
            return;
        };
        for (path, edited_text) in &mut self.edited_texts {
            let text = cx.read::<Text>(path).filter(|text| text.is_dirty);
            let Some(text) = text.filter(|_| !edited_text.is_copied) else {
                continue;
            };
            edited_text.is_copied = true;
            let (root, snapshot) = (root.clone(), text.snapshot.clone());
            let history = text.history.clone();
            let restored_copy = self.restored_copies.get(path).cloned();
            let job = move |system: &dyn crate::system::System| {
                let is_written = system.rescue(&root, &snapshot, history.as_ref());
                if is_written {
                    system.forget_rescued(restored_copy.as_slice());
                }

                is_written
            };
            let query =
                Query::new(WorkQueue::Rescue, job).in_slot(RequestSlot::for_file(COPY_TEXT, path));
            let (path, revision) = (path.clone(), edited_text.revision);
            cx.query(query, move |answer| SessionMsg::CopyWritten {
                path: path.clone(),
                revision,
                answer,
            });
        }
    }

    /// Запись аварийной копии кончилась. Если она не удалась, а текст с тех пор прежний, копия
    /// пишется снова после паузы, и пользователь узнаёт, что правки не защищены.
    pub(super) fn copy_written(
        &mut self,
        path: &Path,
        revision: u64,
        answer: Answer<bool>,
        cx: &mut Cx<Self>,
    ) {
        let is_copy_failed = !matches!(answer, Answer::Fresh(true));
        if let Some(edited_text) = self.edited_texts.get_mut(path) {
            edited_text.is_copy_failed = is_copy_failed;
        }
        if !is_copy_failed {
            return self.sync_copy_failure();
        }
        let edited_text = self.edited_texts.get_mut(path);
        let Some(edited_text) = edited_text.filter(|it| it.revision == revision) else {
            return;
        };
        edited_text.is_copied = false;
        self.copy_at.get_or_insert(cx.now + COPY_RETRY_DELAY);
        if !std::mem::replace(&mut self.is_copy_failure_reported, true) {
            cx.tell_failure(UiText::WorkOpening, UiText::CopyNotWritten);
        }
    }

    /// Удаляет аварийные копии текстов, пути которых выбрал `is_forgotten`: правок в них больше нет
    /// или они живут под другим путём.
    pub(super) fn forget_copies(
        &mut self,
        cx: &mut Cx<Self>,
        is_forgotten: impl Fn(&PathBuf) -> bool,
    ) {
        let forgotten_texts: Vec<(PathBuf, EditedText)> = (self
            .edited_texts
            .extract_if(.., |path, _| is_forgotten(path)))
        .collect();
        for (path, edited_text) in forgotten_texts {
            let slot = RequestSlot::for_file(COPY_TEXT, &path);
            let job = move |system: &dyn crate::system::System| {
                system.forget_own_rescued(&path, edited_text.revision);
            };
            cx.query(
                Query::new(WorkQueue::Rescue, job)
                    .in_slot(slot)
                    .must_finish(),
                |_| SessionMsg::StateWritten,
            );
        }
        if self
            .edited_texts
            .values()
            .all(|edited_text| edited_text.is_copied)
        {
            (self.copy_at, self.copy_by) = (None, None);
        }
        self.sync_copy_failure();
    }

    /// Все тексты с отказавшей копией записались или закрыты: о следующем отказе надо сказать снова.
    fn sync_copy_failure(&mut self) {
        self.is_copy_failure_reported &=
            (self.edited_texts.values()).any(|edited_text| edited_text.is_copy_failed);
    }
}

/// Как назвать файлы `paths` в вопросе о копиях: файл проекта `root` - именем, а если имя не одно -
/// путём от корня. У файла вне проекта путь полный: ответ касается и его копии.
fn rescue_names(paths: &[&PathBuf], root: &Path) -> Vec<String> {
    let is_repeated = |path: &Path| {
        let same_names = paths
            .iter()
            .filter(|other| other.file_name() == path.file_name());

        same_names.count() > 1
    };
    // У окна без проекта корень пуст, и начинается с него любой путь.
    let is_inside = |path: &Path| !root.as_os_str().is_empty() && path.starts_with(root);
    let name = |path: &&PathBuf| match is_inside(path) && !is_repeated(path) {
        true => pepe_lib::infra::util::name(path),
        false => visible_path(pepe_lib::infra::util::relative(path, root)).into_text(),
    };

    paths.iter().map(name).collect()
}

/// Вопрос, вернуть ли правки файлов с именами `names`, оставшиеся после сбоя.
pub(super) fn rescue_question(names: &[String]) -> PopupQuestion {
    PopupQuestion {
        title: Phrase::RescueFound(names.len()).to_string(),
        name: names.join(", "),
        text: t(UiText::RestoreHint).into(),
        options: vec![
            QuestionOption::danger(t(UiText::Discard)),
            QuestionOption::new(t(UiText::Restore)),
        ],
        primary: RESTORE,
        warning: true,
        size: DialogWidth::Wide,
        ..PopupQuestion::default()
    }
}

/// Разбирает содержимое файла сеанса. Вкладки файлов, которых больше нет, пропускаются. Если дерево
/// разрезов не разобралось, вкладки всех панелей остаются в первой.
pub(super) fn parse_session(text: &[u8], system: &dyn crate::system::System) -> SavedSession {
    let lines = || text.split(|&byte| byte == b'\n');
    let paths_of = |kind: &str| {
        let paths =
            lines().filter_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

        paths.filter_map(path_of).collect::<Vec<_>>()
    };
    let mut unavailable_tabs = Vec::new();
    let mut existing_files = |index: usize, kind: &str| -> Vec<PathBuf> {
        let mut paths = paths_of(kind);
        paths.retain(|path| {
            if is_untitled(path) {
                return true;
            }
            match system.stamp(path) {
                Ok(None) => false,
                Ok(Some(_)) => !system.is_dir(path),
                Err(_) => {
                    unavailable_tabs.push((index, path.clone()));

                    true
                }
            }
        });

        paths
    };
    let value_of = |kind: &str| {
        let value = lines().find_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

        value.and_then(|value| std::str::from_utf8(value).ok())
    };
    let texts_of = |kind: &str| -> Vec<String> {
        let texts = paths_of(kind).into_iter();

        (texts.filter_map(|text| text.into_os_string().into_string().ok()))
            .take(MAX_RECENT_SCOPES)
            .collect()
    };
    let splits = value_of("splits").and_then(SplitTree::parse);
    // В сеансе прежнего вида панелей не больше двух: вкладки правой - `side`, доля левой - `share`.
    let (splits, tab_lists) = match splits {
        Some(splits) => {
            let panes = 0..splits.panes().len();
            let tab_lists = panes.map(|index| existing_files(index, &pane_kind(index)));

            (splits, tab_lists.collect())
        }
        None => {
            let share = value_of("share").and_then(|share| share.trim().parse().ok());
            let share = share
                .filter(|share| (0.0..=1.0).contains(share))
                .unwrap_or(0.5);
            let share = f32::clamp(share, MIN_PANE_SHARE, 1.0 - MIN_PANE_SHARE);
            let mut splits = SplitTree::default();
            splits.insert(PaneId(1), PaneId(0), Side::Right);
            splits.set_share(PaneId(1), share);

            let pane_numbers: BTreeSet<usize> = lines()
                .filter_map(|line| {
                    let number = line.strip_prefix(b"pane ")?.split(|&byte| byte == b' ');

                    std::str::from_utf8(number.take(1).next()?)
                        .ok()?
                        .parse()
                        .ok()
                })
                .collect();
            let mut first_pane = existing_files(0, &pane_kind(0));
            for number in pane_numbers {
                first_pane.extend(existing_files(0, &pane_kind(number)));
            }

            (splits, vec![first_pane, existing_files(1, "side")])
        }
    };
    let shown_in_panes: Vec<PathBuf> = [paths_of("shown"), paths_of("other")].concat();
    let panes = tab_lists.into_iter().map(|tabs| PaneTabs {
        shown_path: shown_in_panes
            .iter()
            .find(|path| tabs.contains(path))
            .cloned(),
        tabs,
        ..PaneTabs::default()
    });
    let tabs = TabOrder {
        panes: panes.collect(),
        splits: Some(splits),
        shown_path: paths_of("shown").pop(),
    };

    SavedSession {
        dirs: paths_of("dir"),
        tabs,
        unavailable_tabs,
        panel_collapsed: lines().any(|line| line == b"hidden"),
        encodings: encodings(text),
        wraps: wraps(text),
        recent_scopes: RecentScopesView {
            masks: texts_of(MASK_LINE),
            directories: texts_of(DIRECTORY_LINE),
        },
        file_view_states: file_view_states(text),
        review: SavedReviewView::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Одинаковые имена и файлы вне проекта в вопросе различимы: ответ стирает копии совсем.
    #[test]
    fn files_of_the_question_are_told_apart() {
        let names = |root: &str, paths: &[&str]| {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();

            rescue_names(&paths.iter().collect::<Vec<_>>(), Path::new(root))
        };
        assert_eq!(
            names(
                "/p",
                &["/p/a.rs", "/p/a/mod.rs", "/p/b/mod.rs", "/etc/a.conf"]
            ),
            ["a.rs", "a/mod.rs", "b/mod.rs", "/etc/a.conf"]
        );
        assert_eq!(names("", &["/p/a.rs"]), ["/p/a.rs"]);
    }
}
