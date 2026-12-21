//! Протяжка строк дерева: что несут, папка броска, раскрытие свёрнутой под указателем, прокрутка у
//! края, плашка у указателя.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_lib::{
    editor::commands::drag_speed,
    files::file_moves::{drop_dir, droppable},
    infra::util::name,
    keymap::Gesture,
};
use pepe_ui::{
    draw::{
        Chip, Display, Face, Look,
        hits::{Target, Zone},
        pen::row_height,
    },
    text::Phrase,
};

use super::{
    Files,
    shelf::page,
    view::{PANEL, TREE},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        view::{Area, AreaKind, AreaView, HeldModifiers as Mods, Place, PlaceView, Point, Rect},
    },
    file_ops::msg::FileOpsMsg,
};

/// Сдвиг плашки от указателя при масштабе 1.
const SHIFT: f64 = 12.0;

/// Сколько указатель стоит над свёрнутой папкой, пока она не раскроется.
const UNFOLD: Duration = Duration::from_millis(600);

/// Нажатые строки.
#[derive(Debug)]
pub(super) struct Held {
    pub(super) row: usize,
    /// Нажатая - среди нескольких выделенных: одна она выбирается, если её не понесли.
    pub(super) keep: bool,
    pub(super) paths: Vec<PathBuf>,
    /// Свёрнутая папка под указателем и с какого времени.
    over: Option<(PathBuf, Instant)>,
}

impl Held {
    pub(super) fn new(row: usize, keep: bool, paths: Vec<PathBuf>) -> Self {
        Held {
            row,
            keep,
            paths,
            over: None,
        }
    }

    /// Когда папка под указателем раскроется.
    pub(super) fn unfolds(&self) -> Option<Instant> {
        self.over.as_ref().map(|(_, since)| *since + UNFOLD)
    }
}

/// Плашка несомого у указателя.
pub(super) struct Carried {
    at: Point,
    /// Имя первого и сколько ещё.
    name: String,
    more: String,
}

impl ComputeView<Area> for Carried {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for Carried {
    /// Левый верх; размер плашки - по её словам.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let shift = SHIFT * f64::from(seen.look().scale.ui);

        Rect::new(self.at.x + shift, self.at.y + shift, 1.0, 1.0).into()
    }
}

impl Carried {
    pub(super) fn paint(&self, rect: Rect, look: &Look, seen: &ViewReader, out: &mut Display) {
        let chip = Chip {
            face: Face::Body,
            text: &self.name,
            hint: &self.more,
        };
        let at = (rect.x as f32, (rect.y as f32).round() as i32);
        chip.paint(out, look, seen.fonts(), at);
    }
}

/// Скорость прокрутки дерева, в строках в секунду, пока несомое держат в точке `at`: у верхнего и
/// нижнего края дерева, иначе ноль.
pub(super) fn speed(at: Point, seen: &ViewReader) -> f64 {
    let (Some((_, panel)), Some((_, tree))) = (seen.place(&PANEL), seen.place(&TREE)) else {
        return 0.0;
    };
    let (panel, tree) = (panel.rect, tree.rect);
    if !(panel.x..panel.x + panel.width).contains(&at.x) {
        return 0.0;
    }
    let row = row_height(seen.look().scale.ui) as f64;

    drag_speed(at.y - tree.y, row, tree.height - row, row)
}

impl Files {
    /// Несомое - в точке `at`: папка броска - строки под ней, файла - его папка, остальной панели -
    /// корень. `pull` - указатель стоит за краем столько секунд: дерево едет.
    pub(super) fn pull(&mut self, at: Point, pull: Option<f64>, cx: &mut Cx<Self>) {
        let panel = cx.views().place(&PANEL);
        let zone = match panel.is_some_and(|(_, place)| place.rect.contains(at)) {
            true => Zone::Panel,
            false => Zone::Pane,
        };
        // Строка - только под указателем над панелью: над текстом на той же высоте папки нет.
        let row = (zone == Zone::Panel).then(|| self.row_at(at, cx)).flatten();
        let copy = copies(cx);
        let (Some(shelf), Some(held)) = (self.shelf.get_mut(&(), cx), &mut self.held) else {
            return;
        };
        let target = row.map_or(Target::Nothing, Target::Row);
        let listed = self.panel.get(&()).is_some_and(|it| !it.lists.is_empty());
        let dir = drop_dir(&shelf.tree, target, zone).filter(|_| !listed);
        let dir = dir.filter(|dir| droppable(&held.paths, dir, copy));
        let folded = row
            .and_then(|row| shelf.tree.nodes().get(row))
            .filter(|node| node.dir && !node.open && Some(&node.path) == dir.as_ref());
        held.over = folded.map(|node| match held.over.take() {
            Some((path, since)) if path == node.path => (path, since),
            _ => (node.path.clone(), cx.now),
        });
        shelf.drop = dir;
        if let Some(seconds) = pull {
            let page = cx
                .views()
                .place(&TREE)
                .map_or(0.0, |(_, place)| page(place.rect.height, cx.look()));
            let rows = shelf.rows(page);
            shelf
                .sight
                .scroll_by(speed(at, &cx.views()) * seconds, rows, cx.now);
        }
        let more = match held.paths.len() {
            0 | 1 => String::new(),
            count => Phrase::AndMore(count - 1).to_string(),
        };
        let name = held
            .paths
            .first()
            .map_or_else(String::new, |path| name(path));
        self.carried.insert((), Carried { at, name, more }, cx);
    }

    /// Отпущено: несомое ложится в папку под указателем, неунесённая строка нажата.
    pub(super) fn dropped(&mut self, at: Point, moved: bool, cx: &mut Cx<Self>) {
        if moved {
            self.pull(at, None, cx);
        }
        let Some(held) = self.held.take() else {
            return;
        };
        let dir = self.put_down(cx);
        if moved {
            if let Some(dir) = dir {
                let (paths, copy) = (held.paths, copies(cx));
                cx.send(FileOpsMsg::Transfer { paths, dir, copy });
            }
            return;
        }
        if held.keep {
            self.select(held.row, cx);
        }
        self.enter(held.row, cx);
    }

    /// Несомого нет; итогом - папка, в которую оно легло бы.
    pub(super) fn put_down(&mut self, cx: &mut Cx<Self>) -> Option<PathBuf> {
        self.held = None;
        self.carried.remove(&(), cx);
        self.shelf.get(&())?.drop.as_ref()?;

        self.shelf.get_mut(&(), cx)?.drop.take()
    }

    /// Указатель простоял над свёрнутой папкой: она раскрывается.
    pub(super) fn unfold_under(&mut self, cx: &mut Cx<Self>) {
        let held = self.held.as_mut();
        let due = held.filter(|held| held.unfolds().is_some_and(|at| at <= cx.now));
        let Some((path, _)) = due.and_then(|held| held.over.take()) else {
            return;
        };
        if let Some(row) = self.shelf.get(&()).and_then(|shelf| shelf.row_of(&path)) {
            self.toggle(row, cx);
        }
    }
}

/// Несут копию: зажат Ctrl.
fn copies(cx: &Cx<Files>) -> bool {
    cx.read::<Mods>(&())
        .is_some_and(|mods| Gesture::TreeCopy.held(*mods))
}
