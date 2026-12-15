//! Панели и вкладки: что показано и кто в редакторе принимает клавиши.

pub mod msg;
mod sides;
pub mod view;

use std::{collections::BTreeMap, path::PathBuf};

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
use sides::Sides;
use view::{Shown, ShownView, islands, text_area};

/// Вкладка файла; место её в ряду - у панелей.
struct Tab {
    /// Какое это открытие файла: по нему вкладка узнаёт переименованный текст.
    opened: u64,
    /// Поставлена туда, куда просили.
    placed: bool,
}

pub struct Panes {
    sides: Tracked<Sides>,
    tabs: Tracked<Tab>,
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
        let editor = seen.place(&EDITOR).map(|(_, place)| place.rect);
        let shown = seen.see::<Shown>(&());
        let is = |it: &Option<PathBuf>| it.as_ref() == Some(path);
        let side = shown.and_then(|shown| shown.shown.iter().position(is));
        let Some((editor, side)) = editor.zip(side) else {
            return PlaceView::default();
        };
        let islands = islands(editor.area(), shown, seen.look().scale);
        let text = islands[side].map(|island| Rect::from(island.text));

        text.unwrap_or_default().into()
    }
}

impl Default for Panes {
    fn default() -> Self {
        Panes {
            sides: Tracked::starting([((), Sides::default())]),
            tabs: Tracked::default(),
        }
    }
}

impl Panes {
    /// Вкладки - по открытым текстам: закрытого нет, переименованного - под новым именем на
    /// прежнем месте, появившегося - заведена.
    fn follow(&mut self, cx: &mut Cx<Self>) {
        let texts: BTreeMap<u64, &PathBuf> = cx
            .ids::<Text>()
            .filter_map(|path| Some((cx.see::<Text>(path)?.opened, path)))
            .collect();
        let mut stale: Vec<(PathBuf, Option<&PathBuf>)> = self
            .tabs
            .iter()
            .map(|(path, tab)| (path.clone(), texts.get(&tab.opened).copied()))
            .filter(|(path, now)| *now != Some(path))
            .collect();
        // Закрытые прежде: их имя мог занять переименованный.
        stale.sort_by_key(|(_, now)| now.is_some());
        for (path, now) in stale {
            // Вкладка - после места в ряду: оборванное сводится заново целиком.
            if let Some(sides) = self.sides.get_mut(&(), cx) {
                match now {
                    Some(now) => sides.rename(&path, now),
                    None => sides.close(&path),
                }
            }
            match now {
                Some(now) => _ = self.tabs.rename(&path, now.clone(), cx),
                None => _ = self.tabs.remove(&path, cx),
            }
        }
        for (opened, path) in texts {
            if self.tabs.get(path).is_some() {
                continue;
            }
            if let Some(sides) = self.sides.get_mut(&(), cx) {
                sides.add(path.clone());
            }
            let placed = false;
            self.tabs.insert(path.clone(), Tab { opened, placed }, cx);
        }
    }

    /// Файл активной панели.
    fn shown(&self) -> Option<PathBuf> {
        self.sides.get(&())?.active().cloned()
    }

    #[cfg(test)]
    pub(crate) fn opened(&self) -> Vec<(PathBuf, u64)> {
        let tabs = self.tabs.iter();

        tabs.map(|(path, tab)| (path.clone(), tab.opened)).collect()
    }

    /// Вкладки панелей по порядку.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> [Vec<PathBuf>; 2] {
        (self.sides.get(&())).map_or(Default::default(), |sides| sides.rows.clone())
    }

    fn put(&mut self, path: PathBuf, aside: bool, show: bool, cx: &mut Cx<Self>) {
        let Some(placed) = self.tabs.get(&path).map(|tab| tab.placed) else {
            return;
        };
        if let Some(sides) = self.sides.get_mut(&(), cx) {
            match placed {
                false => sides.put(&path, aside),
                true if aside => sides.carry(&path),
                true => {}
            }
            if show {
                sides.show(&path);
            }
        }
        if !placed && let Some(tab) = self.tabs.get_mut(&path, cx) {
            tab.placed = true;
        }
        if show {
            cx.focus(EDITOR);
        }
    }
}

impl Component for Panes {
    const PART: Part = Part::Panes;
    const WATCHES: &'static [Family] = &[Family::Text];
    type Msg = PanesMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PanesMsg, cx: &mut Cx<Self>) {
        match msg {
            PanesMsg::Put { path, aside, show } => self.put(path, aside, show, cx),
            PanesMsg::CloseShown => {
                if let Some(path) = self.shown() {
                    cx.to(TextsMsg::Close { paths: vec![path] });
                }
            }
            PanesMsg::SaveShown => {
                if let Some(path) = self.shown() {
                    let (paths, over) = (vec![path], false);
                    cx.to(TextsMsg::Save { paths, over });
                }
            }
            PanesMsg::Side { right } => {
                if let Some(sides) = self.sides.get_mut(&(), cx) {
                    sides.select(right);
                }
                cx.focus(EDITOR);
            }
            PanesMsg::Next => {
                if let Some(sides) = self.sides.get_mut(&(), cx)
                    && let Some(path) = sides.next()
                {
                    sides.show(&path);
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
        if let Some(sides) = self.sides.get_mut(&(), cx) {
            sides.show(&path);
        }
    }

    fn changed(&mut self, _: &KeyRef, cx: &mut Cx<Self>) {
        self.follow(cx);
    }

    /// Вкладки и показанное остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Panes {
            sides: std::mem::take(&mut self.sides),
            tabs: std::mem::take(&mut self.tabs),
        };
    }
}
