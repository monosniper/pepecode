//! Запись и чтение сеанса, места закрытых файлов, аварийная копия после сбоя.

use super::*;

/// Что сделать после записи окна и сеанса.
pub(super) enum AfterSave {
    /// Ничего: запись была по сроку.
    Nothing,
    /// Закрыть окно.
    Exit,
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

/// Строки сеанса о виде окна: раскрытые каталоги, вкладки панелей, показанные файлы, доля левой
/// панели (если панелей две) и свёрнута ли панель файлов.
fn layout_lines(views: &ViewReader) -> Vec<u8> {
    let mut text = Vec::new();
    for dir in views.read::<ExpandedFolders>(&()).into_iter().flatten() {
        text.extend(entry("dir", dir));
    }
    let tab_lists = views.read::<Tabs>(&()).map(|tabs| &tabs.tabs);
    for (kind, tabs) in ["tab", "side"]
        .into_iter()
        .zip(tab_lists.into_iter().flatten())
    {
        text.extend(tabs.iter().flat_map(|path| entry(kind, path)));
    }
    if let Some(shown) = views.read::<ShownFiles>(&()) {
        let active_pane = usize::from(shown.right_active);
        for (kind, pane) in [("shown", active_pane), ("other", 1 - active_pane)] {
            text.extend(shown.shown[pane].iter().flat_map(|path| entry(kind, path)));
        }
    }
    let split = views.read::<Split>(&());
    let has_two_panes = tab_lists.is_some_and(|tab_lists| !tab_lists[1].is_empty());
    if let Some(split) = split.filter(|_| has_two_panes) {
        text.extend(format!("share {}\n", split.left_share).into_bytes());
    }
    if split.is_some_and(|split| split.panel == 0.0) {
        text.extend(b"hidden\n");
    }

    text
}

/// Строки сеанса об открытых текстах: кодировка, если это не UTF-8, перенос строк, если его
/// переключали, и место.
fn text_lines(views: &ViewReader) -> Vec<u8> {
    let mut text = Vec::new();
    let texts: Vec<_> = (views.ids::<Text>())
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
            .filter(|(path, _)| !is_open(path))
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
            AfterSave::Exit => cx.exit(),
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
        self.restored_texts.clear();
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
            right_tabs,
            shown,
            shown_in_other,
            share,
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
            .read::<Split>(&())
            .is_some_and(|split| split.panel != 0.0);
        if panel_collapsed && is_panel_expanded {
            cx.send(LayoutMsg::CollapsePanel);
        }
        cx.send(TextsMsg::RestoreTabs(texts::msg::SavedTabs {
            tabs,
            right_tabs,
            shown,
            shown_in_other,
            share,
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

    /// Найдена аварийная копия файлов проекта `root` (пустой путь - окна без проекта): спрашивает,
    /// восстановить ли их.
    pub(super) fn rescued_files_found(
        &mut self,
        root: PathBuf,
        answer: Answer<Vec<RescuedFile>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(rescued_files) | Answer::Cached(rescued_files)) = answer else {
            return;
        };
        if self.root.as_ref() != Some(&root) || rescued_files.is_empty() {
            return;
        }
        let names: Vec<String> = rescued_files
            .iter()
            .map(|rescued| pepe_lib::infra::util::name(&rescued.path))
            .collect();
        let question = PopupQuestion {
            title: Phrase::RescueFound(rescued_files.len()).to_string(),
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
        self.pending_rescued = rescued_files;
        cx.ask::<Popup>(
            PopupRequest::Question(question),
            RESCUE_QUESTION,
            SessionMsg::RescueAnswered,
        );
    }

    /// Пользователь ответил об аварийной копии: восстанавливает тексты файлов либо удаляет копию, о
    /// которой спрашивали.
    pub(super) fn rescue_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        let rescued_files = std::mem::take(&mut self.pending_rescued);
        let Reply::Answered(PopupAnswer::Button { option, .. }) = reply else {
            return;
        };
        match option {
            RESTORE => {
                for RescuedFile { path, text } in rescued_files {
                    self.restored_texts.insert(path.clone(), text.clone());
                    cx.send(TextsMsg::Rescued { path, text });
                }
            }
            DISCARD => self.forget_rescued(rescued_files, cx),
            _ => {}
        }
    }

    /// Удаляет из аварийной копии `files`, если к моменту записи она всё ещё та же: копия,
    /// сделанная при более позднем сбое, остаётся.
    pub(super) fn forget_rescued(&self, files: Vec<RescuedFile>, cx: &mut Cx<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let job = move |system: &dyn crate::system::System| system.forget_rescued(&root, &files);
        cx.query(
            Query::new(WorkQueue::Writes, job).in_slot(FORGET_RESCUED),
            |_| SessionMsg::StateWritten,
        );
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
    let existing_files = |kind| paths_of(kind).into_iter().filter(is_file).collect();
    let share = (lines())
        .filter_map(|line| std::str::from_utf8(line.strip_prefix(b"share ")?).ok())
        .find_map(|share| share.trim().parse().ok());

    SavedSession {
        dirs: paths_of("dir"),
        tabs: existing_files("tab"),
        right_tabs: existing_files("side"),
        shown: paths_of("shown").pop(),
        shown_in_other: paths_of("other").pop(),
        share,
        panel_collapsed: lines().any(|line| line == b"hidden"),
        encodings: encodings(text),
        wraps: wraps(text),
        file_view_states: file_view_states(text),
    }
}
