//! Выбор проекта: открытие, выбор папки, недавние проекты, стартовый экран, меню проекта.

use super::*;
use crate::exec::view::EDITOR;

/// Действия открытого проекта, которые предлагает его меню, и пояснения к ним.
const PROJECT_ACTIONS: [(KeyAction, UiText); 3] = [
    (KeyAction::FindSymbol, UiText::InAllFiles),
    (KeyAction::FindSymbolInFile, UiText::InShownFile),
    (KeyAction::PanelOutline, UiText::InPanel),
];

impl Session {
    /// Открывает проект `root` в этом окне; о правках в прежнем спросит `UnsavedChanges`.
    pub(super) fn open(&mut self, root: PathBuf, cx: &mut Cx<Self>) {
        cx.ask::<UnsavedChanges>(CanSwitchProject, SWITCH_PROJECT, move |reply| {
            SessionMsg::SwitchAnswered {
                root: root.clone(),
                reply,
            }
        });
    }

    /// Открывает системное окошко выбора папки, если оно ещё не открыто.
    pub(super) fn choose_folder(&mut self, cx: &mut Cx<Self>) {
        let indicators = cx.read::<WorkIndicators>(&()).into_iter().flatten();
        if indicators
            .into_iter()
            .any(|(indicator, _)| *indicator == WorkIndicator::ChoosingFolder)
        {
            return;
        }
        let query = Query::new(WorkQueue::Programs, |system| system.choose_folder());
        cx.query(
            query
                .in_slot(CHOOSE_FOLDER)
                .indicator(WorkIndicator::ChoosingFolder),
            SessionMsg::FolderChosen,
        );
    }

    pub(super) fn recent(&self) -> &[(PathBuf, String)] {
        self.recent_projects
            .get(&())
            .map_or(&[], |recent_projects| &recent_projects.recent)
    }

    pub(super) fn selected(&self) -> usize {
        self.recent_projects
            .get(&())
            .map_or(0, |recent_projects| recent_projects.selected)
    }

    /// Показывает стартовый экран, пока нет ни проекта, ни открытых файлов, иначе убирает его.
    pub(super) fn update_welcome(&mut self, cx: &mut Cx<Self>) {
        let should_show = self.project().is_none() && cx.ids::<Text>().next().is_none();
        match (should_show, self.welcome.get(&()).is_some()) {
            (true, false) => _ = self.welcome.insert((), Welcome, cx),
            (false, true) => _ = self.welcome.remove(&(), cx),
            _ => {}
        }
    }

    /// Строки меню проекта (недавние проекты, кроме открытого, выбор папки и действия открытого
    /// проекта) и каталоги этих проектов по порядку строк.
    fn project_menu_rows(&self) -> (Vec<Item>, Vec<PathBuf>) {
        let root = self.project();
        let recent = self.recent().iter().filter(|(path, _)| Some(path) != root);
        let (mut items, roots): (Vec<_>, Vec<_>) = (recent.take(POPUP_ROWS))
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
        items.push(Item {
            text: t(UiText::OpenFolderDots).into(),
            detail: t(UiText::InNewWindow).into(),
            key: Some(KeyAction::ProjectOpen),
            icon: Some(ItemIcon::FolderOpen),
            ..Item::default()
        });
        if root.is_some() {
            items.extend(PROJECT_ACTIONS.map(|(action, detail)| Item {
                text: action.name().into(),
                detail: t(detail).into(),
                key: Some(action),
                icon: Some(ItemIcon::Search),
                ..Item::default()
            }));
        }

        (items, roots)
    }

    /// Открывает меню проекта под заголовком: у точки нажатия, а без неё у левого края окна.
    /// Недавний проект откроется в этом окне, выбранная папка - в новом.
    pub(super) fn project_menu(&mut self, cause: OpenCause, at: Option<Point>, cx: &mut Cx<Self>) {
        let (items, roots) = self.project_menu_rows();
        let mut point = project_menu_point(&cx.views()).unwrap_or_default();
        point.x = at.map_or(0.0, |at| at.x);
        let anchor = Anchor::Point(point);
        let request = MenuRequest {
            cause: Some(cause),
            anchor,
            items,
            two_line_rows: true,
            locations_header: None,
        };
        self.menu_projects = Some(roots);
        cx.ask::<Popup>(
            PopupRequest::Menu(request),
            PROJECT_MENU,
            SessionMsg::ProjectMenuAnswered,
        );
    }

    /// Пользователь ответил в меню проекта: открывает проект или выбор папки, исполняет действие
    /// либо убирает проект из недавних.
    pub(super) fn project_menu_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        match reply {
            Reply::Answered(PopupAnswer::Item { item, .. }) => {
                let roots = self.menu_projects.take().unwrap_or_default();
                match (roots.get(item), item.checked_sub(roots.len() + 1)) {
                    (Some(root), _) => self.open(root.clone(), cx),
                    (None, Some(index)) => {
                        let (action, _) = PROJECT_ACTIONS[index];
                        cx.act(Action::Key(action), HitSpot::Unnamed, EDITOR);
                    }
                    (None, None) => self.choose_folder(cx),
                }
            }
            Reply::Answered(PopupAnswer::RemoveItem(item)) => {
                let root = self
                    .menu_projects
                    .as_ref()
                    .and_then(|roots| roots.get(item))
                    .cloned();
                if let Some(root) = root {
                    self.forget_recent(&root, cx);
                }
            }
            Reply::Answered(PopupAnswer::Filter(_)) => {}
            _ => self.menu_projects = None,
        }
    }

    /// Убирает проект `root` из недавних и сразу записывает список. Открытый проект не убирается,
    /// сама папка не трогается. Выбор на стартовом экране и в меню переходит на соседнюю строку.
    pub(super) fn forget_recent(&mut self, root: &Path, cx: &mut Cx<Self>) {
        if self.project().is_some_and(|open_root| open_root == root) {
            return;
        }
        let Some(index) = self.recent().iter().position(|(path, _)| path == root) else {
            return;
        };
        if let Some(recent_projects) = self.recent_projects.get_mut(&(), cx) {
            recent_projects.recent.remove(index);
            // Строка 0 - "Открыть папку", проекты идут с первой.
            if recent_projects.selected > index + 1 {
                recent_projects.selected -= 1;
            }
            recent_projects.selected = recent_projects.selected.min(recent_projects.recent.len());
        }
        if self.menu_projects.is_some() {
            let (items, roots) = self.project_menu_rows();
            self.menu_projects = Some(roots);
            cx.send(PopupMsg::ReplaceItems {
                owner: ComponentId::Session,
                items,
            });
        }
        let root = root.to_owned();
        let job = move |system: &dyn crate::system::System| {
            let recent_list = system
                .read_state(Path::new(RECENT_FILE))
                .unwrap_or_default();
            system.write_state(&[(PathBuf::from(RECENT_FILE), without(&root, &recent_list))]);
        };
        cx.query(
            Query::new(WorkQueue::Writes, job).in_slot(SAVE_RECENT),
            |_| SessionMsg::StateWritten,
        );
    }

    /// Сколько недавних проектов помещается на стартовом экране.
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

    /// Исполняет клавишу стартового экрана: стрелки переводят выбор по видимым строкам, Enter
    /// открывает выбранное, Delete убирает выбранный проект из недавних.
    pub(super) fn welcome_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let last = self.recent().len().min(self.visible_count(cx));
        let selected = self.selected().min(last);
        let sizes = (last + 1, last + 1);
        if let Some(next) = next_selected(Some(action), selected, sizes, true, |_| false) {
            if let Some(recent_projects) = self.recent_projects.get_mut(&(), cx) {
                recent_projects.selected = next;
            }
            return;
        }
        match action {
            KeyAction::ListAccept => self.open_selected(selected, cx),
            KeyAction::RecentForget => {
                let root = selected
                    .checked_sub(1)
                    .and_then(|index| self.recent().get(index));
                if let Some((root, _)) = root.cloned() {
                    self.forget_recent(&root, cx);
                }
            }
            _ => {}
        }
    }

    /// Открывает строку `selected` стартового экрана: нулевая - выбор папки, остальные - недавние
    /// проекты.
    pub(super) fn open_selected(&mut self, selected: usize, cx: &mut Cx<Self>) {
        if let Some(recent_projects) = self.recent_projects.get_mut(&(), cx) {
            recent_projects.selected = selected;
        }
        match selected
            .checked_sub(1)
            .and_then(|index| self.recent().get(index))
        {
            Some((root, _)) => self.open(root.clone(), cx),
            None => self.choose_folder(cx),
        }
    }

    /// Правая кнопка на недавнем проекте `index` стартового экрана: выбирает его и открывает меню у
    /// точки `at`.
    pub(super) fn recent_project_menu(&mut self, index: usize, at: Point, cx: &mut Cx<Self>) {
        let Some((root, _)) = self.recent().get(index).cloned() else {
            return;
        };
        if let Some(recent_projects) = self.recent_projects.get_mut(&(), cx) {
            recent_projects.selected = index + 1;
        }
        let request = MenuRequest {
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
        cx.ask::<Popup>(PopupRequest::Menu(request), RECENT_MENU, move |reply| {
            let root = root.clone();

            SessionMsg::RecentMenuAnswered { root, reply }
        });
    }

    /// Переводит место под указателем в место стартового экрана.
    pub(super) fn welcome_spot(spot: Option<HitSpot>) -> Option<WelcomeSpot> {
        match spot? {
            HitSpot::EmptyEditorButton(KeyAction::ProjectOpen) => Some(WelcomeSpot::Open),
            HitSpot::Row(index) => Some(WelcomeSpot::Recent(index)),
            HitSpot::RemoveRow(index) => Some(WelcomeSpot::Forget(index)),
            _ => None,
        }
    }
}

/// Недавние проекты, которые ещё есть на диске, с подписью от домашнего каталога.
pub(super) fn recent(system: &dyn crate::system::System) -> Vec<(PathBuf, String)> {
    let recent_list = system
        .read_state(Path::new(RECENT_FILE))
        .unwrap_or_default();
    let home = system.home().unwrap_or_default();
    let existing = parse(&recent_list)
        .into_iter()
        .filter(|path| system.is_dir(path));

    existing
        .map(|path| {
            let label = shorten_home(&path, &home);

            (path, label)
        })
        .collect()
}
