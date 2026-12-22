//! Выбор проекта: открытие, недавние, экран приветствия, меню проектов.

use super::*;

impl Session {
    /// Открыть проект `root` в этом окне: о правках прежнего спросит `UnsavedChanges`.
    pub(super) fn open(&mut self, root: PathBuf, cx: &mut Cx<Self>) {
        cx.ask::<UnsavedChanges>(CanSwitchProject, LEAVE, move |reply| {
            SessionMsg::SwitchAnswered {
                root: root.clone(),
                reply,
            }
        });
    }

    /// Окошко выбора папки; одно уже открыто - второго нет.
    pub(super) fn choose(&mut self, cx: &mut Cx<Self>) {
        let working = cx.read::<WorkIndicators>(&()).into_iter().flatten();
        if working
            .into_iter()
            .any(|(indicator, _)| *indicator == WorkIndicator::ChoosingFolder)
        {
            return;
        }
        let chosen = Query::new(WorkQueue::Programs, |system| system.choose_folder());
        cx.query(
            chosen
                .in_slot(CHOOSE)
                .indicator(WorkIndicator::ChoosingFolder),
            SessionMsg::FolderChosen,
        );
    }

    pub(super) fn recent(&self) -> &[(PathBuf, String)] {
        self.recent_projects
            .get(&())
            .map_or(&[], |start| &start.recent)
    }

    pub(super) fn selected(&self) -> usize {
        self.recent_projects
            .get(&())
            .map_or(0, |start| start.selected)
    }

    /// Стартовый экран есть, пока нет ни проекта, ни открытых файлов.
    pub(super) fn welcome(&mut self, cx: &mut Cx<Self>) {
        let wanted = self.project().is_none() && cx.ids::<Text>().next().is_none();
        match (wanted, self.welcome.get(&()).is_some()) {
            (true, false) => _ = self.welcome.insert((), Welcome, cx),
            (false, true) => _ = self.welcome.remove(&(), cx),
            _ => {}
        }
    }

    /// Строки меню проекта: недавние, кроме открытого, и выбор папки; пути по порядку строк.
    fn project_menu_rows(&self) -> (Vec<Item>, Vec<PathBuf>) {
        let root = self.project();
        let recent = self.recent().iter().filter(|(path, _)| Some(path) != root);
        let (mut rows, roots): (Vec<_>, Vec<_>) = (recent.take(POPUP_ROWS))
            .map(|(path, label)| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let item = Item {
                    text: name.unwrap_or_else(|| label.clone()),
                    detail: label.clone(),
                    icon: Some(ItemIcon::Folder),
                    removable: true,
                    ..Item::default()
                };

                (item, path.clone())
            })
            .unzip();
        rows.push(Item {
            text: t(UiText::OpenFolderDots).into(),
            detail: t(UiText::InNewWindow).into(),
            key: Some(KeyAction::ProjectOpen),
            icon: Some(ItemIcon::FolderOpen),
            ..Item::default()
        });

        (rows, roots)
    }

    /// Меню проекта под заголовком у точки нажатия, без неё - у левого края окна: недавние
    /// открываются в этом окне, выбранная папка - в новом.
    pub(super) fn project_menu(&mut self, cause: OpenCause, at: Option<Point>, cx: &mut Cx<Self>) {
        let (items, roots) = self.project_menu_rows();
        let mut under = project_menu_point(&cx.views()).unwrap_or_default();
        under.x = at.map_or(0.0, |at| at.x);
        let anchor = Anchor::Point(under);
        let listing = MenuRequest {
            cause: Some(cause),
            anchor,
            items,
            two_line_rows: true,
            locations_header: None,
        };
        self.menu = Some(roots);
        cx.ask::<Popup>(
            PopupRequest::Menu(listing),
            PROJECT_MENU,
            SessionMsg::ProjectMenuAnswered,
        );
    }

    /// Ответ меню проекта: проект открывается, выбор папки, проект убирается из недавних.
    pub(super) fn project_menu_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        match reply {
            Reply::Answered(PopupAnswer::Item { item, .. }) => {
                let roots = self.menu.take().unwrap_or_default();
                match roots.get(item) {
                    Some(root) => self.open(root.clone(), cx),
                    None => self.choose(cx),
                }
            }
            Reply::Answered(PopupAnswer::RemoveItem(item)) => {
                let root = self
                    .menu
                    .as_ref()
                    .and_then(|roots| roots.get(item))
                    .cloned();
                if let Some(root) = root {
                    self.forget_recent(&root, cx);
                }
            }
            Reply::Answered(PopupAnswer::Filter(_)) => {}
            _ => self.menu = None,
        }
    }

    /// Убирает проект `root` из недавних: открытый не убирается, папка не трогается, файл
    /// списка пишется сразу. Выбор стартового экрана и меню проекта - на соседней строке.
    pub(super) fn forget_recent(&mut self, root: &Path, cx: &mut Cx<Self>) {
        if self.project().is_some_and(|open| open == root) {
            return;
        }
        let Some(index) = self.recent().iter().position(|(path, _)| path == root) else {
            return;
        };
        if let Some(start) = self.recent_projects.get_mut(&(), cx) {
            start.recent.remove(index);
            // Строка 0 - "Открыть папку", проекты - с первой.
            if start.selected > index + 1 {
                start.selected -= 1;
            }
            start.selected = start.selected.min(start.recent.len());
        }
        if self.menu.is_some() {
            let (items, roots) = self.project_menu_rows();
            self.menu = Some(roots);
            cx.send(PopupMsg::ReplaceItems {
                owner: ComponentId::Session,
                items,
            });
        }
        let root = root.to_owned();
        let forgotten = move |system: &dyn crate::system::System| {
            let listed = system.read_state(Path::new(RECENT)).unwrap_or_default();
            system.write_state(&[(PathBuf::from(RECENT), without(&root, &listed))]);
        };
        cx.query(
            Query::new(WorkQueue::Writes, forgotten).in_slot(SAVE_RECENT),
            |_| SessionMsg::StateWritten,
        );
    }

    /// Сколько недавних видно на стартовом экране.
    fn visible_count(&self, cx: &Cx<Self>) -> usize {
        let Some((_, place)) = cx.views().place(&WELCOME) else {
            return 0;
        };
        let mut out = DrawList::default();
        let painter = Painter {
            out: &mut out,
            style: cx.style(),
            fonts: cx.fonts(),
        };

        WelcomeLayout::new(&painter, place.rect.area(), self.recent().len()).fit()
    }

    /// Клавиша стартового экрана: стрелки двигают выбор по видимым строкам, Enter открывает
    /// выбранное, Delete убирает выбранный проект из недавних.
    pub(super) fn welcome_key(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let last = self.recent().len().min(self.visible_count(cx));
        let selected = self.selected().min(last);
        let shape = (last + 1, last + 1);
        if let Some(selected) = next_selected(Some(act), selected, shape, true, |_| false) {
            if let Some(start) = self.recent_projects.get_mut(&(), cx) {
                start.selected = selected;
            }
            return;
        }
        match act {
            KeyAction::ListAccept => self.accept(selected, cx),
            KeyAction::RecentForget => {
                let root = selected.checked_sub(1).and_then(|at| self.recent().get(at));
                if let Some((root, _)) = root.cloned() {
                    self.forget_recent(&root, cx);
                }
            }
            _ => {}
        }
    }

    /// Строка `selected` стартового экрана: первая - выбор папки, остальные - недавние проекты.
    pub(super) fn accept(&mut self, selected: usize, cx: &mut Cx<Self>) {
        if let Some(start) = self.recent_projects.get_mut(&(), cx) {
            start.selected = selected;
        }
        match selected.checked_sub(1).and_then(|at| self.recent().get(at)) {
            Some((root, _)) => self.open(root.clone(), cx),
            None => self.choose(cx),
        }
    }

    /// Правая кнопка на недавнем проекте `index` стартового экрана: строка выбрана, меню - у
    /// точки `at`.
    pub(super) fn recent_project_menu(&mut self, index: usize, at: Point, cx: &mut Cx<Self>) {
        let Some((root, _)) = self.recent().get(index).cloned() else {
            return;
        };
        if let Some(start) = self.recent_projects.get_mut(&(), cx) {
            start.selected = index + 1;
        }
        let listing = MenuRequest {
            cause: Some(OpenCause {
                action: Action::Menu,
                spot: HitSpot::Row(index),
            }),
            anchor: Anchor::Point(at),
            items: vec![Item {
                text: t(UiText::ForgetRecent).into(),
                key: Some(KeyAction::RecentForget),
                ..Item::default()
            }],
            two_line_rows: false,
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(listing), RECENT_MENU, move |reply| {
            let root = root.clone();

            SessionMsg::RecentMenuAnswered { root, reply }
        });
    }

    /// Что стартового экрана под источником указателя.
    pub(super) fn welcome_spot(spot: Option<HitSpot>) -> Option<WelcomeSpot> {
        match spot? {
            HitSpot::EmptyEditorButton(KeyAction::ProjectOpen) => Some(WelcomeSpot::Open),
            HitSpot::Row(index) => Some(WelcomeSpot::Recent(index)),
            HitSpot::RemoveRow(index) => Some(WelcomeSpot::Forget(index)),
            _ => None,
        }
    }
}

/// Недавние проекты, которые есть на диске, с подписью от домашнего каталога.
pub(super) fn recent(system: &dyn crate::system::System) -> Vec<(PathBuf, String)> {
    let listed = system.read_state(Path::new(RECENT)).unwrap_or_default();
    let home = system.home().unwrap_or_default();
    let there = parse(&listed)
        .into_iter()
        .filter(|path| system.is_dir(path));

    there
        .map(|path| {
            let label = shorten_home(&path, &home);

            (path, label)
        })
        .collect()
}
