//! Ввод дерева панели файлов (C29): клавиши (ход по строкам, выделение с Shift, раскрытие и
//! сворачивание каталогов), нажатие и протяжка строк, колесо, показ пути в дереве.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_ui::keys::{Act, Context, Mods};

use crate::app::ask::Ticket;
use crate::app::{Answer, Cx, Fx};
use crate::chrome::notice::msg::NoticeMsg;
use crate::chrome::popup::msg::{MenuView, PopupMsg};
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::editor::panes::msg::PathForm;
use crate::editor::scroll::WheelInput;
use crate::editor::texts::msg::{How, TextsMsg};
use crate::files::file_ops::{
    FileOps,
    msg::{FileOpsAnswer, FileOpsMsg},
};
use crate::files::{Files, file_moves::SCROLL_STEP, files_panel::SEEK_LEAD, msg::FilesMsg};
use crate::frame::derive::{Geometry, tree_page};
use crate::keymap::msg::Gesture;
use crate::layout::msg::LayoutMsg;
use crate::paint::{self, HeadSpot, Target, Zone};
use crate::search::prompt::msg::PromptMsg;
use crate::text::{Phrase, Text, t};
use pepe_lib::files::file_moves::drop_dir;

/// Что делать после клавиши в дереве.
#[derive(Debug, PartialEq)]
enum TreeStep {
    /// Выбор сдвинулся: выбранная строка показывается.
    Moved,
    /// Раскрыть, свернуть каталог строки или открыть её файл.
    Enter(usize),
    /// Открыть выбранное в соседней панели.
    Aside,
    Nothing,
}

impl Files {
    /// Ввод дерева: нажатия, протяжка, клавиши и меню, колесо, показ в дереве; выбор и
    /// перечитывание после действий с файлами.
    pub(super) fn input(&mut self, msg: FilesMsg, cx: &Cx, fx: &mut Fx<Files>) {
        match msg {
            FilesMsg::Menu { row, at } => self.row_menu(row, at, fx),
            FilesMsg::Head { spot, at } => self.head(spot, at, fx),
            FilesMsg::Step(act) => self.tree_act(act, cx, fx),
            FilesMsg::Press { row, mods, at } => self.press(row, mods, at, fx),
            FilesMsg::Pull {
                at,
                over,
                zone,
                copy,
            } => self.pulled((at, over, zone), copy, cx, fx),
            FilesMsg::Release { copy } => self.released(copy, cx, fx),
            FilesMsg::CancelDrag => {
                if self.cancel_drag() {
                    fx.redraw();
                }
            }
            FilesMsg::Wheel(wheel) => self.rolled(wheel, cx, fx),
            FilesMsg::ShowInTree(path) => self.show_in_tree(path, cx, fx),
            FilesMsg::MarkAll => {
                self.found = None;
                self.tree.mark_all();
                fx.redraw();
            }
            FilesMsg::Answered(ticket, Answer::Board(answer)) => self.copied(ticket, *answer, fx),
            FilesMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
            FilesMsg::Reread(path) => self.reread(&path, fx),
            FilesMsg::Choose(paths) => {
                self.tree.choose_all(paths);
                fx.redraw();
            }
            _ => {}
        }
    }

    /// Действие `act` в дереве; `shift` - с Shift, `page` - строк на страницу.
    fn tree_key(&mut self, act: Act, shift: bool, page: usize) -> TreeStep {
        let row = self.tree().selected();
        let node = row.and_then(|row| self.tree().nodes().get(row));
        let folder = node.map(|node| (node.dir, node.open));
        let shape = (self.tree().nodes().len(), page);
        let moved = match row {
            Some(row) => crate::editor::keys::pick(Some(act), row, shape, true, |_| false),
            // Без выбранной строки любая клавиша списка выбирает первую.
            None => crate::editor::keys::pick(Some(act), 0, shape, true, |_| false).map(|_| 0),
        };
        match (act, row) {
            _ if let Some(moved) = moved
                && shift =>
            {
                self.extend(moved)
            }
            _ if let Some(moved) = moved => self.select(moved),
            (Act::ListOpenAside, Some(_)) => return TreeStep::Aside,
            (Act::ListAccept, Some(_)) if shift => return TreeStep::Aside,
            (Act::ListAccept, Some(row)) => return TreeStep::Enter(row),
            // Вправо: свёрнутый каталог раскрывается, с раскрытого выбор идёт внутрь.
            (Act::TreeExpand, Some(row)) if folder == Some((true, false)) => {
                return TreeStep::Enter(row);
            }
            (Act::TreeExpand, Some(row)) if self.tree().parent(row + 1) == Some(row) => {
                self.step(1);
            }
            // Влево: раскрытый каталог сворачивается, с остальных строк выбор идёт на их каталог.
            (Act::TreeCollapse, Some(row)) if folder == Some((true, true)) => {
                return TreeStep::Enter(row);
            }
            (Act::TreeCollapse, Some(row)) => {
                if let Some(parent) = self.tree().parent(row) {
                    self.select(parent);
                }
            }
            _ => return TreeStep::Nothing,
        }
        // Клавиши показывают выбранную строку: оставшийся доезд колеса её не уносит.
        self.stop_scroll();

        TreeStep::Moved
    }

    /// Клавиша дерева `act` (C29 шаг 12): шаг по строкам, раскрытие, открытие файла; выбранная
    /// строка видна.
    fn walk(&mut self, act: Act, cx: &Cx, fx: &mut Fx<Files>) {
        if self.hits_shown {
            return;
        }
        self.found = None;
        let shift = matches!(act, Act::ListExtendUp | Act::ListExtendDown);
        let page = tree_page(&cx.geometry, self.has_project());
        match self.tree_key(act, shift, page.floor().max(1.0) as usize) {
            TreeStep::Moved => {}
            TreeStep::Enter(row) => self.enter(row, cx, fx),
            TreeStep::Aside => return self.open_aside(fx),
            TreeStep::Nothing => return,
        }
        self.stop_scroll();
        self.reveal(page, 0.0);
        fx.redraw();
    }

    /// Раскрывает или сворачивает каталог в строке `row` (свёрнутые под ним без открытых файлов
    /// больше не отслеживаются); файл открывается (C29 шаг 10).
    fn enter(&mut self, row: usize, cx: &Cx, fx: &mut Fx<Files>) {
        let Some(node) = self.tree.nodes().get(row) else {
            return;
        };
        if !node.dir {
            let path = node.path.clone();
            let how = How::jump(true, false);
            return fx.to(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
        // Сворачиваемый каталог и раскрытые под ним уходят из дерева вместе с подписками.
        let folded: Vec<PathBuf> = match node.open {
            true => (self.tree.nodes()[row..].iter())
                .take_while(|under| under.depth > node.depth || under.path == node.path)
                .filter(|under| under.open)
                .map(|under| under.path.clone())
                .collect(),
            false => Vec::new(),
        };
        if let Some(dir) = self.fold(row) {
            self.list(dir, false, fx);
        }
        for dir in folded {
            if !self.opened.iter().any(|path| path.parent() == Some(&dir)) {
                self.unwatch(&dir);
            }
        }
        // Свёрнутый каталог мог оставить область просмотра ниже последней строки.
        self.stop_scroll();
        self.scroll_rows(0.0, tree_page(&cx.geometry, self.has_project()));
        fx.redraw();
    }

    /// Кнопка отпущена (`copy` - с Ctrl): без протяжки нажатая строка раскрывается или
    /// открывается (среди нескольких выделенных - выбирается), после протяжки выделенное ложится
    /// в папку под указателем.
    fn released(&mut self, copy: bool, cx: &Cx, fx: &mut Fx<Files>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        fx.redraw();
        if drag.moving {
            if let Some(dir) = drag.target {
                let paths = drag.paths;
                fx.to(FileOpsMsg::Transfer { paths, dir, copy });
            }
            return;
        }
        let row = drag.row;
        if row < self.tree.nodes().len() {
            if drag.keep {
                self.tree.select(row);
            }
            self.enter(row, cx, fx);
        }
    }

    /// Строка `row` выбирается одна, если она не среди выделенных.
    fn select_for_action(&mut self, row: usize) {
        if !self.tree.is_marked(row) {
            self.tree.select(row);
        }
    }

    /// Выбранный файл открывается в соседней панели редактора.
    fn open_aside(&mut self, fx: &mut Fx<Files>) {
        let node = (self.tree.selected()).and_then(|row| self.tree.nodes().get(row));
        if let Some(path) = node.filter(|node| !node.dir).map(|node| node.path.clone()) {
            let how = How::jump(true, true);
            fx.to(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }

    /// Нажата строка `row` с `mods` в точке окна `at` (C29 шаг 5): Ctrl - отметка, Shift -
    /// выделение до неё, иначе строка нажата и её можно протянуть.
    fn press(&mut self, row: usize, mods: Mods, at: (f64, f64), fx: &mut Fx<Files>) {
        if row >= self.tree.nodes().len() {
            return;
        }
        self.found = None;
        match () {
            _ if Gesture::TreeMark.held(mods) => self.toggle_mark(row),
            _ if Gesture::TreeRange.held(mods) => self.extend(row),
            _ => self.press_row(row, at),
        }
        fx.redraw();
    }

    /// Указатель в точке окна `at` над строкой `over` и частью окна `zone` при нажатых строках
    /// (C29 шаг 8): дальше порога - протяжка, папка броска - по своему дереву, у края дерева -
    /// прокрутка по сроку.
    fn pulled(
        &mut self,
        (at, over, zone): ((f64, f64), Option<usize>, Zone),
        copy: bool,
        cx: &Cx,
        fx: &mut Fx<Files>,
    ) {
        let far = cx.geometry.scale * crate::editor::panes::tab_drag::TAB_DRAG_START;
        let hot = over.map_or(Target::Nothing, Target::Row);
        let dir = drop_dir(&self.tree, hot, zone).filter(|_| !self.hits_shown);
        let edge = edge_speed(at, &cx.geometry, self.has_project()) != 0.0;
        let Some((moving, _)) = self.pull((at, far), (dir, over, copy), cx.now) else {
            return;
        };
        if let Some(drag) = self.drag.as_mut() {
            drag.edge = edge.then_some((at, zone, copy));
            match edge {
                true => _ = drag.scrolled.get_or_insert(cx.now),
                false => drag.scrolled = None,
            }
        }
        if moving {
            fx.redraw();
        }
    }

    /// Срок протяжки у края (C29 шаг 16): папка броска - по строке под указателем, затем шаг
    /// прокрутки к `now`.
    pub(super) fn edge_scrolled(&mut self, now: Instant, cx: &Cx, fx: &mut Fx<Files>) {
        let drag = self.drag.as_mut().filter(|drag| drag.moving);
        let Some((Some((at, zone, copy)), drag)) = drag.map(|drag| (drag.edge, drag)) else {
            return;
        };
        let Some(before) = drag.scrolled.replace(now) else {
            return;
        };
        let project = self.has_project();
        let speed = edge_speed(at, &cx.geometry, project);
        let lines = speed * (now - before).as_secs_f64().min(SCROLL_STEP);
        let over = self.row_at(at.1, &cx.geometry, project);
        self.pulled((at, over, zone), copy, cx, fx);
        self.stop_scroll();
        self.scroll_rows(lines, tree_page(&cx.geometry, project));
        fx.redraw();
    }

    /// Строка дерева на высоте `y` окна при нынешней прокрутке.
    fn row_at(&self, y: f64, geometry: &Geometry, project: bool) -> Option<usize> {
        let scale = geometry.scale as f32;
        let head = match project {
            true => paint::footer_height(scale),
            false => 0,
        };
        let y = y - f64::from(geometry.panel.top) - head as f64;
        let row = self.tree.top() + y / paint::row_height(scale) as f64;

        (y >= 0.0 && row < self.tree.nodes().len() as f64).then_some(row as usize)
    }

    /// Колесо над деревом (C29 шаг 14).
    fn rolled(&mut self, wheel: WheelInput, cx: &Cx, fx: &mut Fx<Files>) {
        let page = tree_page(&cx.geometry, self.has_project());
        if self.wheel(wheel, cx.now, page) {
            fx.redraw();
        }
    }

    /// Показать в дереве каталог или файл `path` проекта (C29 шаг 15): панель показана, каталоги
    /// над ним раскрываются, строка выбрана и видна и без клавиш у панели, дерево прокрутится к
    /// ней, как только она появится.
    fn show_in_tree(&mut self, path: PathBuf, cx: &Cx, fx: &mut Fx<Files>) {
        let root = self.tree.root().to_owned();
        if !self.has_project() || path == root || !path.starts_with(&root) {
            return;
        }
        if self.hits_shown {
            fx.to(PromptMsg::CloseListing);
        }
        if cx.split.panel == 0.0 {
            fx.to(LayoutMsg::ShowPanel);
        }
        let opened: HashSet<&Path> = (self.tree.nodes().iter())
            .filter(|node| node.open)
            .map(|node| node.path.as_path())
            .collect();
        let dirs = (path.ancestors().skip(usize::from(!path.is_dir())))
            .take_while(|dir| *dir != root)
            .filter(|dir| !opened.contains(dir))
            .map(Path::to_owned)
            .collect::<Vec<_>>();
        self.seek(path, dirs);
        self.unfold(fx);
        if self.seek_reached() {
            self.stop_scroll();
            self.reveal(tree_page(&cx.geometry, true), SEEK_LEAD);
        }
        fx.redraw();
    }
}

/// Скорость прокрутки дерева в строках в секунду при протяжке с указателем в точке окна `at`:
/// у верхнего и нижнего края дерева в панели, иначе ноль.
fn edge_speed(at: (f64, f64), geometry: &Geometry, project: bool) -> f64 {
    let (panel, scale) = (geometry.panel, geometry.scale as f32);
    let row = paint::row_height(scale) as f64;
    let head = match project {
        true => paint::footer_height(scale),
        false => 0,
    };
    let y = at.1 - f64::from(panel.top) - head as f64;
    let page = tree_page(geometry, project);
    match (f64::from(panel.left)..f64::from(panel.right())).contains(&at.0) {
        true => crate::editor::commands::drag_speed(y, row, page * row - row, row),
        false => 0.0,
    }
}

/// Пункты копирования пути меню строки дерева, в порядке меню.
const PATHS: [Act; 3] = [Act::PathCopy, Act::PathCopyFromRoot, Act::PathCopyName];

impl Files {
    /// Правая кнопка на строке `row` у точки окна `at`: строка среди выделенных оставляет
    /// выделение, иначе выбирается одна; меню - после ответа, есть ли что вставить.
    fn row_menu(&mut self, row: usize, at: (f64, f64), fx: &mut Fx<Self>) {
        let Some(node) = self.tree.nodes().get(row) else {
            return;
        };
        let file = !node.dir;
        self.found = None;
        self.select_for_action(row);
        let (ticket, asker) = fx.ask::<FileOps>();
        self.asked.wait(ticket, (file, at));
        fx.to(FileOpsMsg::Clipped { asker });
    }

    /// Нажата кнопка шапки `spot` с низом у точки окна `at`: "+" - меню "Новый файл / Новая
    /// папка" под ней.
    fn head(&mut self, spot: HeadSpot, at: (f64, f64), fx: &mut Fx<Self>) {
        if spot == HeadSpot::Add {
            let acts = vec![Act::TreeNewFile, Act::TreeNewFolder];
            offer(at, acts, fx);
        }
    }

    /// Ответ, есть ли что вставить: меню строки дерева.
    fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let Answer::FileOps(answer) = answer else {
            return;
        };
        let FileOpsAnswer::Clipped(clip) = *answer;
        let Some((file, at)) = self.asked.take(ticket) else {
            return;
        };
        let acts = [
            (Act::ListOpenAside, file),
            (Act::TreeNewFile, true),
            (Act::TreeNewFolder, true),
            (Act::TreeRename, true),
            (Act::EditCut, true),
            (Act::EditCopy, true),
            (Act::EditPaste, clip),
            (Act::TreeDelete, true),
        ];
        let acts = (acts.into_iter().filter(|(_, on)| *on).map(|(act, _)| act)).chain(PATHS);
        offer(at, acts.collect(), fx);
    }
}

impl Files {
    /// Действие дерева `act`: над выбранным создать, переименовать, убрать в корзину,
    /// скопировать, вырезать, вставить, отменить или повторить - `FileOps`; путь - в буфер
    /// обмена; иначе шаг по дереву.
    fn tree_act(&mut self, act: Act, cx: &Cx, fx: &mut Fx<Self>) {
        match act {
            Act::TreeNewFile | Act::TreeNewFolder => {
                self.ask_create(act == Act::TreeNewFolder, cx, fx);
            }
            Act::TreeRename | Act::TreeDelete => {
                let row = self.tree.selected();
                let Some(node) = row.and_then(|row| self.tree.nodes().get(row)) else {
                    return;
                };
                let (path, name, dir) = (node.path.clone(), node.name().into_owned(), node.dir);
                match act {
                    Act::TreeRename => fx.to(FileOpsMsg::AskRename { path, name, dir }),
                    _ => fx.to(FileOpsMsg::AskTrash { path, name, dir }),
                }
            }
            Act::EditUndo | Act::EditRedo => fx.to(FileOpsMsg::Undo {
                back: act == Act::EditUndo,
            }),
            Act::EditCopy | Act::EditCut => {
                let marked = self.tree.marked();
                let paths = marked.iter().map(|node| node.path.clone()).collect();
                let cut = act == Act::EditCut;
                fx.to(FileOpsMsg::Clip { paths, cut });
            }
            Act::EditPaste => fx.to(FileOpsMsg::Paste { dir: self.base() }),
            act => match PathForm::of_act(act) {
                Some(form) => self.copy_marked(form, fx),
                None => self.walk(act, cx, fx),
            },
        }
    }

    /// Ответ `Board` о копии путей: записано - "скопировано", отказ - "буфер занят".
    fn copied(&mut self, ticket: Ticket, answer: BoardAnswer, fx: &mut Fx<Self>) {
        let Some(copied) = self.copying.take(ticket) else {
            return;
        };
        match answer {
            BoardAnswer::Copied => {
                fx.to(NoticeMsg::Done(Phrase::CopiedText(&copied).to_string()));
            }
            BoardAnswer::Refused => fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into())),
            BoardAnswer::Pasted { .. } => {}
        }
    }

    /// Пути отмеченных строк в виде `form` - в буфер обмена, по строке на путь.
    fn copy_marked(&mut self, form: PathForm, fx: &mut Fx<Self>) {
        let root = self.tree.root();
        let lines: Vec<String> = (self.tree.marked().iter())
            .map(|node| form.of(&node.path, root))
            .collect();
        if lines.is_empty() {
            return;
        }
        let (ticket, asker) = fx.ask::<Board>();
        self.copying.wait(ticket, lines.join(", "));
        let (text, lines) = (lines.join("\n"), false);
        fx.to(BoardMsg::Copy { text, lines, asker });
    }

    /// Новый файл или папка (`folder`) под выбранным каталогом (каталогом выбранного файла,
    /// корнем): свёрнутый каталог раскрывается, под его строкой видны строки поля и ошибки.
    fn ask_create(&mut self, folder: bool, cx: &Cx, fx: &mut Fx<Self>) {
        if !self.has_project() {
            return;
        }
        let base = self.base();
        let page = crate::frame::derive::tree_page(&cx.geometry, true);
        match (self.tree.nodes().iter()).position(|node| node.path == base) {
            Some(row) => {
                if !self.tree.nodes()[row].open
                    && let Some(dir) = self.fold(row)
                {
                    self.list(dir, false, fx);
                }
                self.tree.select(row);
                self.tree.reveal(page - 2.0, 0.0);
            }
            None => {
                let top = self.tree.top();
                self.tree.scroll(-top, page);
            }
        }
        fx.to(FileOpsMsg::AskCreate { base, folder });
        fx.redraw();
    }

    /// Перечитывает ближайший показанный каталог над `path` (корень или раскрытый): после
    /// создания, переноса или удаления; новые промежуточные каталоги лежат под ним.
    fn reread(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let root = self.tree.root();
        let shown = |dir: &Path| {
            dir == root || (self.tree.nodes().iter()).any(|node| node.open && node.path == dir)
        };
        let nearest = (path.ancestors().skip(1))
            .take_while(|dir| dir.starts_with(root))
            .find(|dir| shown(dir))
            .map(Path::to_owned);
        if let Some(dir) = nearest {
            self.list_all(vec![dir], fx);
        }
    }
}

fn offer(at: (f64, f64), acts: Vec<Act>, fx: &mut Fx<Files>) {
    fx.to(PopupMsg::Offer {
        menu: MenuView::window(at),
        acts,
        on: Vec::new(),
        context: Context::Tree,
    });
}
