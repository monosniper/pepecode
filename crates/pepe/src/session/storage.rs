//! Запись и чтение сеанса, места закрытых файлов, аварийная копия после сбоя.

use pepe_lib::{
    editor::split_tree::{PaneId, Side, SplitTree},
    viewers::markdown_page::is_markdown_page,
};

use super::*;
use crate::exec::AfterExit;

/// Наименьшая доля панели в сеансе прежнего вида: нулевую долю следующий сеанс не прочтёт.
const MIN_PANE_SHARE: f32 = 0.15;

/// Что сделать после записи окна и сеанса.
pub(super) enum AfterSave {
    /// Ничего: запись была по сроку.
    Nothing,
    /// Закрыть окно и сделать названное.
    Exit(AfterExit),
    /// Открыть проект с этим корнем.
    OpenProject(PathBuf),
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

/// Помнит ли сеанс файл `path`: страницу редактор пишет заново, когда её просят.
fn is_remembered(path: &Path) -> bool {
    !is_markdown_page(path)
}

/// Строки сеанса о виде окна: раскрытые каталоги, вкладки панелей, показанные файлы, дерево
/// разрезов (если панелей несколько) и свёрнута ли панель файлов.
fn layout_lines(views: &ViewReader) -> Vec<u8> {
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
    if let Some(shown) = views.read::<ShownFiles>(&()) {
        let (active, inactive) = (shown.active().into_iter(), shown.inactive());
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

/// Строки сеанса об открытых текстах: кодировка, если это не UTF-8, перенос строк, если его
/// переключали, и место.
fn text_lines(views: &ViewReader) -> Vec<u8> {
    let mut text = Vec::new();
    let texts: Vec<_> = (views.ids::<Text>())
        .filter(|path| is_remembered(path))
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
    /// открытых.
    fn session_text(&self, views: &ViewReader) -> Vec<u8> {
        let mut text = layout_lines(views);
        let is_open = |path: &PathBuf| views.read::<Text>(path).is_some();
        let mut closed: Vec<_> = self
            .file_states
            .iter()
            .filter(|(path, _)| !is_open(path) && is_remembered(path))
            .collect();
        closed.sort_by_key(|(_, state)| state.age);
        text.extend(
            closed
                .into_iter()
                .flat_map(|(path, state)| file_view_state_entry(path, &state.view_state)),
        );
        text.extend(text_lines(views));

        text
    }

    /// Записывает окно и сеанс прочитанного проекта, если они изменились, затем исполняет `after`.
    pub(super) fn save(&mut self, after: AfterSave, cx: &mut Cx<Self>) {
        (self.last_save, self.is_dirty, self.is_saving) = (Some(cx.now), false, true);
        let window = cx.read::<Window>(&()).and_then(window_text);
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        files.extend(window.map(|window| (PathBuf::from(WINDOW), window)));
        if let Some(root) = self.project().filter(|_| self.is_read) {
            files.push((session_file(root), self.session_text(&cx.views())));
        }
        if files != self.saved_files {
            self.saved_files.clone_from(&files);
            let job = move |system: &dyn crate::system::System| system.write_state(&files);
            cx.query(
                Query::new(WorkQueue::Writes, job).in_slot(SAVE_SESSION),
                |_| SessionMsg::StateWritten,
            );
        }
        cx.send(SessionMsg::SaveQueued);
        match after {
            AfterSave::Nothing => {}
            AfterSave::Exit(after) => {
                // О правках уже спросили: оставшиеся отброшены.
                self.forget_copies(cx, |_| true);
                let restored = std::mem::take(&mut self.restored_copies);
                self.forget_rescued(restored.into_values().collect(), cx);
                cx.exit(after);
            }
            AfterSave::OpenProject(root) => cx.set_project(root),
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
        (self.is_read, self.is_restoring, self.pending_rescued) = (false, false, Vec::new());
        self.restored_copies.clear();
        self.forget_file_states(cx);
        cx.cancel(RESCUE);
        cx.cancel(RESCUE_QUESTION);
        if is_first {
            let query = Query::new(WorkQueue::Programs, recent).in_slot(RECENT_LIST);
            cx.query(query, SessionMsg::Recent);
        }
        let (requested_root, rescued_root) = (root.clone(), root.clone());
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.rescued(&rescued_root)
        })
        .in_slot(RESCUE);
        cx.query(query, move |answer| SessionMsg::Rescued {
            root: requested_root.clone(),
            answer,
        });
        if root.as_os_str().is_empty() {
            return;
        }
        let promoted_root = root.clone();
        let job = move |system: &dyn crate::system::System| {
            let recent_list = system
                .read_state(Path::new(RECENT_FILE))
                .unwrap_or_default();
            system.write_state(&[(
                PathBuf::from(RECENT_FILE),
                promote(&promoted_root, &recent_list),
            )]);
        };
        cx.query(
            Query::new(WorkQueue::Writes, job).in_slot(SAVE_RECENT),
            |_| SessionMsg::StateWritten,
        );
        self.read_session(root, cx);
    }

    /// Читает файл сеанса проекта `root`.
    pub(super) fn read_session(&self, root: PathBuf, cx: &mut Cx<Self>) {
        if self.is_review {
            return;
        }
        let session = (session_file(&root), root.clone());
        let query = Query::new(WorkQueue::Programs, move |system| {
            let text = system.read_state(&session.0).unwrap_or_default();

            Box::new(parse_session(&text, system))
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
    /// всё остальное.
    pub(super) fn restore_session(
        &mut self,
        root: PathBuf,
        answer: Answer<Box<SavedSession>>,
        cx: &mut Cx<Self>,
    ) {
        if self.project() != Some(&root) || self.is_read || self.is_restoring {
            return;
        }
        self.is_restoring = true;
        let session = match answer {
            Answer::Fresh(session) | Answer::Cached(session) => *session,
            Answer::Failed => SavedSession::default(),
        };
        let SavedSession {
            dirs,
            tabs,
            panel_collapsed,
            encodings,
            wraps,
            file_view_states,
        } = session;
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
        cx.send(SessionMsg::Restored(root));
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
        let count = new_states.len() as u64;
        for (index, (path, view_state)) in new_states.into_iter().enumerate() {
            let age = (next_age + index as u64).saturating_sub(count);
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
        let excess = self
            .file_states
            .iter()
            .count()
            .saturating_sub(MAX_REMEMBERED_FILES);
        let mut ages: Vec<(u64, PathBuf)> = (self.file_states.iter())
            .map(|(path, state)| (state.age, path.clone()))
            .collect();
        ages.sort();
        for (_, path) in ages.into_iter().take(excess) {
            self.file_states.remove(&path, cx);
        }
    }

    /// Забывает места файлов прежнего проекта.
    fn forget_file_states(&mut self, cx: &mut Cx<Self>) {
        let paths: Vec<PathBuf> = self
            .file_states
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        for path in paths {
            self.file_states.remove(&path, cx);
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
                (unreadable.iter().map(|copy| copy.display().to_string())).collect();
            let message = Phrase::RescueUnreadable(&paths.join(", ")).to_string();
            cx.send(StatusMsg::Fail(message));
        }
        if files.is_empty() {
            return;
        }
        let mut paths: Vec<&PathBuf> = files.iter().map(|rescued| &rescued.path).collect();
        paths.dedup();
        let names: Vec<String> =
            (paths.iter().map(|path| pepe_lib::infra::util::name(path))).collect();
        let question = PopupQuestion {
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
        };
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
                for RescuedFile { path, text, copy } in rescued_files {
                    newest.insert(path, (text, copy));
                }
                for (path, (text, copy)) in newest {
                    self.restored_copies.insert(path.clone(), copy);
                    cx.send(TextsMsg::Rescued { path, text });
                }
            }
            DISCARD => {
                let copies = rescued_files.into_iter().map(|rescued| rescued.copy);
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
        if !text.dirty {
            return self.forget_copies(cx, |edited_path| edited_path == path);
        }
        let is_known = |edited: &EditedText| edited.revision == revision;
        if !self.edited_texts.get(path).is_some_and(is_known) {
            let edited_text = EditedText {
                revision,
                is_copied: false,
            };
            self.edited_texts.insert(path.clone(), edited_text);
            self.copy_at = Some(cx.now + COPY_DELAY);
        }
    }

    /// Пишет аварийные копии правленых текстов, у которых их ещё нет.
    pub(super) fn copy_edited_texts(&mut self, cx: &mut Cx<Self>) {
        self.copy_at = None;
        let Some(root) = self.root.clone() else {
            return;
        };
        for (path, edited_text) in &mut self.edited_texts {
            let text = cx.read::<Text>(path).filter(|text| text.dirty);
            let Some(text) = text.filter(|_| !edited_text.is_copied) else {
                continue;
            };
            edited_text.is_copied = true;
            let (root, snapshot) = (root.clone(), text.snapshot.clone());
            let restored_copy = self.restored_copies.get(path).cloned();
            let job = move |system: &dyn crate::system::System| {
                if system.rescue(&root, &snapshot) {
                    system.forget_rescued(restored_copy.as_slice());
                }
            };
            let query =
                Query::new(WorkQueue::Rescue, job).in_slot(RequestSlot::for_file(COPY_TEXT, path));
            cx.query(query, |_| SessionMsg::StateWritten);
        }
    }

    /// Удаляет аварийные копии текстов, пути которых выбрал `is_forgotten`: правок в них больше нет
    /// или они живут под другим путём.
    pub(super) fn forget_copies(
        &mut self,
        cx: &mut Cx<Self>,
        is_forgotten: impl Fn(&PathBuf) -> bool,
    ) {
        let forgotten: Vec<(PathBuf, EditedText)> = (self
            .edited_texts
            .extract_if(.., |path, _| is_forgotten(path)))
        .collect();
        for (path, edited_text) in forgotten {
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
        if self.edited_texts.values().all(|edited| edited.is_copied) {
            self.copy_at = None;
        }
    }
}

/// Разбирает содержимое файла сеанса. Вкладки файлов, которых больше нет, пропускаются.
fn parse_session(text: &[u8], system: &dyn crate::system::System) -> SavedSession {
    let lines = || text.split(|&byte| byte == b'\n');
    let paths_of = |kind: &str| {
        let paths =
            lines().filter_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

        paths
            .map(|path| PathBuf::from(os_str(path)))
            .collect::<Vec<_>>()
    };
    let is_file =
        |path: &PathBuf| matches!(system.stamp(path), Ok(Some(_))) && !system.is_dir(path);
    let existing_files =
        |kind: &str| -> Vec<PathBuf> { paths_of(kind).into_iter().filter(is_file).collect() };
    let value_of = |kind: &str| {
        let value = lines().find_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

        value.and_then(|value| std::str::from_utf8(value).ok())
    };
    let splits = value_of("splits").and_then(SplitTree::parse);
    // В сеансе прежнего вида панелей не больше двух: вкладки правой - `side`, доля левой - `share`.
    let (splits, tab_lists) = match splits {
        Some(splits) => {
            let panes = 0..splits.panes().len();
            let tab_lists = panes.map(|index| existing_files(&pane_kind(index)));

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

            (splits, vec![existing_files("tab"), existing_files("side")])
        }
    };
    let shown_in_panes: Vec<PathBuf> = [paths_of("shown"), paths_of("other")].concat();
    let panes = tab_lists.into_iter().map(|tabs| PaneTabs {
        shown: shown_in_panes
            .iter()
            .find(|path| tabs.contains(path))
            .cloned(),
        tabs,
        ..PaneTabs::default()
    });
    let tabs = TabOrder {
        panes: panes.collect(),
        splits: Some(splits),
        shown: paths_of("shown").pop(),
    };

    SavedSession {
        dirs: paths_of("dir"),
        tabs,
        panel_collapsed: lines().any(|line| line == b"hidden"),
        encodings: encodings(text),
        wraps: wraps(text),
        file_view_states: file_view_states(text),
    }
}
