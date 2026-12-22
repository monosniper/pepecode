//! Меню: строки, набранное и виды использований прячут лишние, клавиши.

use std::{sync::Arc, time::Instant};

use pepe_lib::{popup::menu_label, search::fuzzy::find};
use pepe_ui::{
    draw::{Icon, parts::POPUP_ROWS},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Popup,
    msg::{Anchor, Item, ItemIcon, LocationsHeader, MenuRequest},
    view::{LocationsView, OpenMenuView, VisibleItem},
};
use crate::{
    exec::{
        Responder,
        view::{AreaKey, OpenCause},
    },
    widget::list::{List, Rows},
};

/// Виды использований в шапке списка мест по порядку, цифра - номер и единица: значок и
/// подсказка.
pub(super) const USAGE_KINDS: [(Icon, &str); 7] = [
    (Icon::Object, t(UiText::ViaThis)),
    (Icon::Class, t(UiText::ViaSelf)),
    (Icon::ClassStatic, t(UiText::ViaStatic)),
    (Icon::ImplUp, t(UiText::ViaParent)),
    (Icon::Import, t(UiText::InUseImports)),
    (Icon::Eye, t(UiText::Reading)),
    (Icon::Pencil, t(UiText::Writing)),
];

/// Действия меню; прочие его закрывают.
pub(super) const ACTS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::RecentForget,
    KeyAction::EditBackspace,
    KeyAction::CommonCancel,
];

/// К чему ведёт выбор строки.
#[derive(Debug)]
pub(super) enum MenuPurpose {
    /// Действие строки - области `at`.
    Acts {
        acts: Vec<KeyAction>,
        area: AreaKey,
    },
    Answer(Responder<Popup>),
}

/// Что от меню осталось сделать его владельцу; строки - по номеру среди всех.
#[derive(Debug, PartialEq)]
pub(super) enum MenuOutcome {
    Nothing,
    Close,
    Choose { item: usize, aside: bool },
    RemoveItem(usize),
    Filter(usize),
}

#[derive(Debug)]
pub(super) struct Menu {
    pub(super) purpose: MenuPurpose,
    pub(super) cause: Option<OpenCause>,
    pub(super) anchor: Anchor,
    two_line_rows: bool,
    places: Option<LocationsHeader>,
    items: Arc<[Item]>,
    typed: String,
    visible_items: Arc<[VisibleItem]>,
    list: List,
}

/// Номера букв `text`, совпавших с набранным `typed`.
fn matched_letters(text: &str, typed: &str) -> Option<Vec<usize>> {
    find(typed, text).map(|found| found.letters())
}

impl Menu {
    pub(super) fn acts(
        (acts, on): (Vec<KeyAction>, &[KeyAction]),
        (cause, at): (OpenCause, AreaKey),
        anchor: Anchor,
    ) -> Self {
        let item = |&act: &KeyAction| {
            let (text, key) = menu_label(act, on.contains(&act));

            Item {
                text: text.into(),
                key: Some(key),
                ..Item::default()
            }
        };
        let listing = MenuRequest {
            cause: Some(cause),
            anchor,
            items: acts.iter().map(item).collect(),
            two_line_rows: false,
            locations_header: None,
        };

        Self::new(listing, MenuPurpose::Acts { acts, area: at })
    }

    pub(super) fn new(listing: MenuRequest, kind: MenuPurpose) -> Self {
        let MenuRequest {
            cause,
            anchor,
            items,
            two_line_rows: tall,
            locations_header,
        } = listing;
        let mut menu = Menu {
            purpose: kind,
            cause,
            anchor,
            two_line_rows: tall,
            places: locations_header,
            items: items.into(),
            typed: String::new(),
            visible_items: Arc::default(),
            list: List::default(),
        };
        menu.refilter();

        menu
    }

    /// Строк больше, чем видно: колесо его листает.
    pub(super) fn is_scrollable(&self) -> bool {
        self.items.len() > POPUP_ROWS
    }

    /// Открылось: выбрано нынешнее значение.
    pub(super) fn opened(&mut self, now: Instant) {
        let checked = |shown: &VisibleItem| self.items[shown.item].icon == Some(ItemIcon::Check);
        if let Some(row) = self.visible_items.iter().position(checked) {
            self.list.select(row, self.rows(), now);
        }
    }

    fn rows(&self) -> Rows<'static> {
        Rows::Even {
            count: self.visible_items.len(),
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
            let sub = || Some((Vec::new(), matched_letters(&item.detail, &self.typed)?));
            let text = || Some((matched_letters(&item.text, &self.typed)?, Vec::new()));

            match item.code {
                Some(_) => sub(),
                None => text().or_else(sub),
            }
        };
        let rows = self.items.iter().enumerate();
        self.visible_items = rows
            .filter(|(_, item)| item.usage_kinds & hidden == 0)
            .filter_map(|(item, row)| marks(row).map(|marks| VisibleItem { item, marks }))
            .collect();
        self.list = List::default();
    }

    /// Строки `items` вместо прежних: выбор - на строке того же места в файле, иначе на том же
    /// номере.
    pub(super) fn replace_items(&mut self, items: Vec<Item>, now: Instant) {
        let selected = self.list.selected();
        let place = (self.visible_items.get(selected))
            .and_then(|row| self.items[row.item].location.clone());
        self.items = items.into();
        self.refilter();
        let same = |shown: &VisibleItem| self.items[shown.item].location == place;
        let kept = place
            .is_some()
            .then(|| self.visible_items.iter().position(same));
        let row = kept.flatten().unwrap_or(selected);
        self.list.select(row, self.rows(), now);
    }

    /// Вид использований `bit` скрыт или возвращён.
    pub(super) fn filter(&mut self, bit: usize) -> MenuOutcome {
        let hidden = self.places.as_mut().and_then(|it| it.hidden.as_mut());
        let Some(hidden) = hidden.filter(|_| bit < USAGE_KINDS.len()) else {
            return MenuOutcome::Nothing;
        };
        *hidden ^= 1 << bit;
        self.refilter();

        MenuOutcome::Filter(bit)
    }

    pub(super) fn typed(&mut self, text: &str) -> MenuOutcome {
        // Цифра в списке использований - вид мест, а не набранное.
        let digit = text
            .parse::<usize>()
            .ok()
            .and_then(|digit| digit.checked_sub(1));
        if let (Some(bit), Some(_)) = (digit.filter(|&bit| bit < USAGE_KINDS.len()), self.hidden())
        {
            return self.filter(bit);
        }
        self.typed.push_str(text);
        self.refilter();

        MenuOutcome::Nothing
    }

    /// Действие клавиши; `shift` - с Shift: выбор уходит в соседнюю панель.
    pub(super) fn act(&mut self, act: KeyAction, shift: bool, now: Instant) -> MenuOutcome {
        let forgets = self.items.iter().any(|item| item.removable);
        let selected = self
            .visible_items
            .get(self.list.selected())
            .map(|row| row.item);
        // Клавиша, подписанная у выбранной строки, выбирает её.
        let own = selected.filter(|&item| self.items[item].key == Some(act));
        match act {
            KeyAction::CommonCancel => MenuOutcome::Close,
            KeyAction::RecentForget if forgets => {
                match selected.filter(|&item| self.items[item].removable) {
                    Some(item) => MenuOutcome::RemoveItem(item),
                    None => MenuOutcome::Nothing,
                }
            }
            _ if let Some(item) = own => MenuOutcome::Choose { item, aside: false },
            KeyAction::EditBackspace if !self.typed.is_empty() => {
                self.typed.pop();
                self.refilter();

                MenuOutcome::Nothing
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                selected.map_or(MenuOutcome::Nothing, |item| {
                    let aside = shift || act == KeyAction::ListOpenAside;

                    MenuOutcome::Choose { item, aside }
                })
            }
            _ => match self.list.step(act, self.rows(), true, |_| false) {
                Some(row) => {
                    self.list.select(row, self.rows(), now);

                    MenuOutcome::Nothing
                }
                None => self.unhandled_key(),
            },
        }
    }

    /// Нажатие, которого в меню нет: закрывает его, а пустое после набора ждёт правки набранного.
    pub(super) fn unhandled_key(&self) -> MenuOutcome {
        match self.visible_items.is_empty() {
            true => MenuOutcome::Nothing,
            false => MenuOutcome::Close,
        }
    }

    /// Номер видимой строки `row` среди всех.
    pub(super) fn item(&self, row: usize) -> Option<usize> {
        self.visible_items.get(row).map(|shown| shown.item)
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
        self.list.animation_end(now)
    }

    /// Вид меню; серое - чего сейчас не сделать, по `off`.
    pub(super) fn view(&self, mut off: impl FnMut(KeyAction, &AreaKey) -> bool) -> OpenMenuView {
        let off = match &self.purpose {
            MenuPurpose::Acts { acts, area: at } => self
                .visible_items
                .iter()
                .map(|row| off(acts[row.item], at))
                .collect(),
            MenuPurpose::Answer(_) => Vec::new(),
        };

        OpenMenuView {
            items: Arc::clone(&self.items),
            visible_items: Arc::clone(&self.visible_items),
            disabled: off,
            selected: self.list.selected(),
            top: self.list.top(),
            two_line_rows: self.two_line_rows,
            typed: self.typed.clone(),
            places: self
                .places
                .as_ref()
                .map(|places| self.locations_header(places)),
        }
    }

    /// Шапка списка мест: сколько их и сколько видно.
    fn locations_header(&self, places: &LocationsHeader) -> LocationsView {
        let (at, total) = (self.visible_items.len(), self.items.len());
        let bits = places.hidden.unwrap_or(0);
        let hidden = self
            .items
            .iter()
            .filter(|item| item.usage_kinds & bits != 0);
        let counter = match hidden.count() {
            _ if at == total => total.to_string(),
            0 => Phrase::OfTotal { at, total }.to_string(),
            hidden => Phrase::OfTotalHidden { at, total, hidden }.to_string(),
        };

        LocationsView {
            title: format!("{} · {total}", t(places.title)),
            name: places.name.clone(),
            counter,
            hidden: places.hidden,
        }
    }
}
