//! Маршрутизация к панели файлов: дерево, клавиши и мышь в нём, показ и скрытие панели.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Editor;
use pepe_ui::keys::{Act, Mods};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::editor::texts::msg::{How, TextsMsg};
use crate::{
    app::{App, command, screen},
    chrome::menu::actions::PathForm,
    editor::scroll::wheel_of,
    files::files_panel::SEEK_LEAD,
    files::{msg::FilesMsg, tree_keys::TreeStep},
    frame::derive,
    keymap::msg::Press,
    layout::msg::LayoutMsg,
    paint,
};

impl App {
    /// Нажатие в панели файлов: панель принимает клавиши, строка под указателем выбирается;
    /// каталог раскрывается или сворачивается, файл открывается. Шапка переключает дерево
    /// и список, кнопки в ней открывают меню нового и прячут панель; кнопка подвала открывает
    /// настройки, кнопка на полоске спрятанной панели возвращает её.
    pub(crate) fn pick(&mut self) {
        match self.parts.mouse.hovered_target() {
            paint::Target::Footer => self.open_setup(0),
            paint::Target::Head(spot @ paint::HeadSpot::Add) => {
                // Меню встаёт под кнопкой.
                let Some(button) = self.painter.hits().find(paint::Target::Head(spot)) else {
                    return;
                };
                let rect = button.rect;
                let at = (
                    f64::from(rect.left),
                    f64::from(rect.top) + rect.height as f64,
                );
                self.send(FilesMsg::Head { spot, at });
            }
            paint::Target::Head(paint::HeadSpot::Hide) | paint::Target::Rail => self.flip_panel(),
            paint::Target::Head(paint::HeadSpot::Segment(0)) => self.close_listing(),
            paint::Target::Head(_) if self.parts.review.base().is_some() => {
                self.send(crate::vcs::msg::VcsMsg::Review { list: true })
            }
            paint::Target::Row(row) if self.parts.prompt.listing() => {
                self.open_hit(row, self.parts.mouse.modifiers().shift_key());
            }
            paint::Target::Row(row) => {
                self.focus(true);
                let modifiers = self.parts.mouse.modifiers();
                match () {
                    _ if row >= self.parts.files.tree().nodes().len() => {}
                    _ if modifiers.control_key() => self.parts.files.toggle_mark(row),
                    _ if modifiers.shift_key() => self.parts.files.extend(row),
                    _ => self.press_row(row),
                }
                self.redraw();
            }
            _ => {}
        }
    }

    /// Раскрывает или сворачивает каталог в строке `row`; файл открывает и отдаёт клавиши ему.
    pub(crate) fn enter(&mut self, row: usize) {
        match self.parts.files.tree().nodes().get(row) {
            Some(node) if node.dir => {
                // Сворачиваемый каталог и раскрытые под ним уходят из дерева вместе с подписками.
                let nodes = &self.parts.files.tree().nodes()[row..];
                let folded: Vec<PathBuf> = match node.open {
                    true => (nodes.iter())
                        .take_while(|under| under.depth > node.depth || under.path == node.path)
                        .filter(|under| under.open)
                        .map(|under| under.path.clone())
                        .collect(),
                    false => Vec::new(),
                };
                if let Some(dir) = self.parts.files.fold(row) {
                    self.send(FilesMsg::List { dir, quiet: false });
                }
                for dir in folded {
                    let open = |editor: &Editor| editor.buffer().path().parent() == Some(&dir);
                    if !self.parts.texts.iter().any(open) {
                        self.parts.files.unwatch(&dir);
                    }
                }
                // Свёрнутый каталог мог оставить область просмотра ниже последней строки.
                self.parts.files.stop_scroll();
                let page = self.tree_page();
                self.parts.files.scroll_rows(0.0, page);
            }
            Some(node) => {
                let path = node.path.clone();
                self.acted();
                let how = How::jump(self.records(), false);
                self.send(TextsMsg::Open {
                    path,
                    at: None,
                    how,
                });
            }
            None => {}
        }
    }

    /// Shift+Enter в дереве: выбранный файл открывается в соседней панели редактора.
    pub(crate) fn open_aside_picked(&mut self) {
        let node = (self.parts.files.tree().selected())
            .and_then(|row| self.parts.files.tree().nodes().get(row));
        if let Some(path) = node.filter(|node| !node.dir).map(|node| node.path.clone()) {
            self.acted();
            let how = How::jump(self.records(), true);
            self.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }

    /// Клавиша, нажатая, пока клавиши принимает панель файлов: стрелки ходят по дереву,
    /// Enter раскрывает каталог или открывает файл, Escape возвращает клавиши редактору.
    pub(crate) fn browse(&mut self, press: &Press) -> bool {
        let (Some(act), shift) = (press.act, press.held(Mods::SHIFT)) else {
            return true;
        };
        if self.parts.prompt.listing() {
            if self.hit_key(Some(act), true) {
                return true;
            }
            match act {
                Act::ListAccept | Act::ListOpenAside => {
                    self.open_hit(self.parts.prompt.hit(), shift)
                }
                Act::CommonCancel => self.close_listing(),
                _ => {}
            };
            return true;
        }
        match act {
            Act::TreeNewFile => return self.created_by_key(false),
            Act::TreeNewFolder => return self.created_by_key(true),
            Act::TreeRename => {
                self.ask_rename();
                return true;
            }
            // Удержание Delete не считается вторым нажатием.
            Act::TreeDelete if press.repeat => return true,
            Act::TreeDelete => {
                self.trash();
                return true;
            }
            // Пути отмеченных строк (пункты меню строки дерева).
            Act::PathCopy | Act::PathCopyFromRoot | Act::PathCopyName => {
                let form = match act {
                    Act::PathCopy => PathForm::Full,
                    Act::PathCopyFromRoot => PathForm::FromRoot,
                    _ => PathForm::Name,
                };
                let marked = self.parts.files.tree().marked();
                let paths: Vec<PathBuf> = marked.iter().map(|node| node.path.clone()).collect();
                self.copy_paths(&paths, form);
                return true;
            }
            _ => {}
        }
        let page = self.tree_page().floor().max(1.0) as usize;
        let step = command!(self.files, |files, _| files.tree_key(act, shift, page));
        match step.unwrap_or(TreeStep::Nothing) {
            TreeStep::Moved => {}
            TreeStep::Enter(row) => self.enter(row),
            TreeStep::Aside => {
                self.open_aside_picked();
                return true;
            }
            TreeStep::Escape => self.focus(false),
            TreeStep::Nothing => return true,
        }
        // Выбранная строка видна.
        self.parts.files.stop_scroll();
        let page = self.tree_page();
        self.parts.files.reveal(page, 0.0);
        self.parts.blink.restart();
        self.redraw();

        true
    }

    fn created_by_key(&mut self, folder: bool) -> bool {
        self.ask_create(folder);

        true
    }

    /// Кнопка "−" в шапке панели файлов и кнопка "Файлы" на полоске: показанная панель прячется
    /// в полоску у края окна, спрятанная возвращается прежней ширины и принимает клавиши.
    pub(crate) fn flip_panel(&mut self) {
        self.send(LayoutMsg::FlipPanel);
        self.focus(self.parts.layout.split().panel != 0.0);
        self.redraw();
    }

    /// Alt+1: спрятанная панель файлов показывается и принимает клавиши, показанная - принимает
    /// клавиши, а уже принимающая их - прячется.
    pub(crate) fn toggle_panel(&mut self) {
        // Без проекта панели нет: показывать в ней нечего.
        if !self.parts.files.has_project() {
            return;
        }
        match self.parts.layout.split().panel == 0.0 || self.parts.panes.browsing() {
            true => self.flip_panel(),
            false => self.focus(true),
        }
    }

    /// Показывает в дереве каталог или файл `path` проекта: панель показывается, каталоги над
    /// ним и он сам раскрываются, строка выбирается и видна выбранной и без фокуса панели,
    /// дерево прокручивается к ней, как только она появится.
    pub(crate) fn show_in_tree(&mut self, path: PathBuf) {
        let root = self.parts.files.tree().root().to_owned();
        if !self.parts.files.has_project() || path == root || !path.starts_with(&root) {
            return;
        }
        if self.parts.prompt.listing() {
            self.close_listing();
        }
        self.show_panel();
        let opened: HashSet<&Path> = (self.parts.files.tree().nodes().iter())
            .filter(|node| node.open)
            .map(|node| node.path.as_path())
            .collect();
        let dirs = (path.ancestors().skip(usize::from(!path.is_dir())))
            .take_while(|dir| *dir != root)
            .filter(|dir| !opened.contains(dir))
            .map(Path::to_owned)
            .collect::<Vec<_>>();
        self.parts.files.seek(path, dirs);
        self.within(|parts| &mut parts.files, |files, fx| files.unfold(fx));
        self.seek_in_tree();
        self.redraw();
    }

    /// Спрятанная панель файлов показывается прежней ширины.
    pub(crate) fn show_panel(&mut self) {
        self.send(LayoutMsg::ShowPanel);
    }

    /// Строка, которую показывают в дереве, появилась: дерево прокручивается к ней.
    pub(crate) fn seek_in_tree(&mut self) {
        if !self.parts.files.seek_reached() {
            return;
        }
        self.parts.files.stop_scroll();
        let page = self.tree_page();
        self.parts.files.reveal(page, SEEK_LEAD);
    }

    /// Число строк дерева, помещающихся в панель файлов.
    pub(crate) fn tree_page(&self) -> f64 {
        screen(&self.surface).map_or(0.0, |at| {
            let geometry = derive::geometry(&self.parts, at);

            derive::tree_page(&geometry, self.parts.files.has_project())
        })
    }

    /// Клавиши переходят к панели файлов (`browsing`) или к редактору.
    pub(crate) fn focus(&mut self, browsing: bool) {
        if browsing {
            self.parts.files.forget_found();
        }
        if self.parts.panes.set_browsing(browsing) {
            self.parts.blink.restart();
            self.redraw();
        }
    }

    /// Колесо или тачпад над панелью файлов прокручивают дерево.
    pub(crate) fn scroll_tree(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let Some(at) = screen(&self.surface) else {
            return;
        };
        let scale = derive::scale(&self.parts, at);
        // Путь пальцев переводится в строки дерева, а не кода.
        let wheel = wheel_of(delta, phase, paint::row_height(scale) as f64);
        let page = self.tree_page();
        let moved = match self.parts.prompt.listing() {
            true => (self.parts.prompt).wheel_hits(
                wheel,
                Instant::now(),
                page.floor().max(1.0) as usize,
            ),
            false => self.parts.files.wheel(wheel, Instant::now(), page),
        };
        if moved {
            self.redraw();
        }
    }
}
