//! Маршрутизация к всплывающим меню: открытие, выбор, пункты действий, места.

use std::path::PathBuf;

use pepe_core::Command;
use pepe_ui::keys::Act;
use winit::keyboard::{Key, NamedKey};

use crate::{
    app::App,
    chrome::menu::{
        DIGITS, FEW, Item, Kind, Menu,
        actions::{Action, FORGET, PATH_FORMS, PathForm, TabAction, TreeAction},
    },
    editor::{commands::ScrollAfter, layout::layout},
    paint,
    text::{Phrase, Text, t},
};

impl App {
    /// Место открытого списка под указателем.
    pub(crate) fn menu_spot(&self) -> Option<paint::PopupSpot> {
        match self.mouse.hovered_target() {
            paint::Target::Popup(spot) if self.chrome.menu().is_some() => Some(spot),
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
        self.chrome.menu().is_some()
            && (self.menu_spot().is_some() || self.mouse.zone() == paint::Zone::Float)
    }

    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, остальные закрывают.
    pub(crate) fn menu_key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        (physical, repeat): (winit::keyboard::PhysicalKey, bool),
    ) {
        let held = self.mouse.modifiers().control_key() || self.mouse.modifiers().alt_key();
        let Some(menu) = self.chrome.menu_mut() else {
            return;
        };
        // Цифра в списке использований переключает вид мест, а не набирается.
        let digit = match physical {
            winit::keyboard::PhysicalKey::Code(code) => {
                DIGITS.iter().position(|&place| place == code)
            }
            _ => None,
        };
        if menu.usages()
            && !held
            && let Some(bit) = digit
        {
            return self.toggle_usage(bit);
        }
        // Delete в меню проекта и в меню недавнего проекта убирает проект из недавних.
        if *key == Key::Named(NamedKey::Delete)
            && matches!(menu.kind, Kind::Projects(_) | Kind::Recent(_))
        {
            let picked = menu.picked;
            match &menu.kind {
                _ if repeat => {}
                Kind::Projects(_) => self.forget_menu_row(picked),
                _ => self.choose_menu(None, false),
            }
            return;
        }
        // Набранное, пока список открыт, - быстрый поиск по его строкам.
        match (key, text) {
            (Key::Named(NamedKey::Backspace), _) if !menu.filter.is_empty() => {
                menu.filter.pop();
                menu.refilter();
                return self.redraw();
            }
            (Key::Named(NamedKey::Escape), _) => return self.close_menu(),
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
                menu.filter.push_str(text);
                menu.refilter();
                return self.redraw();
            }
            _ => {}
        }
        let count = menu.count();
        let enter = matches!(key, Key::Named(NamedKey::Enter));
        let moved = crate::editor::keys::pick(key, menu.picked, (count, FEW), true, |_| false);
        match key {
            // Пустой после фильтра список остальные клавиши не трогают: правят набранное или Esc.
            _ if count == 0 => return self.redraw(),
            _ if let Some(picked) = moved => menu.picked = picked,
            _ if enter => {
                let aside = self.mouse.modifiers().shift_key();
                self.choose_menu(None, aside);
                return;
            }
            _ => return self.close_menu(),
        }
        // Выбранная строка остаётся видимой.
        menu.scroll.show(menu.picked, FEW);
        self.redraw();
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
        self.choose_menu(row, self.mouse.modifiers().shift_key());

        true
    }

    /// Открывает список `menu` вместо открытого; место, открывшее прежний, забывается. Ответ
    /// сервера на прежний вопрос о вариантах ещё нужен, только если новый список - тоже они.
    pub(crate) fn show_menu(&mut self, menu: Menu) {
        self.drop_menu(!menu.completing());
        self.chrome.show_menu(menu);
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
        if self.chrome.menu().is_some_and(Menu::completing) {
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
        let menu = self.chrome.take_menu()?;
        let opened = match menu.completing() {
            true => crate::chrome::toggle_buttons::OpenOverlay::Completion,
            false => crate::chrome::toggle_buttons::OpenOverlay::Menu,
        };
        self.chrome.forget_opener(opened);
        if cancel && menu.completing() {
            self.lsp.cancel(|asked| {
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
        let Some(editor) = self.tabs.shown().filter(text) else {
            return;
        };
        let lone = !editor.has_selection() && editor.caret_count() == 1;
        if let (true, Some(cursor)) = (lone, self.pointed(self.mouse.at().y)) {
            self.apply_silently(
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
        let shown = self.tabs.get(self.tabs.active());
        let selected = shown.is_some_and(|editor| editor.has_selection());
        let many = shown.is_some_and(|editor| editor.caret_count() > 1);
        let editable = self.editable();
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
        let at = (self.mouse.at().x, self.mouse.at().y);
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
        let top = layout(surface.window(), self.split).title.height;
        let at = (self.mouse.window().x, top as f64);
        let mut menu = Menu::new(at, rows, Kind::Projects(projects)).over_window();
        menu.tall = true;
        self.show_menu(menu);
    }

    /// Строки меню проекта: недавние проекты, кроме текущего, и выбор папки.
    pub(crate) fn project_rows(&self) -> (Vec<Item>, Vec<PathBuf>) {
        let root = self.files.tree().root();
        let recent = self
            .session
            .recent()
            .iter()
            .filter(|(path, _)| path != root)
            .take(FEW);
        let (mut rows, projects): (Vec<_>, Vec<_>) = recent
            .map(|(path, label)| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let item = Item {
                    text: name.unwrap_or_else(|| label.clone()),
                    sub: label.clone(),
                    sign: Some(paint::Sign::Icon(paint::Icon::Folder)),
                    forget: true,
                    ..Item::default()
                };

                (item, path.clone())
            })
            .unzip();
        rows.push(Item {
            sub: t(Text::InNewWindow).into(),
            sign: Some(paint::Sign::Icon(paint::Icon::FolderOpen)),
            ..Item::plain(t(Text::OpenFolderDots), self.painter.key(Act::ProjectOpen))
        });

        (rows, projects)
    }

    /// Открытое меню проекта вслед за списком недавних.
    pub(crate) fn reload_project_menu(&mut self) {
        if !(self.chrome.menu()).is_some_and(|menu| matches!(menu.kind, Kind::Projects(_))) {
            return;
        }
        let (rows, projects) = self.project_rows();
        if let Some(menu) = self.chrome.menu_mut() {
            menu.reload(rows, Kind::Projects(projects));
        }
    }

    /// Правая кнопка на недавнем проекте стартового экрана: строка выбирается, меню
    /// у указателя.
    pub(crate) fn recent_menu(&mut self) {
        let index = match self.mouse.hovered_target() {
            paint::Target::Welcome(
                paint::WelcomeSpot::Recent(index) | paint::WelcomeSpot::Forget(index),
            ) => index,
            _ => return,
        };
        let Some((root, _)) = self.session.recent().get(index) else {
            return;
        };
        let kind = Kind::Recent(root.clone());
        self.session.pick(index + 1);
        let rows = vec![Item::plain(FORGET, self.painter.key(Act::RecentForget))];
        let at = (self.mouse.window().x, self.mouse.window().y);
        self.show_menu(Menu::new(at, rows, kind).over_window());
    }

    /// Убирает из недавних проект строки `row` видимого меню проекта; у других строк и
    /// других списков ничего не делает.
    pub(crate) fn forget_menu_row(&mut self, row: usize) {
        let Some(menu) = self.chrome.menu() else {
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
        let Some(index) = self.mouse.tab_under() else {
            return;
        };
        self.focus(false);
        let right = self.tabs.panes().right(index);
        let rows = (TabAction::ALL.iter())
            .map(|action| {
                let (label, act) = action.label(right);
                Item::plain(label, self.painter.key(act))
            })
            .collect();
        let at = (self.mouse.window().x, self.mouse.window().y);
        self.show_menu(Menu::new(at, rows, Kind::Tab(index)).over_window());
    }

    /// Правая кнопка на строке дерева файлов: строка выбирается, меню у указателя.
    pub(crate) fn tree_menu(&mut self) {
        let paint::Target::Row(row) = self.mouse.hovered_target() else {
            return;
        };
        let Some(node) = self
            .files
            .tree()
            .nodes()
            .get(row)
            .filter(|_| !self.find.listing())
        else {
            return;
        };
        let file = !node.dir;
        // Строка среди выделенных оставляет выделение: пункты - о нём.
        self.files.select_for_action(row);
        self.focus(true);
        let clip = self.file_ops.clipped();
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
        let at = (self.mouse.window().x, self.mouse.window().y);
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
        let (Some(clipboard), false) = (&self.clipboard, paths.is_empty()) else {
            return;
        };
        let root = self.files.tree().root();
        let lines: Vec<String> = paths.iter().map(|path| form.of(path, root)).collect();
        clipboard.copy(lines.join("\n"));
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
                let (file, place) = places.swap_remove(item);
                match aside {
                    true => self.go_aside(file, Some(place), true),
                    false => self.go_served(file, place),
                }
            }
            Kind::Places { .. } => {}
            Kind::Tab(index) => match TabAction::ALL.get(item) {
                Some(TabAction::Carry) => self.move_tab_to_other_pane(index, None),
                Some(&TabAction::Path(form)) => {
                    let path = self
                        .tabs
                        .get(index)
                        .map(|tab| tab.buffer().path().to_owned());
                    self.copy_paths(path.as_slice(), form);
                }
                // Вкладки закрываются в панели той, что под меню.
                Some(&action) => {
                    let pane = self.tabs.panes().own(index, self.tabs.len());
                    self.close_tabs(|other| pane.contains(&other) && action.closes(index, other));
                }
                None => {}
            },
            Kind::Tree(actions) => match actions.get(item) {
                Some(TreeAction::Aside) => self.open_aside_picked(),
                Some(TreeAction::Create) => self.ask_create(false),
                Some(TreeAction::Folder) => self.ask_create(true),
                Some(TreeAction::Rename) => self.ask_rename(),
                Some(TreeAction::Cut) => self.clip_files(true),
                Some(TreeAction::Copy) => self.clip_files(false),
                Some(TreeAction::Paste) => self.paste_files(),
                Some(TreeAction::Delete) => self.trash(),
                Some(&TreeAction::Path(form)) => {
                    let marked = self.files.tree().marked();
                    let paths: Vec<PathBuf> = marked.iter().map(|node| node.path.clone()).collect();
                    self.copy_paths(&paths, form);
                }
                None => {}
            },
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
            Kind::Actions(actions) => match actions.get(item) {
                Some(Action::Blame) => self.git(crate::vcs::Git::ToggleBlame),
                Some(Action::Cut) => self.exchange('x'),
                Some(Action::Copy) => self.exchange('c'),
                Some(Action::Paste) => self.exchange('v'),
                Some(Action::DocsRaw) => self.show_docs_raw(true),
                Some(Action::DocsRendered) => self.show_docs_raw(false),
                Some(Action::SelectNext) => {
                    self.apply_silently(Command::SelectNext, ScrollAfter::Reveal);
                }
                Some(Action::SelectEvery) => {
                    self.apply_silently(Command::SelectEvery, ScrollAfter::Reveal);
                }
                Some(Action::SingleCaret) => {
                    self.apply_silently(Command::SingleCaret, ScrollAfter::Reveal);
                }
                Some(Action::Wrap | Action::NoWrap) => self.toggle_wrap(),
                None => {}
            },
        }
    }
}
