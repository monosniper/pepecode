//! Запись и чтение сеанса, места закрытых файлов, спасённое после сбоя.

use super::*;

/// Что после записи окна и сеанса.
pub(super) enum After {
    /// Ничего: срок после действий.
    Later,
    /// Окно закрывается.
    Exit,
    /// Открывается проект с этим корнем.
    Leave(PathBuf),
}

/// Окно в файл: развёрнутое или размер; окна нет - ничего.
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

/// Часть сеанса `Files`, `Panes` и `Layout` из опубликованного: раскрытые каталоги, вкладки
/// панелей, показанные, доля панелей при двух, спрятанная панель файлов.
fn layout_part(seen: &ViewReader) -> Vec<u8> {
    let mut text = Vec::new();
    for dir in seen.read::<ExpandedFolders>(&()).into_iter().flatten() {
        text.extend(entry("dir", dir));
    }
    let rows = seen.read::<Tabs>(&()).map(|tabs| &tabs.rows);
    for (kind, row) in ["tab", "side"].into_iter().zip(rows.into_iter().flatten()) {
        text.extend(row.iter().flat_map(|path| entry(kind, path)));
    }
    if let Some(shown) = seen.read::<ShownFiles>(&()) {
        let right = usize::from(shown.right);
        for (kind, at) in [("shown", right), ("other", 1 - right)] {
            text.extend(shown.shown[at].iter().flat_map(|path| entry(kind, path)));
        }
    }
    let split = seen.read::<Split>(&());
    let two = rows.is_some_and(|rows| !rows[1].is_empty());
    if let Some(split) = split.filter(|_| two) {
        text.extend(format!("share {}\n", split.share).into_bytes());
    }
    if split.is_some_and(|split| split.panel == 0.0) {
        text.extend(b"hidden\n");
    }

    text
}

/// Часть сеанса `Texts`: кодировки текстов не в UTF-8, перенос, где его переключали, места
/// открытых текстов.
fn texts_part(seen: &ViewReader) -> Vec<u8> {
    let mut text = Vec::new();
    let texts: Vec<_> = (seen.ids::<Text>())
        .filter_map(|path| Some((path, seen.read::<Text>(path)?)))
        .collect();
    for (path, view) in &texts {
        let encoding = view.snapshot.encoding();
        if encoding != Encoding::UTF8 {
            let kind = format!("encoding {}", encoding.name().replace(' ', "_"));
            text.extend(entry(&kind, path));
        }
    }
    for (path, view) in &texts {
        if let Some(on) = view.wraps {
            text.extend(entry(if on { "wrap on" } else { "wrap off" }, path));
        }
    }
    for (path, _) in &texts {
        if let Some(Some(placement)) = seen.read::<TextPlacement>(path) {
            text.extend(place_entry(path, placement));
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

    /// Действие или другое окно: запись не раньше `KEEP` после прошлой.
    pub(super) fn touch(&mut self, now: Instant) {
        self.touched = true;
        self.checked_at.get_or_insert(now);
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.checked_at.filter(|_| self.touched).map(|at| at + KEEP)
    }

    /// Текст сеанса: части в постоянном порядке, места закрытых - до мест открытых.
    fn text(&self, seen: &ViewReader) -> Vec<u8> {
        let mut text = layout_part(seen);
        let open = |path: &PathBuf| seen.read::<Text>(path).is_some();
        let mut closed: Vec<_> = self.places.iter().filter(|(path, _)| !open(path)).collect();
        closed.sort_by_key(|(_, spot)| spot.age);
        text.extend(
            closed
                .into_iter()
                .flat_map(|(path, spot)| place_entry(path, &spot.placement)),
        );
        text.extend(texts_part(seen));

        text
    }

    /// Окно и сеанс (прочитанного проекта) - в полосу записи, если они другие, затем `after`.
    pub(super) fn keep(&mut self, after: After, cx: &mut Cx<Self>) {
        (self.checked_at, self.touched, self.ordering) = (Some(cx.now), false, true);
        let window = cx.read::<Window>(&()).and_then(window_text);
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        files.extend(window.map(|window| (PathBuf::from(WINDOW), window)));
        if let Some(root) = self.project().filter(|_| self.read) {
            files.push((session_file(root), self.text(&cx.views())));
        }
        if files != self.written {
            self.written.clone_from(&files);
            let job = move |world: &dyn crate::system::System| world.write_state(&files);
            cx.query(Query::new(WorkQueue::Writes, job).in_slot(KEPT), |_| {
                SessionMsg::Kept
            });
        }
        cx.send(SessionMsg::Ordered);
        match after {
            After::Later => {}
            After::Exit => cx.exit(),
            After::Leave(root) => cx.set_project(root),
        }
    }

    /// Проект другой: места и прочитанность сеанса - о нём; спасённое (и окна без проекта),
    /// недавние и сеанс ищутся.
    pub(super) fn opened(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        let first = self.root.is_none();
        if self.root.as_ref() == Some(&root) {
            return;
        }
        self.root = Some(root.clone());
        (self.read, self.handing, self.found) = (false, false, Vec::new());
        self.restored.clear();
        self.forget_places(cx);
        cx.cancel(RESCUE);
        cx.cancel(ASKED);
        if first {
            let listed = Query::new(WorkQueue::Programs, recent).in_slot(RECENT_LIST);
            cx.query(listed, SessionMsg::Recent);
        }
        let (lost, file) = (root.clone(), root.clone());
        let found =
            Query::new(WorkQueue::Programs, move |world| world.rescued(&file)).in_slot(RESCUE);
        cx.query(found, move |answer| SessionMsg::Rescued {
            root: lost.clone(),
            answer,
        });
        if root.as_os_str().is_empty() {
            return;
        }
        let file = root.clone();
        let promoted = move |world: &dyn crate::system::System| {
            let listed = world.read_state(Path::new(RECENT)).unwrap_or_default();
            world.write_state(&[(PathBuf::from(RECENT), promote(&file, &listed))]);
        };
        cx.query(
            Query::new(WorkQueue::Writes, promoted).in_slot(RECENT_KEPT),
            |_| SessionMsg::Kept,
        );
        self.read_session(root, cx);
    }

    /// Файл сеанса проекта `root` - читать.
    pub(super) fn read_session(&self, root: PathBuf, cx: &mut Cx<Self>) {
        if self.review {
            return;
        }
        let file = (session_file(&root), root.clone());
        let read = Query::new(WorkQueue::Programs, move |world| {
            let text = world.read_state(&file.0).unwrap_or_default();

            Box::new(resume(&text, world))
        })
        .in_slot(READ);
        cx.query(read, move |answer| SessionMsg::Read {
            root: root.clone(),
            answer,
        });
    }

    /// Прочитан сеанс проекта `root`: о прежнем корне - отброшен; поток упал - сеанс пустой.
    /// Места - свои, каталоги - `Files`, спрятанная панель - `Layout`, вкладки - `Texts`;
    /// прочитанным он станет с `Handed`, который дойдёт только вместе с ними.
    pub(super) fn read(&mut self, root: PathBuf, answer: Answer<Box<Resume>>, cx: &mut Cx<Self>) {
        if self.project() != Some(&root) || self.read || self.handing {
            return;
        }
        self.handing = true;
        let resume = match answer {
            Answer::Fresh(resume) | Answer::Cached(resume) => *resume,
            Answer::Failed => Resume::default(),
        };
        let Resume {
            dirs,
            tabs,
            sides,
            shown,
            other,
            share,
            hidden,
            encodings,
            wraps,
            places,
        } = resume;
        self.resume_places(places, cx);
        if !dirs.is_empty() {
            cx.send(FilesMsg::Resume(dirs));
        }
        let shown_panel = cx
            .read::<Split>(&())
            .is_some_and(|split| split.panel != 0.0);
        if hidden && shown_panel {
            cx.send(LayoutMsg::HidePanel);
        }
        cx.send(TextsMsg::Resume(texts::msg::Resume {
            tabs,
            sides,
            shown,
            other,
            share,
            encodings,
            wraps,
        }));
        cx.send(SessionMsg::Handed(root));
    }

    /// Места прошлого сеанса - давнее мест, запомненных до его прочтения.
    fn resume_places(&mut self, read: Vec<(PathBuf, Placement)>, cx: &mut Cx<Self>) {
        let first = self.places.iter().map(|(_, spot)| spot.age).min();
        let before = first.unwrap_or(self.aged + 1);
        let fresh: Vec<_> = (read.into_iter())
            .filter(|(path, _)| self.places.get(path).is_none())
            .collect();
        let count = fresh.len() as u64;
        for (at, (path, placement)) in fresh.into_iter().enumerate() {
            let age = (before + at as u64).saturating_sub(count);
            self.places.insert(path, Spot { placement, age }, cx);
        }
        self.trim(cx);
    }

    /// Место закрытого файла `path` - последним; `None` - место забыто.
    pub(super) fn remember(
        &mut self,
        path: &Path,
        placement: Option<Placement>,
        cx: &mut Cx<Self>,
    ) {
        self.places.remove(&path.to_owned(), cx);
        if let Some(placement) = placement {
            self.aged += 1;
            let age = self.aged;
            self.places
                .insert(path.to_owned(), Spot { placement, age }, cx);
        }
        self.trim(cx);
    }

    /// Самые давние места сверх предела забыты.
    fn trim(&mut self, cx: &mut Cx<Self>) {
        let over = self.places.iter().count().saturating_sub(PLACES);
        let mut ages: Vec<(u64, PathBuf)> = (self.places.iter())
            .map(|(path, spot)| (spot.age, path.clone()))
            .collect();
        ages.sort();
        for (_, path) in ages.into_iter().take(over) {
            self.places.remove(&path, cx);
        }
    }

    /// Места другого проекта забыты.
    fn forget_places(&mut self, cx: &mut Cx<Self>) {
        let paths: Vec<PathBuf> = self.places.iter().map(|(path, _)| path.clone()).collect();
        for path in paths {
            self.places.remove(&path, cx);
        }
    }

    /// Найдено спасённое для проекта `root` (пустой - окна без проекта): вопрос, восстановить ли.
    pub(super) fn found(
        &mut self,
        root: PathBuf,
        answer: Answer<Vec<RescuedFile>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(found) | Answer::Cached(found)) = answer else {
            return;
        };
        if self.root.as_ref() != Some(&root) || found.is_empty() {
            return;
        }
        let names: Vec<String> = found
            .iter()
            .map(|rescued| pepe_lib::infra::util::name(&rescued.path))
            .collect();
        let question = Question {
            title: Phrase::RescueFound(found.len()).to_string(),
            name: names.join(", "),
            text: t(Label::RestoreHint).into(),
            options: vec![
                Choice::danger(t(Label::Discard)),
                Choice::new(t(Label::Restore)),
            ],
            primary: RESTORE,
            warning: true,
            size: Size::Wide,
            ..Question::default()
        };
        self.found = found;
        cx.ask::<Popup>(Ask::Question(question), ASKED, SessionMsg::Restore);
    }

    /// Ответ о спасённом: восстановить - текст каждому файлу, отбросить - забыть то, о чём
    /// спрашивали.
    pub(super) fn restore(&mut self, reply: Reply<Picked>, cx: &mut Cx<Self>) {
        let found = std::mem::take(&mut self.found);
        let Reply::Answered(Picked::Option { option, .. }) = reply else {
            return;
        };
        match option {
            RESTORE => {
                for RescuedFile { path, text } in found {
                    self.restored.insert(path.clone(), text.clone());
                    cx.send(TextsMsg::Rescued { path, text });
                }
            }
            DISCARD => self.forget_rescued(found, cx),
            _ => {}
        }
    }

    /// Спасённое `files` больше не нужно - если, когда до него дойдёт полоса записи, оно то же:
    /// спасённое при сбое позже остаётся.
    pub(super) fn forget_rescued(&self, files: Vec<RescuedFile>, cx: &mut Cx<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let job = move |world: &dyn crate::system::System| world.forget_rescued(&root, &files);
        cx.query(Query::new(WorkQueue::Writes, job).in_slot(FORGET), |_| {
            SessionMsg::Kept
        });
    }
}

/// Сеанс из текста его файла; файлы, которых с прошлого сеанса не стало, не открываются.
fn resume(text: &[u8], world: &dyn crate::system::System) -> Resume {
    let lines = || text.split(|&byte| byte == b'\n');
    let of = |kind: &str| {
        let paths =
            lines().filter_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

        paths
            .map(|path| PathBuf::from(os_str(path)))
            .collect::<Vec<_>>()
    };
    let file = |path: &PathBuf| matches!(world.stamp(path), Ok(Some(_))) && !world.is_dir(path);
    let exist = |kind| of(kind).into_iter().filter(file).collect();
    let share = (lines())
        .filter_map(|line| std::str::from_utf8(line.strip_prefix(b"share ")?).ok())
        .find_map(|share| share.trim().parse().ok());

    Resume {
        dirs: of("dir"),
        tabs: exist("tab"),
        sides: exist("side"),
        shown: of("shown").pop(),
        other: of("other").pop(),
        share,
        hidden: lines().any(|line| line == b"hidden"),
        encodings: encodings(text),
        wraps: wraps(text),
        places: places(text),
    }
}
