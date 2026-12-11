//! Маршрутизация к всплывающим меню: открытие, выбор, пункты действий, места.

use std::path::{Path, PathBuf};

use pepe_core::Command;
use pepe_ui::keys::{Act, Mods};

use crate::editor::texts::msg::{Aim, How, TextsMsg};
use crate::{
    app::{App, command},
    chrome::menu::{
        Item, Kind, Menu,
        actions::{Action, FORGET, PATH_FORMS, PathForm, TabAction, TreeAction, project_rows},
        keys::{MenuKey, MenuStep},
    },
    editor::panes::msg::{Closing, PanesMsg},
    editor::texts::msg::ScrollAfter,
    frame::derive::layout,
    keymap::pressed::Pressed,
    paint,
    text::Phrase,
};

impl App {
    /// Место открытого списка под указателем.
    pub(crate) fn menu_spot(&self) -> Option<paint::PopupSpot> {
        match self.parts.mouse.hovered_target() {
            paint::Target::Popup(spot) if self.parts.chrome.menu().is_some() => Some(spot),
            _ => None,
        }
    }

    /// Строка открытого списка под указателем.
    pub(crate) fn menu_row(&self) -> Option<usize> {
        match self.menu_spot()? {
            paint::PopupSpot::Row(row) => Some(row),
            paint::PopupSpot::Filter(_) | paint::PopupSpot::Forget(_) | paint::PopupSpot::Name => {
                None
            }
        }
    }

    /// Указатель над открытым списком.
    pub(crate) fn over_menu(&self) -> bool {
        self.parts.chrome.menu().is_some()
            && (self.menu_spot().is_some() || self.parts.mouse.zone() == paint::Zone::Float)
    }

    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, остальные закрывают.
    pub(crate) fn menu_key(&mut self, pressed: &Pressed) {
        let pressed = MenuKey {
            key: &pressed.logical,
            text: pressed.text.as_deref(),
            physical: pressed.physical,
            repeat: pressed.repeat,
            held: pressed.mods.has(Mods::CTRL) || pressed.mods.has(Mods::ALT),
            shift: pressed.mods.has(Mods::SHIFT),
        };
        match command!(self.chrome, |chrome, _| chrome.menu_key(pressed)) {
            Some(MenuStep::Redraw) => self.redraw(),
            Some(MenuStep::ToggleUsage(bit)) => self.toggle_usage(bit),
            Some(MenuStep::Forget(row)) => self.forget_menu_row(row),
            Some(MenuStep::Choose(aside)) => self.choose_menu(None, aside),
            Some(MenuStep::Close) => self.close_menu(),
            Some(MenuStep::Nothing) | None => {}
        }
    }

    /// Нажатие левой кнопки при открытом списке: строка под указателем выполняется, список
    /// закрывается. `false` - нажатие мимо списка: оно достаётся тому, что под указателем.
    pub(crate) fn menu_click(&mut self) -> bool {
        if self.surface.is_none() {
            return false;
        }
        match self.menu_spot() {
            Some(paint::PopupSpot::Filter(bit)) => {
                self.toggle_usage(bit);

                return true;
            }
            Some(paint::PopupSpot::Forget(row)) => {
                self.forget_menu_row(row);

                return true;
            }
            Some(paint::PopupSpot::Name) => return true,
            None if self.over_menu() => return true,
            _ => {}
        }
        let row = self.menu_row();
        if row.is_none() {
            self.close_menu();

            return false;
        }
        self.choose_menu(row, self.parts.mouse.modifiers().shift_key());

        true
    }

    /// Открывает список `menu` вместо открытого; место, открывшее прежний, забывается. Ответ
    /// сервера на прежний вопрос о вариантах ещё нужен, только если новый список - тоже они.
    pub(crate) fn show_menu(&mut self, menu: Menu) {
        self.drop_menu(!menu.completing());
        self.parts.chrome.show_menu(menu);
        self.redraw();
    }

    /// Закрывает открытый список любым путём; место, открывшее его, забывается.
    pub(crate) fn close_menu(&mut self) {
        if self.drop_menu(true).is_some() {
            self.redraw();
        }
    }

    /// Список дополнения без вариантов закрывается; ждущий ответ сервера ещё может его открыть.
    pub(crate) fn fold_completion(&mut self) {
        if self.parts.chrome.menu().is_some_and(Menu::completing) {
            self.drop_menu(false);
            self.redraw();
        }
    }

    /// Выполняет строку `row` открытого списка (без неё - выбранную): клавиша, щелчок, Enter
    /// в списке дополнения. Список закрывается.
    pub(crate) fn choose_menu(&mut self, row: Option<usize>, aside: bool) {
        if let Some(menu) = self.drop_menu(true) {
            self.choose_item(menu, row, aside);
        }
    }

    /// Убирает открытый список и отдаёт его; место, открывшее его, забывается. `cancel` - ответ
    /// сервера на прежний вопрос о вариантах список уже не откроет.
    pub(crate) fn drop_menu(&mut self, cancel: bool) -> Option<Menu> {
        let menu = self.parts.chrome.drop_menu()?;
        if cancel && menu.completing() {
            self.parts.lsp.cancel(|asked| {
                matches!(
                    asked,
                    crate::lsp::language_servers::PendingRequest::Complete(..)
                )
            });
        }

        Some(menu)
    }
}

impl App {
    /// Правая кнопка в редакторе: меню у указателя. Без выделения у единственного курсора он
    /// встаёт под указатель, чтобы действия меню относились к этому месту.
    pub(crate) fn open_menu(&mut self) {
        // Под вопросом о файле меню с правкой текста не открывается.
        if self.question().is_some() {
            return;
        }
        let text = |editor: &&pepe_core::Editor| editor.buffer().is_supported();
        let Some(editor) = self.parts.texts.shown().filter(text) else {
            return;
        };
        let lone = !editor.has_selection() && editor.caret_count() == 1;
        if let (true, Some(cursor)) = (lone, self.pointed(self.parts.mouse.at().y)) {
            self.edit_shown(
                Command::Place {
                    cursor,
                    select: false,
                },
                ScrollAfter::Stay,
            );
        }
        self.focus(false);
        // Без выделения вырезать и копировать нечего, в неправимой вкладке нечего вырезать
        // и некуда вставить: этих строк в меню нет.
        let shown = self.parts.texts.shown();
        let selected = shown.is_some_and(|editor| editor.has_selection());
        let many = shown.is_some_and(|editor| editor.caret_count() > 1);
        let editable = self.parts.texts.editable();
        let docs = self.docs_shown_raw();
        let wraps = self.shown_wraps();
        let actions: Vec<Action> = (Action::ALL.into_iter())
            .filter(|action| match action {
                Action::DocsRaw => docs == Some(false),
                Action::DocsRendered => docs == Some(true),
                Action::SingleCaret => many,
                Action::Wrap => !wraps,
                Action::NoWrap => wraps,
                _ => true,
            })
            .filter(|action| selected || ![Action::Cut, Action::Copy].contains(action))
            .filter(|action| editable || ![Action::Cut, Action::Paste].contains(action))
            .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, act) = action.label();
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (self.parts.mouse.at().x, self.parts.mouse.at().y);
        self.show_menu(Menu::new(at, rows, Kind::Actions(actions)));
    }

    /// Щелчок по кнопке проекта в заголовке: недавние проекты (открываются в этом окне) и выбор
    /// папки (она открывается в новом окне).
    pub(crate) fn project_menu(&mut self) {
        let (rows, projects) = self.project_rows();
        // Список встаёт под заголовком, у точки нажатия.
        let Some(surface) = &self.surface else {
            return;
        };
        let top = layout(&self.parts, surface.window()).title.height;
        let at = (self.parts.mouse.window().x, top as f64);
        let mut menu = Menu::new(at, rows, Kind::Projects(projects)).over_window();
        menu.tall = true;
        self.show_menu(menu);
    }

    /// Строки меню проекта: недавние проекты, кроме текущего, и выбор папки.
    pub(crate) fn project_rows(&self) -> (Vec<Item>, Vec<PathBuf>) {
        let (recent, root) = (self.parts.session.recent(), self.parts.files.tree().root());

        project_rows(recent, root, self.painter.key(Act::ProjectOpen))
    }

    /// Открытое меню проекта вслед за списком недавних.
    pub(crate) fn reload_project_menu(&mut self) {
        if !(self.parts.chrome.menu()).is_some_and(|menu| matches!(menu.kind, Kind::Projects(_))) {
            return;
        }
        let (rows, projects) = self.project_rows();
        self.parts
            .chrome
            .reload_menu(rows, Kind::Projects(projects), None);
    }

    /// Правая кнопка на недавнем проекте стартового экрана: строка выбирается, меню
    /// у указателя.
    pub(crate) fn recent_menu(&mut self) {
        let index = match self.parts.mouse.hovered_target() {
            paint::Target::Welcome(
                paint::WelcomeSpot::Recent(index) | paint::WelcomeSpot::Forget(index),
            ) => index,
            _ => return,
        };
        let Some((root, _)) = self.parts.session.recent().get(index) else {
            return;
        };
        let kind = Kind::Recent(root.clone());
        self.parts.session.pick(index + 1);
        let rows = vec![Item::plain(FORGET, self.painter.key(Act::RecentForget))];
        let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        self.show_menu(Menu::new(at, rows, kind).over_window());
    }

    /// Убирает из недавних проект строки `row` видимого меню проекта; у других строк и
    /// других списков ничего не делает.
    pub(crate) fn forget_menu_row(&mut self, row: usize) {
        let Some(menu) = self.parts.chrome.menu() else {
            return;
        };
        let root = match &menu.kind {
            Kind::Projects(projects) => menu.original(row).and_then(|item| projects.get(item)),
            _ => None,
        };
        if let Some(root) = root.cloned() {
            self.forget_recent(root);
        }
    }

    /// Правая кнопка на вкладке: меню закрытия у указателя.
    pub(crate) fn tab_menu(&mut self) {
        let Some(index) = self.parts.mouse.tab_under() else {
            return;
        };
        self.focus(false);
        let right = self.parts.panes.sides().right(index);
        let rows = (TabAction::ALL.iter())
            .map(|action| {
                let (label, act) = action.label(right);
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        self.show_menu(Menu::new(at, rows, Kind::Tab(index)).over_window());
    }

    /// Правая кнопка на строке дерева файлов: строка выбирается, меню у указателя.
    pub(crate) fn tree_menu(&mut self) {
        let paint::Target::Row(row) = self.parts.mouse.hovered_target() else {
            return;
        };
        let Some(node) = self
            .parts
            .files
            .tree()
            .nodes()
            .get(row)
            .filter(|_| !self.parts.prompt.listing())
        else {
            return;
        };
        let file = !node.dir;
        // Строка среди выделенных оставляет выделение: пункты - о нём.
        self.parts.files.select_for_action(row);
        self.focus(true);
        let clip = self.parts.file_ops.clipped();
        let actions: Vec<TreeAction> = [
            TreeAction::Aside,
            TreeAction::Create,
            TreeAction::Folder,
            TreeAction::Rename,
            TreeAction::Cut,
            TreeAction::Copy,
            TreeAction::Paste,
            TreeAction::Delete,
        ]
        .into_iter()
        .chain(PATH_FORMS.map(TreeAction::Path))
        .filter(|action| file || *action != TreeAction::Aside)
        .filter(|action| clip || *action != TreeAction::Paste)
        .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, act) = action.label();
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        self.show_menu(Menu::new(at, rows, Kind::Tree(actions)).over_window());
    }

    /// Кнопка "+" в шапке панели файлов: меню "Новый файл / Новая папка" под ней.
    pub(crate) fn add_menu(&mut self) {
        let Some(button) = (self.painter.hits())
            .find(paint::Target::Head(paint::HeadSpot::Add))
            .map(|hit| hit.rect)
        else {
            return;
        };
        let actions = vec![TreeAction::Create, TreeAction::Folder];
        let rows = (actions.iter())
            .map(|action| {
                let (label, act) = action.label();
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (
            f64::from(button.left),
            f64::from(button.top) + button.height as f64,
        );
        self.show_menu(Menu::new(at, rows, Kind::Tree(actions)).over_window());
    }

    /// Пути `paths` в виде `form` - в буфер обмена, по строке на путь.
    pub(crate) fn copy_paths(&mut self, paths: &[PathBuf], form: PathForm) {
        let (true, false) = (self.parts.board.ready(), paths.is_empty()) else {
            return;
        };
        let root = self.parts.files.tree().root();
        let lines: Vec<String> = paths.iter().map(|path| form.of(path, root)).collect();
        self.parts.board.copy(lines.join("\n"));
        self.done(Phrase::CopiedText(&lines.join(", ")).to_string());
    }

    /// Выполняет строку `row` списка, а без неё - выбранную клавишами; место из списка мест
    /// с `aside` открывается в соседней панели.
    pub(crate) fn choose_item(&mut self, menu: Menu, row: Option<usize>, aside: bool) {
        let Some(item) = menu.original(row.unwrap_or(menu.picked)) else {
            return;
        };
        self.redraw();
        match menu.kind {
            Kind::Completion(_) => self.insert_completion(menu, row),
            Kind::Projects(projects) => match projects.get(item) {
                Some(root) => self.switch_project(root.clone()),
                None => self.project(crate::project::welcome::Project::Choose),
            },
            Kind::Recent(root) => self.forget_recent(root),
            Kind::Places { mut places, .. } if item < places.len() => {
                let (path, place) = places.swap_remove(item);
                self.acted();
                let how = How::jump(self.records(), aside);
                let at = Some(Aim::center(place, true));
                self.send(TextsMsg::Open { path, at, how });
            }
            Kind::Places { .. } => {}
            Kind::Tab(index) => self.tab_action(index, TabAction::ALL.get(item).copied()),
            Kind::Tree(actions) => self.tree_action(actions.get(item).copied()),
            Kind::Encoding(path) => self.encodings_menu(path, item == 0),
            Kind::Encodings { path, reread, list } => match (list.get(item), reread) {
                (Some(&encoding), true) => self.reread_in(path, encoding),
                (Some(&encoding), false) => self.save_in(path, encoding),
                (None, _) => {}
            },
            Kind::Fixes(asking, mut list) if item < list.len() => {
                self.fix(asking, list.swap_remove(item));
            }
            Kind::Fixes(..) => {}
            Kind::Actions(actions) => self.text_action(actions.get(item).copied()),
        }
    }

    /// Пункт меню вкладки `index`.
    fn tab_action(&mut self, index: usize, action: Option<TabAction>) {
        match action {
            Some(TabAction::Carry) => self.move_tab_to_other_pane(index, None),
            Some(TabAction::Path(form)) => {
                let path = (self.parts.texts.at(self.parts.panes.get(index)))
                    .map(|tab| tab.buffer().path().to_owned());
                self.copy_paths(path.as_slice(), form);
            }
            // Вкладки закрываются в панели той, что под меню.
            Some(action) => {
                let path = self.parts.panes.get(index).map(Path::to_owned);
                if let Some((path, action)) = path.zip(action.close()) {
                    self.send(PanesMsg::Close(Closing::Menu { path, action }));
                }
            }
            None => {}
        }
    }

    /// Пункт меню строки дерева.
    fn tree_action(&mut self, action: Option<TreeAction>) {
        match action {
            Some(TreeAction::Aside) => self.open_aside_picked(),
            Some(TreeAction::Create) => self.ask_create(false),
            Some(TreeAction::Folder) => self.ask_create(true),
            Some(TreeAction::Rename) => self.ask_rename(),
            Some(TreeAction::Cut) => self.clip_files(true),
            Some(TreeAction::Copy) => self.clip_files(false),
            Some(TreeAction::Paste) => self.paste_files(),
            Some(TreeAction::Delete) => self.trash(),
            Some(TreeAction::Path(form)) => {
                let marked = self.parts.files.tree().marked();
                let paths: Vec<PathBuf> = marked.iter().map(|node| node.path.clone()).collect();
                self.copy_paths(&paths, form);
            }
            None => {}
        }
    }

    /// Пункт меню текста по правой кнопке.
    fn text_action(&mut self, action: Option<Action>) {
        let command = match action {
            Some(Action::Blame) => return self.git(crate::vcs::Git::ToggleBlame),
            Some(Action::Cut) => return self.exchange('x'),
            Some(Action::Copy) => return self.exchange('c'),
            Some(Action::Paste) => return self.exchange('v'),
            Some(Action::DocsRaw) => return self.show_docs_raw(true),
            Some(Action::DocsRendered) => return self.show_docs_raw(false),
            Some(Action::Wrap | Action::NoWrap) => return self.toggle_wrap(),
            Some(Action::SelectNext) => Command::SelectNext,
            Some(Action::SelectEvery) => Command::SelectEvery,
            Some(Action::SingleCaret) => Command::SingleCaret,
            None => return,
        };
        self.edit_shown(command, ScrollAfter::Reveal);
    }
}
