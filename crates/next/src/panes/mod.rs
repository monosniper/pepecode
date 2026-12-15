//! Панели и вкладки: что показано и кто в редакторе принимает клавиши.

pub mod msg;
pub mod view;

use std::path::PathBuf;

use crate::{
    exec::{
        Component, Cx, Family, KeyRef, Part, Reader, Tracked, View, feeds,
        input::Input,
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, PlaceId, PlaceView, Rect,
        },
    },
    texts::{msg::TextsMsg, view::Text},
};
use msg::PanesMsg;
use view::{Shown, ShownView};

/// Показанное в панелях и активная панель.
#[derive(Default)]
struct Sides {
    shown: [Option<PathBuf>; 2],
    right: bool,
}

/// Вкладка файла.
struct Tab {
    right: bool,
    /// Место в ряду.
    at: u64,
}

pub struct Panes {
    sides: Tracked<Sides>,
    tabs: Tracked<Tab>,
    next: u64,
}

/// Область текста файла `path`.
pub fn text_area(path: PathBuf) -> AreaRef {
    AreaRef::new(Part::Texts, AreaId::Text(path))
}

feeds! { Panes {
    sides: Sides[id: ()] => {
        Shown(id),
        Area(AreaRef { part: Part::Panes, area: AreaId::Editor }),
    }
    tabs: Tab[path: PathBuf] => {
        Place(PlaceId { area: AreaRef { part: Part::Texts, area: AreaId::Text(path) }, by: EDITOR }),
    }
} }

impl Sides {
    fn active(&self) -> Option<&PathBuf> {
        self.shown[usize::from(self.right)].as_ref()
    }
}

impl View<Shown> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> ShownView {
        ShownView {
            shown: self.shown.clone(),
            right: self.right,
        }
    }
}

impl View<Area> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            active: self.active().cloned().map(text_area),
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Tab {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let area = seen
            .place(&EDITOR)
            .map(|(_, place)| place.rect)
            .unwrap_or_default();
        let Some(sides) = seen.see::<Shown>(&()) else {
            return PlaceView::default();
        };
        if sides.shown[usize::from(self.right)].as_ref() != Some(path) {
            return PlaceView::default();
        }
        let width = if sides.shown[1].is_some() {
            area.width / 2.0
        } else {
            area.width
        };
        let x = if self.right { area.x + width } else { area.x };

        Rect::new(x, area.y, width, area.height).into()
    }
}

impl Default for Panes {
    fn default() -> Self {
        Panes {
            sides: Tracked::starting([((), Sides::default())]),
            tabs: Tracked::default(),
            next: 0,
        }
    }
}

impl Panes {
    /// Вкладка есть, пока есть текст; появившаяся - в активной панели.
    fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        match cx.see::<Text>(path) {
            None => self.close(path, cx),
            Some(_) if self.tabs.get(path).is_none() => {
                self.next += 1;
                let (at, right) = (self.next, self.right());
                self.tabs.insert(path.clone(), Tab { right, at }, cx);
            }
            Some(_) => {}
        }
    }

    fn right(&self) -> bool {
        self.sides.get(&()).is_some_and(|sides| sides.right)
    }

    /// Показывает вкладку вместе с переходом клавиш в её панель.
    fn show(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(right) = self.tabs.get(&path).map(|tab| tab.right) else {
            return;
        };
        if let Some(sides) = self.sides.get_mut(&(), cx) {
            sides.shown[usize::from(right)] = Some(path);
            sides.right = right;
        }
    }

    /// Вкладки панели по порядку.
    fn row(&self, right: bool) -> Vec<PathBuf> {
        let mut row: Vec<_> = self
            .tabs
            .iter()
            .filter(|(_, tab)| tab.right == right)
            .collect();
        row.sort_by_key(|(_, tab)| tab.at);

        row.into_iter().map(|(path, _)| path.clone()).collect()
    }

    fn close(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(tab) = self.tabs.get(path) else {
            return;
        };
        let right = tab.right;
        let row = self.row(right);
        let at = row.iter().position(|it| it == path).unwrap_or(0);
        let next = row
            .get(at + 1)
            .or_else(|| at.checked_sub(1).and_then(|at| row.get(at)));
        // Вкладка убрана последней: оборванное закрытие повторяется целиком.
        if let Some(sides) = self.sides.get_mut(&(), cx) {
            let shown = &mut sides.shown[usize::from(right)];
            if shown.as_ref() == Some(path) {
                *shown = next.cloned();
                sides.right &= sides.shown[1].is_some();
            }
        }
        self.tabs.remove(path, cx);
    }
}

impl Component for Panes {
    const PART: Part = Part::Panes;
    const WATCHES: &'static [Family] = &[Family::Text];
    type Msg = PanesMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PanesMsg, cx: &mut Cx<Self>) {
        match msg {
            PanesMsg::Put { path, aside, show } => {
                self.follow(&path, cx);
                if let Some(tab) = self.tabs.get_mut(&path, cx) {
                    tab.right = aside;
                }
                if show {
                    self.show(path, cx);
                    cx.focus(EDITOR);
                }
            }
            PanesMsg::Show(path) => {
                self.show(path, cx);
                cx.focus(EDITOR);
            }
            PanesMsg::CloseShown => {
                let shown = self.sides.get(&()).and_then(|sides| sides.active());
                if let Some(path) = shown {
                    let paths = vec![path.clone()];
                    cx.to(TextsMsg::Close { paths });
                }
            }
            PanesMsg::Side { right } => {
                if let Some(sides) = self.sides.get_mut(&(), cx) {
                    sides.right = right && sides.shown[1].is_some();
                }
                cx.focus(EDITOR);
            }
            PanesMsg::Next => {
                let Some(sides) = self.sides.get(&()) else {
                    return;
                };
                let row = self.row(sides.right);
                let at = row.iter().position(|path| Some(path) == sides.active());
                if let Some(path) = at.and_then(|at| row.get((at + 1) % row.len())) {
                    self.show(path.clone(), cx);
                }
                cx.focus(EDITOR);
            }
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let (
            AreaId::Editor,
            Input::Activate(AreaRef {
                area: AreaId::Text(path),
                ..
            }),
        ) = (area, input)
        else {
            return;
        };
        self.show(path, cx);
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        if let KeyRef::Text(path) = key {
            self.follow(path, cx);
        }
    }

    /// Вкладки и показанное остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Panes {
            sides: std::mem::take(&mut self.sides),
            tabs: std::mem::take(&mut self.tabs),
            next: self.next,
        };
    }
}
