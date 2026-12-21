//! Меню: строки, набранное и виды использований прячут лишние, клавиши.

use std::{sync::Arc, time::Instant};

use pepe_lib::{popup::label, search::fuzzy::find};
use pepe_ui::{
    draw::{Icon, pen::POPUP_ROWS},
    keys::Act as K,
    text::{Phrase, Text, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Popup,
    msg::{Anchor, Item, Listing, Places, Sign},
    view::{MenuView, PlacesView, Shown},
};
use crate::{
    exec::{
        Responder,
        view::{AreaRef, Origin},
    },
    widget::list::{List, Rows},
};

/// Виды использований в шапке списка мест по порядку, цифра - номер и единица: значок и
/// подсказка.
pub(super) const USAGES: [(Icon, &str); 7] = [
    (Icon::Object, t(Text::ViaThis)),
    (Icon::Class, t(Text::ViaSelf)),
    (Icon::ClassStatic, t(Text::ViaStatic)),
    (Icon::ImplUp, t(Text::ViaParent)),
    (Icon::Import, t(Text::InUseImports)),
    (Icon::Eye, t(Text::Reading)),
    (Icon::Pencil, t(Text::Writing)),
];

/// Действия меню; прочие его закрывают.
pub(super) const ACTS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ListAccept,
    K::ListOpenAside,
    K::RecentForget,
    K::EditBackspace,
    K::CommonCancel,
];

/// К чему ведёт выбор строки.
#[derive(Debug)]
pub(super) enum Kind {
    /// Действие строки - области `at`.
    Acts {
        acts: Vec<K>,
        at: AreaRef,
    },
    Asked(Responder<Popup>),
}

/// Что от меню осталось сделать его владельцу; строки - по номеру среди всех.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    Stay,
    Close,
    Choose { item: usize, aside: bool },
    Forget(usize),
    Filter(usize),
}

#[derive(Debug)]
pub(super) struct Menu {
    pub(super) kind: Kind,
    pub(super) origin: Option<Origin>,
    pub(super) anchor: Anchor,
    tall: bool,
    places: Option<Places>,
    items: Arc<[Item]>,
    typed: String,
    shown: Arc<[Shown]>,
    list: List,
}

/// Номера букв `text`, совпавших с набранным `typed`.
fn letters(text: &str, typed: &str) -> Option<Vec<usize>> {
    find(typed, text).map(|found| found.letters())
}

impl Menu {
    pub(super) fn acts(
        (acts, on): (Vec<K>, &[K]),
        (origin, at): (Origin, AreaRef),
        anchor: Anchor,
    ) -> Self {
        let item = |&act: &K| {
            let (text, key) = label(act, on.contains(&act));

            Item {
                text: text.into(),
                key: Some(key),
                ..Item::default()
            }
        };
        let listing = Listing {
            origin: Some(origin),
            anchor,
            items: acts.iter().map(item).collect(),
            tall: false,
            places: None,
        };

        Self::new(listing, Kind::Acts { acts, at })
    }

    pub(super) fn new(listing: Listing, kind: Kind) -> Self {
        let Listing {
            origin,
            anchor,
            items,
            tall,
            places,
        } = listing;
        let mut menu = Menu {
            kind,
            origin,
            anchor,
            tall,
            places,
            items: items.into(),
            typed: String::new(),
            shown: Arc::default(),
            list: List::default(),
        };
        menu.refilter();

        menu
    }

    /// Строк больше, чем видно: колесо его листает.
    pub(super) fn long(&self) -> bool {
        self.items.len() > POPUP_ROWS
    }

    /// Открылось: выбрано нынешнее значение.
    pub(super) fn opened(&mut self, now: Instant) {
        let checked = |shown: &Shown| self.items[shown.item].sign == Some(Sign::Check);
        if let Some(row) = self.shown.iter().position(checked) {
            self.list.select(row, self.rows(), now);
        }
    }

    fn rows(&self) -> Rows<'static> {
        Rows::Even {
            count: self.shown.len(),
            page: POPUP_ROWS,
        }
    }

    fn hidden(&self) -> Option<u8> {
        self.places.as_ref().and_then(|places| places.hidden)
    }

    /// Остаются строки, где набранное нашлось в тексте, а нет - во второй части; у строки кода
    /// имя у всех одно, и ищется только вторая. Выбор - на первой.
    fn refilter(&mut self) {
        let hidden = self.hidden().unwrap_or(0);
        let marks = |item: &Item| {
            let sub = || Some((Vec::new(), letters(&item.sub, &self.typed)?));
            let text = || Some((letters(&item.text, &self.typed)?, Vec::new()));

            match item.code {
                Some(_) => sub(),
                None => text().or_else(sub),
            }
        };
        let rows = self.items.iter().enumerate();
        self.shown = rows
            .filter(|(_, item)| item.kinds & hidden == 0)
            .filter_map(|(item, row)| marks(row).map(|marks| Shown { item, marks }))
            .collect();
        self.list = List::default();
    }

    /// Строки `items` вместо прежних: выбор - на строке того же места в файле, иначе на том же
    /// номере.
    pub(super) fn reload(&mut self, items: Vec<Item>, now: Instant) {
        let picked = self.list.selected();
        let place = (self.shown.get(picked)).and_then(|row| self.items[row.item].place.clone());
        self.items = items.into();
        self.refilter();
        let same = |shown: &Shown| self.items[shown.item].place == place;
        let kept = place.is_some().then(|| self.shown.iter().position(same));
        let row = kept.flatten().unwrap_or(picked);
        self.list.select(row, self.rows(), now);
    }

    /// Вид использований `bit` скрыт или возвращён.
    pub(super) fn filter(&mut self, bit: usize) -> Step {
        let hidden = self.places.as_mut().and_then(|it| it.hidden.as_mut());
        let Some(hidden) = hidden.filter(|_| bit < USAGES.len()) else {
            return Step::Stay;
        };
        *hidden ^= 1 << bit;
        self.refilter();

        Step::Filter(bit)
    }

    pub(super) fn typed(&mut self, text: &str) -> Step {
        // Цифра в списке использований - вид мест, а не набранное.
        let digit = text
            .parse::<usize>()
            .ok()
            .and_then(|digit| digit.checked_sub(1));
        if let (Some(bit), Some(_)) = (digit.filter(|&bit| bit < USAGES.len()), self.hidden()) {
            return self.filter(bit);
        }
        self.typed.push_str(text);
        self.refilter();

        Step::Stay
    }

    /// Действие клавиши; `shift` - с Shift: выбор уходит в соседнюю панель.
    pub(super) fn act(&mut self, act: K, shift: bool, now: Instant) -> Step {
        let forgets = self.items.iter().any(|item| item.forget);
        let picked = self.shown.get(self.list.selected()).map(|row| row.item);
        // Клавиша, подписанная у выбранной строки, выбирает её.
        let own = picked.filter(|&item| self.items[item].key == Some(act));
        match act {
            K::CommonCancel => Step::Close,
            K::RecentForget if forgets => match picked.filter(|&item| self.items[item].forget) {
                Some(item) => Step::Forget(item),
                None => Step::Stay,
            },
            _ if let Some(item) = own => Step::Choose { item, aside: false },
            K::EditBackspace if !self.typed.is_empty() => {
                self.typed.pop();
                self.refilter();

                Step::Stay
            }
            K::ListAccept | K::ListOpenAside => picked.map_or(Step::Stay, |item| {
                let aside = shift || act == K::ListOpenAside;

                Step::Choose { item, aside }
            }),
            _ => match self.list.step(act, self.rows(), true, |_| false) {
                Some(row) => {
                    self.list.select(row, self.rows(), now);

                    Step::Stay
                }
                None => self.passed(),
            },
        }
    }

    /// Нажатие, которого в меню нет: закрывает его, а пустое после набора ждёт правки набранного.
    pub(super) fn passed(&self) -> Step {
        match self.shown.is_empty() {
            true => Step::Stay,
            false => Step::Close,
        }
    }

    /// Номер видимой строки `row` среди всех.
    pub(super) fn item(&self, row: usize) -> Option<usize> {
        self.shown.get(row).map(|shown| shown.item)
    }

    pub(super) fn wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        line: usize,
        now: Instant,
    ) {
        self.list.wheel(wheel, line as f64, self.rows(), now);
    }

    /// Верх видимого, нарисованный в `now`.
    pub(super) fn drawn(&self, now: Instant) -> f64 {
        self.list.drawn_top(now)
    }

    pub(super) fn due(&self, now: Instant) -> Option<Instant> {
        self.list.due(now)
    }

    /// Вид меню; серое - чего сейчас не сделать, по `off`.
    pub(super) fn view(&self, mut off: impl FnMut(K, &AreaRef) -> bool) -> MenuView {
        let off = match &self.kind {
            Kind::Acts { acts, at } => self
                .shown
                .iter()
                .map(|row| off(acts[row.item], at))
                .collect(),
            Kind::Asked(_) => Vec::new(),
        };

        MenuView {
            items: Arc::clone(&self.items),
            shown: Arc::clone(&self.shown),
            off,
            picked: self.list.selected(),
            top: self.list.top(),
            tall: self.tall,
            typed: self.typed.clone(),
            places: self.places.as_ref().map(|places| self.head(places)),
        }
    }

    /// Шапка списка мест: сколько их и сколько видно.
    fn head(&self, places: &Places) -> PlacesView {
        let (at, total) = (self.shown.len(), self.items.len());
        let bits = places.hidden.unwrap_or(0);
        let hidden = self.items.iter().filter(|item| item.kinds & bits != 0);
        let counter = match hidden.count() {
            _ if at == total => total.to_string(),
            0 => Phrase::OfTotal { at, total }.to_string(),
            hidden => Phrase::OfTotalHidden { at, total, hidden }.to_string(),
        };

        PlacesView {
            title: format!("{} · {total}", t(places.title)),
            name: places.name.clone(),
            counter,
            hidden: places.hidden,
        }
    }
}
